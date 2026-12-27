//! Moves the camera to the beat of what Spotify plays. Windows tells which
//! song it is by Spotify's window, and lets its sound alone be heard, so
//! neither an account nor the internet is needed. Nothing heard is kept.

use crate::camera::{COUNT, TILT, TURN, VIEW, ZOOM};
use crate::engine::Shared;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wasapi::{AudioClient, Direction, SampleType, StreamMode, WaveFormat};
use windows_sys::Win32::Foundation::{CloseHandle, HWND, INVALID_HANDLE_VALUE, LPARAM};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowTextW, GetWindowThreadProcessId};

/// How the camera follows the music.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Music {
    pub on: bool,
    /// Which of the camera's moves are made.
    pub view: bool,
    pub breathe: bool,
    pub sway: bool,
    /// In percent.
    pub strength: i32,
    /// How readily something counts as a beat, in percent.
    pub sensitivity: i32,
    /// By how many milliseconds to move later than the sound is played, for
    /// headphones that are slow, or sooner.
    pub timing: i32,
}

impl Music {
    pub const OFF: Self = Self { on: false, view: true, breathe: true, sway: true, strength: 50, sensitivity: 50, timing: 0 };
}

impl Default for Music {
    fn default() -> Self {
        Self::OFF
    }
}

const RATE: usize = 48_000;
/// Sound is looked at in steps of a hundredth of a second.
const STEP: usize = RATE / 100;
/// Beats are at least this many steps apart.
const APART: usize = 22;
/// Quieter than this is silence.
const SILENCE: f32 = 2e-4;

/// Lets only the low sounds through.
#[derive(Default)]
struct LowPass {
    before: [[f32; 2]; 2],
}

impl LowPass {
    fn next(&mut self, x: f32) -> f32 {
        // A second order Butterworth filter at 130 Hz.
        const SQRT_2: f32 = std::f32::consts::SQRT_2;
        let k = (std::f32::consts::PI * 130.0 / RATE as f32).tan();
        let scale = 1.0 / (1.0 + SQRT_2 * k + k * k);
        let [xs, ys] = self.before;
        let y = scale * (k * k * (x + 2.0 * xs[0] + xs[1]) - 2.0 * (k * k - 1.0) * ys[0] - (1.0 - SQRT_2 * k + k * k) * ys[1]);
        self.before = [[x, xs[0]], [y, ys[0]]];
        y
    }
}

/// Finds beats: moments at which the bass suddenly gets louder.
#[derive(Default)]
struct Beats {
    filters: [LowPass; 2],
    sum: f32,
    count: usize,
    /// The loudest bass of late, so that the volume doesn't matter.
    peak: f32,
    /// How loud the last steps were, compared to that.
    levels: VecDeque<f32>,
    /// By how much it rose in each of the last steps.
    rises: VecDeque<f32>,
    since: usize,
    rhythm: Rhythm,
}

impl Beats {
    /// How loud the bass is right now, from 0 to 1.
    fn level(&self) -> f32 {
        self.levels.back().copied().unwrap_or(0.0)
    }

    /// Takes one moment of sound. Gives how strong the beat is, if there is one.
    fn next(&mut self, x: f32, sensitivity: i32) -> Option<f32> {
        let [first, second] = &mut self.filters;
        let bass = second.next(first.next(x));
        self.sum += bass * bass;
        self.count += 1;
        if self.count < STEP {
            return None;
        }
        let loud = (self.sum / STEP as f32).sqrt();
        (self.sum, self.count) = (0.0, 0);
        self.peak = (self.peak * 0.9995).max(loud);
        self.since = self.since.saturating_add(1);
        let level = if self.peak > SILENCE { loud / self.peak } else { 0.0 };
        let lowest = self.levels.iter().copied().reduce(f32::min);
        let rise = lowest.map_or(0.0, |low| (level - low).max(0.0));
        let usual = self.rises.iter().sum::<f32>() / self.rises.len().max(1) as f32;
        self.levels.push_back(level);
        if self.levels.len() > 4 {
            self.levels.pop_front();
        }
        self.rhythm.add((1.0 + 20.0 * level).ln(), sensitivity);
        self.rises.push_back(rise);
        if self.rises.len() > 150 {
            self.rises.pop_front();
        }
        let needed = 0.45 - 0.0035 * sensitivity.clamp(0, 100) as f32;
        // Only once some of the music has been heard.
        if rise < needed.max(1.5 * usual) || self.since < APART || self.rises.len() < 20 {
            return None;
        }
        self.since = 0;
        Some(level.clamp(0.4, 1.0))
    }
}

/// Finds how fast a song goes and when its beats are, from several seconds of
/// it. That way the next beat is known before it comes, where noticing each
/// one would always be too late. All times are in steps.
#[derive(Default)]
struct Rhythm {
    before: [f32; 2],
    /// How much louder it got in each of the last steps.
    rises: VecDeque<f32>,
    steps: u64,
    /// From one beat to the next, and when one of them was.
    gap: f64,
    beat: f64,
    /// How clear the rhythm is, from 0 to 1, and how hard the last beats were.
    sure: f32,
    drive: f32,
    /// How many times in a row the beats were elsewhere.
    off: u32,
}

impl Rhythm {
    /// How long it listens back, and how often it thinks about it.
    const MEMORY: usize = 700;
    const EVERY: u64 = 20;
    /// By how much a beat is noticed after its start.
    const NOTICED: f64 = 1.0;
    /// From 182 to 60 beats a minute.
    const GAPS: std::ops::RangeInclusive<usize> = 33..=100;

    fn add(&mut self, loud: f32, sensitivity: i32) {
        self.rises.push_back((loud - self.before[1]).max(0.0));
        self.before = [loud, self.before[0]];
        if self.rises.len() > Self::MEMORY {
            self.rises.pop_front();
        }
        self.steps += 1;
        if self.steps.is_multiple_of(Self::EVERY) && self.rises.len() >= 250 {
            self.think(sensitivity);
        }
    }

    fn think(&mut self, sensitivity: i32) {
        let n = self.rises.len();
        let raw: Vec<f32> = self.rises.iter().copied().collect();
        let near = |i: usize| raw[i.min(n - 1)];
        // A little wider, as nobody plays to the hundredth of a second.
        let wide: Vec<f32> = (0..n).map(|i| 0.25 * near(i.saturating_sub(1)) + 0.5 * raw[i] + 0.25 * near(i + 1)).collect();
        let usual = wide.iter().sum::<f32>() / n as f32;
        let x: Vec<f32> = wide.iter().map(|v| v - usual).collect();
        // How much it is like itself some time later.
        let alike: Vec<f32> = (0..n - 40).map(|lag| (0..n - lag).map(|i| x[i] * x[i + lag]).sum::<f32>() / (n - lag) as f32).collect();
        if alike[0] < 1e-6 {
            (self.sure, self.drive) = (0.0, 0.0);
            return;
        }
        let alike_at = |lag: f64| {
            let (whole, part) = (lag as usize, lag.fract() as f32);
            if whole + 1 < alike.len() { alike[whole] * (1.0 - part) + alike[whole + 1] * part } else { 0.0 }
        };
        let score = |gap: f64| {
            let usual = ((gap / 50.0).log2() / 0.9) as f32;
            let kept = if self.sure > 0.0 && (gap / self.gap - 1.0).abs() < 0.03 { 1.2 } else { 1.0 };
            (alike_at(gap) + 0.7 * alike_at(2.0 * gap) + 0.5 * alike_at(4.0 * gap)) * (-0.5 * usual * usual).exp() * kept
        };
        let best = |from: f64, to: f64, by: f64, score: &dyn Fn(f64) -> f32| {
            let all = (0..=((to - from) / by).round() as usize).map(|i| from + by * i as f64);
            all.map(|v| (score(v), v)).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or_default().1
        };
        let gap = best(*Self::GAPS.start() as f64, *Self::GAPS.end() as f64, 0.5, &score);
        // Exactly, over as many beats as are remembered.
        let many = |gap: f64| (1..=8).map(|k| alike_at(gap * f64::from(k))).sum::<f32>();
        let gap = best(gap - 1.0, gap + 1.0, 0.02, &many);
        // When the beats are: where most of the rises come together.
        let wide_at = |at: f64| {
            let (whole, part) = (at.max(0.0) as usize, at.max(0.0).fract() as f32);
            if whole + 1 < n { wide[whole] * (1.0 - part) + wide[whole + 1] * part } else { 0.0 }
        };
        let end = (n - 2) as f64;
        let beats = |back: f64| (0..).map(move |k| end - back - gap * f64::from(k)).take_while(|&at| at >= 0.0);
        let together = |back: f64| beats(back).zip(0..).map(|(at, k)| wide_at(at) * 0.93f32.powi(k)).sum::<f32>();
        let back = best(0.0, gap, 0.2, &together);
        let count = beats(back).count().max(1) as f32;
        let hard = beats(back).map(wide_at).sum::<f32>() / count;
        let clear = hard / usual.max(1e-6) - (2.8 - 0.016 * sensitivity.clamp(0, 100) as f32);
        let sure = if alike_at(gap) > 0.12 * alike[0] { clear.clamp(0.0, 1.0) } else { 0.0 };
        let last: Vec<f32> = beats(back).take(3).map(|at| (0..5).map(|i| wide_at(at + f64::from(i) - 2.0)).fold(0.0, f32::max)).collect();
        let drive = (last.iter().sum::<f32>() / last.len().max(1) as f32 / hard.max(1e-6)).clamp(0.0, 1.0);

        let start = self.steps as f64 - n as f64;
        let beat = start + end - back - Self::NOTICED;
        // Which of the known beats this is, and by how much of a beat off.
        let known = self.sure > 0.0 && (gap / self.gap - 1.0).abs() < 0.04;
        let nearest = if known { self.beat + ((beat - self.beat) / gap).round() * gap } else { beat };
        let off = beat - nearest;
        if known && off.abs() > 0.15 * gap && self.off < 4 {
            // Perhaps only a few other drums.
            self.off += 1;
            self.beat = nearest;
        } else {
            self.beat = if known && off.abs() <= 0.15 * gap { nearest + 0.5 * off } else { beat };
            self.off = 0;
        }
        (self.gap, self.sure, self.drive) = (gap, sure, drive);
    }

    /// How many steps ago a beat was, if there is a rhythm.
    fn now(&self) -> Option<Beat> {
        (self.sure > 0.0).then(|| Beat {
            ago: ((self.steps as f64 - self.beat) / STEPS) as f32,
            gap: (self.gap / STEPS) as f32,
            sure: self.sure,
            drive: self.drive,
        })
    }
}

/// How many steps there are in a second.
const STEPS: f64 = (RATE / STEP) as f64;

/// A beat, and those before and after it, in seconds.
#[derive(Clone, Copy, Debug)]
struct Beat {
    ago: f32,
    gap: f32,
    sure: f32,
    drive: f32,
}

/// What the camera does to the music. Everything in it flows: a beat is a push
/// that builds up and fades, and between beats it keeps swaying in time.
struct Dance {
    /// Seconds from one beat to the next.
    gap: f32,
    /// Goes up by one with each beat, and how much of that is still to be made
    /// up for, as it runs ahead or behind.
    phase: f32,
    late: f32,
    /// Whether the beats of this song are halfway between those found, as
    /// tapping along told.
    between: bool,
    /// How clear the rhythm is, now and as last heard, and the same for how
    /// hard its beats are.
    sure: [f32; 2],
    drive: [f32; 2],
    /// Without a rhythm: what is left of the last beat, and that without its
    /// sudden start.
    hit: f32,
    punch: f32,
    /// How loud it is now, in the last second and in the last while.
    level: f32,
    loud: f32,
    usual: f32,
    /// How long nothing was heard.
    quiet: f32,
}

/// How far to go in this time towards something that takes `takes` seconds.
fn share(time: f32, takes: f32) -> f32 {
    1.0 - (-time / takes).exp()
}

impl Dance {
    const NEW: Self = Self {
        gap: 0.5,
        phase: 0.0,
        late: 0.0,
        between: false,
        sure: [0.0; 2],
        drive: [0.0; 2],
        hit: 0.0,
        punch: 0.0,
        level: 0.0,
        loud: 0.0,
        usual: 0.0,
        quiet: 0.0,
    };

    /// Falls in with the rhythm, without a jump.
    fn follow(&mut self, beat: Option<Beat>) {
        self.quiet = 0.0;
        let Some(beat) = beat else {
            self.sure[1] = 0.0;
            return;
        };
        self.gap = beat.gap;
        let off = beat.ago / beat.gap + if self.between { 0.5 } else { 0.0 } - self.phase;
        self.late = off - off.round();
        // Nothing to be seen yet, so it can start right.
        if self.sure[0] < 0.02 {
            self.phase = (self.phase + std::mem::take(&mut self.late)).rem_euclid(2.0);
        }
        (self.sure[1], self.drive[1]) = (beat.sure, beat.drive);
    }

    fn step(&mut self, time: f32) {
        self.quiet += time;
        if self.quiet > 1.0 {
            self.sure[1] = 0.0;
        }
        let caught_up = self.late * share(time, 0.2);
        self.late -= caught_up;
        self.phase = (self.phase + time / self.gap + caught_up).rem_euclid(2.0);
        self.sure[0] += (self.sure[1] - self.sure[0]) * share(time, 0.5);
        self.drive[0] += (self.drive[1] - self.drive[0]) * share(time, 0.25);
        self.hit *= (-time / 0.17).exp();
        self.punch += (self.hit - self.punch) * share(time, 0.03);
        self.loud += (self.level - self.loud) * share(time, 0.8);
        self.usual += (self.level - self.usual) * share(time, 8.0);
    }

    /// How far a beat pushes this many seconds later: all the way exactly when
    /// it is heard, after a short start before it.
    fn push(&self, later: f32) -> f32 {
        const START: f32 = 0.08;
        let since = (self.phase + later / self.gap).rem_euclid(1.0) * self.gap;
        let started = (1.0 - (self.gap - since) / START).clamp(0.0, 1.0);
        let push = (-since / (0.3 * self.gap)).exp().max(started * started * (3.0 - 2.0 * started));
        let (sure, loud) = (self.sure[0], (2.5 * self.loud).min(1.0));
        push * self.drive[0] * loud * sure + self.punch * (1.0 - sure)
    }

    /// What to add to the camera.
    fn moves(&self, music: &Music) -> [Option<f32>; COUNT] {
        use std::f32::consts::PI;
        let later = -music.timing.clamp(-MOST_TIMING, MOST_TIMING) as f32 / 1000.0;
        let mut push = [None; COUNT];
        let by = music.strength.clamp(0, 100) as f32 / 50.0;
        if music.view {
            push[VIEW] = Some(-5.0 * by * self.push(later));
        }
        if music.breathe {
            push[ZOOM] = Some((-12.0 * by * (self.loud - self.usual)).clamp(-8.0, 8.0));
        }
        if music.sway {
            // From one side to the other and back in two beats, and down a
            // little with each.
            let (phase, sway) = (self.phase + later / self.gap, self.sure[0] * (2.5 * self.loud).min(1.0));
            push[TURN] = Some(3.0 * by * sway * (PI * phase).cos());
            push[TILT] = Some(1.2 * by * sway * (2.0 * PI * phase).cos());
        }
        push
    }
}

/// How far the timing can be set, in milliseconds.
pub const MOST_TIMING: i32 = 300;

static DANCE: Mutex<(Dance, Option<Instant>)> = Mutex::new((Dance::NEW, None));

/// The dance as it is at this moment.
fn dance<T>(read: impl FnOnce(&mut Dance) -> T) -> T {
    let mut dance = DANCE.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let mut time = dance.1.map_or(0.0, |t| (now - t).as_secs_f32().min(5.0));
    dance.1 = Some(now);
    while time > 0.0 {
        dance.0.step(time.min(0.005));
        time -= 0.005;
    }
    read(&mut dance.0)
}

/// What was heard: how loud it is, a beat if one was just noticed, and the
/// rhythm, if there is one.
struct Heard {
    level: f32,
    hit: Option<f32>,
    beat: Option<Beat>,
}

/// Taps needed, of which the first few only find the beat.
pub const TAPS: usize = 14;
const FIRST: usize = 4;

/// For a picture of the tab: a song with a beat every half second.
#[cfg(test)]
pub fn pretend() {
    *STATUS.lock().unwrap() = Some(Status { song: Some("Someone - A song".to_owned()), message: String::new() });
    let now = Instant::now();
    let loud = |ago: f32| (-((-ago).rem_euclid(0.5)) * 7.0).exp();
    let sound = (0..400).rev().filter_map(|i| Some((now.checked_sub(Duration::from_millis(i * 10))?, loud(i as f32 / 100.0))));
    *HEARD.lock().unwrap() = sound.collect();
    dance(|d| (d.sure, d.drive, d.phase, d.gap, d.loud) = ([1.0; 2], [1.0; 2], 0.0, 0.5, 1.0));
}

/// Of each tap, how many beats after one it was, from 0 to 1.
static TAPPED: Mutex<Option<Vec<f32>>> = Mutex::new(None);

/// Starts tapping along, or gives it up.
pub fn tapping(on: bool) {
    *TAPPED.lock().unwrap_or_else(|e| e.into_inner()) = on.then(Vec::new);
}

/// How many taps there are, while tapping along.
pub fn taps() -> Option<usize> {
    TAPPED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(Vec::len)
}

/// Taken when a beat is heard. The last one gives the timing in milliseconds,
/// or an error if the taps were not in time with the beats.
pub fn tap() -> Option<Result<i32, String>> {
    let (phase, gap) = dance(|d| (d.phase.rem_euclid(1.0), d.gap));
    let mut tapped = TAPPED.lock().unwrap_or_else(|e| e.into_inner());
    let all = tapped.as_mut()?;
    all.push(phase);
    if all.len() < TAPS {
        return None;
    }
    let all = tapped.take()?;
    drop(tapped);
    let Some((late, between)) = tapped_late(&all[FIRST..], gap) else {
        return Some(Err("Those taps were not in time with the beats. Try again, with one tap for each beat.".to_owned()));
    };
    if between {
        dance(|d| {
            d.between = !d.between;
            d.phase = (d.phase + 0.5).rem_euclid(2.0);
        });
    }
    Some(Ok(late))
}

/// By how many milliseconds the taps come after the beats, and whether they
/// were for the beats halfway between: no headphones are that slow.
fn tapped_late(taps: &[f32], gap: f32) -> Option<(i32, bool)> {
    use std::f32::consts::TAU;
    let (x, y) = taps.iter().fold((0.0, 0.0), |(x, y), t| (x + (TAU * t).cos(), y + (TAU * t).sin()));
    let together = x.hypot(y) / taps.len().max(1) as f32;
    if together < 0.75 {
        return None;
    }
    let late = y.atan2(x) / TAU;
    let between = late.abs() > 0.3 && late.abs() * gap > 0.13;
    let late = if between { late - 0.5 * late.signum() } else { late };
    Some(((late * gap * 1000.0).round() as i32, between))
}

/// How loud the bass was, and when, for the picture of it.
static HEARD: Mutex<VecDeque<(Instant, f32)>> = Mutex::new(VecDeque::new());

/// How much of it is shown, in seconds.
pub const SHOWN: f32 = 4.0;
/// And how far ahead, where only the beats to come are known.
pub const AHEAD: f32 = 1.0;

/// Where in the picture a moment so long ago is, from 0 at the left to 1.
pub fn across(ago: f32) -> f32 {
    (SHOWN - ago) / (SHOWN + AHEAD)
}

/// What there is to draw. All are told by how many seconds ago they were, below
/// 0 for what is to come.
#[derive(Default)]
pub struct Picture {
    /// How loud the bass was, the oldest first.
    pub sound: Vec<(f32, f32)>,
    /// How loud it will be if the song goes on as it did.
    pub expected: Vec<(f32, f32)>,
    /// When the camera moves to a beat.
    pub beats: Vec<f32>,
}

/// What can't have been heard yet is taken from the same place some beats ago:
/// four if that isn't too long, as most songs repeat after those.
fn expected(sound: &[(f32, f32)], gap: f32) -> Vec<(f32, f32)> {
    let Some(back) = [4.0, 2.0, 1.0].map(|n| n * gap).into_iter().find(|b| (AHEAD..=SHOWN).contains(b)) else {
        return Vec::new();
    };
    sound.iter().map(|&(ago, loud)| (ago - back, loud)).filter(|s| (-AHEAD..0.0).contains(&s.0)).collect()
}

/// The last seconds and the next.
pub fn picture(music: &Music) -> Picture {
    let sound: Vec<(f32, f32)> = {
        let heard = HEARD.lock().unwrap_or_else(|e| e.into_inner());
        heard.iter().map(|(when, loud)| (when.elapsed().as_secs_f32(), *loud)).collect()
    };
    let (gap, beats) = dance(|d| {
        if d.sure[0] < 0.2 {
            return (None, Vec::new());
        }
        let last = d.phase.rem_euclid(1.0) * d.gap - music.timing as f32 / 1000.0;
        (Some(d.gap), (-12..40).map(|k| last + k as f32 * d.gap).filter(|ago| (-AHEAD..SHOWN).contains(ago)).collect())
    });
    let expected = gap.map(|gap| expected(&sound, gap)).unwrap_or_default();
    Picture { sound, expected, beats }
}

fn take_in(heard: Heard) {
    {
        let mut sound = HEARD.lock().unwrap_or_else(|e| e.into_inner());
        sound.push_back((Instant::now(), heard.level));
        while sound.front().is_some_and(|s| s.0.elapsed().as_secs_f32() > SHOWN) {
            sound.pop_front();
        }
    }
    dance(|d| {
        d.level = heard.level;
        d.hit = d.hit.max(heard.hit.unwrap_or(0.0));
        d.follow(heard.beat);
    });
}

/// How much of the last beat is left, from 1 to 0.
pub fn pulse(music: &Music) -> f32 {
    dance(|d| d.push(-music.timing as f32 / 1000.0)).clamp(0.0, 1.0)
}

/// Beats a minute, while there is a rhythm.
pub fn tempo() -> Option<f32> {
    dance(|d| (d.sure[0] > 0.2).then_some(60.0 / d.gap))
}

/// What to add to the camera right now, for each part that moves.
pub fn push(music: &Music) -> [Option<f32>; COUNT] {
    if music.on { dance(|d| d.moves(music)) } else { [None; COUNT] }
}

/// What the window shows of it.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Status {
    pub song: Option<String>,
    pub message: String,
}

static STATUS: Mutex<Option<Status>> = Mutex::new(None);

pub fn status() -> Status {
    STATUS.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

/// Spotify's programs, the one that started the others first.
fn spotify() -> Vec<u32> {
    let mut found = Vec::new();
    // SAFETY: the entry is as large as it says, and the handle is closed.
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if list == INVALID_HANDLE_VALUE {
            return Vec::new();
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(list, &mut entry);
        while more != 0 {
            let name = entry.szExeFile.split(|&c| c == 0).next().unwrap_or_default();
            if String::from_utf16_lossy(name).eq_ignore_ascii_case("Spotify.exe") {
                found.push((entry.th32ProcessID, entry.th32ParentProcessID));
            }
            more = Process32NextW(list, &mut entry);
        }
        CloseHandle(list);
    }
    let started_by_another: Vec<bool> = found.iter().map(|f| found.iter().any(|o| o.0 == f.1)).collect();
    let mut ids: Vec<(bool, u32)> = started_by_another.into_iter().zip(found.iter().map(|f| f.0)).collect();
    ids.sort_by_key(|i| i.0);
    ids.into_iter().map(|i| i.1).collect()
}

/// The song in the title of Spotify's window, which only has one while it plays.
fn song(programs: &[u32]) -> Option<String> {
    struct Search<'a> {
        programs: &'a [u32],
        found: Option<String>,
    }
    unsafe extern "system" fn look(window: HWND, search: LPARAM) -> i32 {
        // SAFETY: it is the search below, which outlives the call.
        let search = unsafe { &mut *(search as *mut Search) };
        let mut program = 0;
        // SAFETY: the room is as long as said.
        let title = unsafe {
            GetWindowThreadProcessId(window, &mut program);
            if !search.programs.contains(&program) {
                return 1;
            }
            let mut title = [0u16; 300];
            let length = GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32);
            String::from_utf16_lossy(&title[..length.max(0) as usize])
        };
        if title.contains(" - ") {
            search.found = Some(title);
        }
        i32::from(search.found.is_none())
    }
    let mut search = Search { programs, found: None };
    // SAFETY: as above.
    unsafe { EnumWindows(Some(look), &raw mut search as LPARAM) };
    search.found
}

/// Listens on the side whenever the settings say so.
pub fn start(shared: Arc<Shared>) {
    std::thread::spawn(move || {
        let _ = wasapi::initialize_mta();
        loop {
            if wanted(&shared).is_some() {
                let message = match spotify().first() {
                    None => "Start Spotify on this PC and play something.".to_owned(),
                    Some(&program) => match listen(program, &mut || follow(&shared, program), &mut take_in) {
                        Ok(()) => String::new(),
                        Err(e) => format!("Spotify can't be heard: {e}"),
                    },
                };
                tell(&shared, Status { song: None, message });
            } else {
                tell(&shared, Status::default());
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}

/// How sensitive to be, while the music is to be listened to.
fn wanted(shared: &Shared) -> Option<i32> {
    let state = shared.state();
    let music = &state.settings.music;
    music.on.then_some(music.sensitivity)
}

/// Keeps the song up to date, and tells when to stop listening.
fn follow(shared: &Shared, program: u32) -> Option<i32> {
    let programs = spotify();
    let sensitivity = wanted(shared).filter(|_| programs.first() == Some(&program))?;
    let song = song(&programs);
    let message = if song.is_some() { "" } else { "Spotify is paused." }.to_owned();
    tell(shared, Status { song, message });
    Some(sensitivity)
}

fn tell(shared: &Shared, now: Status) {
    let mut status = STATUS.lock().unwrap_or_else(|e| e.into_inner());
    if status.as_ref() != Some(&now) {
        // Another song has its beats elsewhere.
        if status.as_ref().is_none_or(|s| s.song != now.song) {
            dance(|d| d.between = false);
        }
        *status = Some(now);
        shared.repaint_ui();
    }
}

/// Hears one program and those it started, until `go_on`, which is asked now
/// and then, gives nothing.
fn listen(program: u32, go_on: &mut dyn FnMut() -> Option<i32>, heard: &mut dyn FnMut(Heard)) -> Result<(), String> {
    let error = |e: wasapi::WasapiError| e.to_string();
    let format = WaveFormat::new(32, 32, SampleType::Float, RATE, 2, None);
    let mut client = AudioClient::new_application_loopback_client(program, true).map_err(error)?;
    let mode = StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 200_000 };
    client.initialize_client(&format, Direction::Capture, mode, None).map_err(error)?;
    let event = client.set_get_eventhandle().map_err(error)?;
    let capture = client.get_audiocaptureclient().map_err(error)?;
    client.start_stream().map_err(error)?;
    let mut beats = Beats::default();
    let mut bytes: VecDeque<u8> = VecDeque::new();
    let mut asked = Instant::now();
    let (started, mut taken, mut delay, mut hit) = (Instant::now(), 0u64, f64::INFINITY, None);
    let Some(mut sensitivity) = go_on() else { return Ok(()) };
    loop {
        // There may be nothing for as long as nothing plays.
        let _ = event.wait_for_event(100);
        while capture.get_next_packet_size().map_err(error)?.unwrap_or(0) > 0 {
            capture.read_from_device_to_deque(&mut bytes).map_err(error)?;
        }
        let whole = bytes.len() / 8 * 8;
        let sound: Vec<u8> = bytes.drain(..whole).collect();
        for both in sound.as_chunks::<8>().0 {
            let [left, right] = [0, 4].map(|i| f32::from_le_bytes([both[i], both[i + 1], both[i + 2], both[i + 3]]));
            taken += 1;
            if let Some(strong) = beats.next((left + right) / 2.0, sensitivity) {
                hit = Some(strong);
            }
        }
        // Sound comes in pieces, some of them late. The one that came soonest
        // tells how the time in the sound goes with that of the clock.
        let sound_time = taken as f64 / RATE as f64;
        let behind = started.elapsed().as_secs_f64() - sound_time;
        delay = if behind > delay + 0.15 || behind < delay { behind } else { delay + 1e-5 };
        let beat = beats.rhythm.now().map(|beat| Beat { ago: beat.ago + (beats.count as f64 / RATE as f64 + behind - delay) as f32, ..beat });
        heard(Heard { level: beats.level(), hit: hit.take(), beat: beat.filter(|_| whole > 0 || behind - delay < 0.1) });
        if asked.elapsed() > Duration::from_secs(1) {
            asked = Instant::now();
            let Some(now) = go_on() else { break };
            sensitivity = now;
        }
    }
    client.stop_stream().map_err(error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    /// Drums at 120 beats a minute, with a lasting tone, a bass line and hiss
    /// that are not beats.
    fn drums(i: usize) -> f32 {
        let t = i as f32 / RATE as f32;
        let since = t % 0.5;
        let kick = (TAU * 55.0 * since).sin() * (-since * 14.0).exp();
        let hats = (fastrand::f32() - 0.5) * (-(t % 0.125) * 60.0).exp();
        0.6 * kick + 0.15 * (TAU * 440.0 * t).sin() + 0.08 * (TAU * 80.0 * t).sin() + 0.2 * hats
    }

    fn beats_at(sound: impl Fn(usize) -> f32, seconds: usize) -> Vec<f32> {
        let mut beats = Beats::default();
        (0..seconds * RATE).filter(|&i| beats.next(sound(i), 50).is_some()).map(|i| i as f32 / RATE as f32).collect()
    }

    #[test]
    fn beats_are_found_when_they_are_played_loud_or_quiet() {
        for volume in [1.0, 0.02] {
            let found = beats_at(|i| volume * drums(i), 12);
            assert!((21..=24).contains(&found.len()), "{found:?}");
            // Within a few hundredths of a second.
            assert!(found.iter().all(|t| t % 0.5 < 0.06), "{found:?}");
        }
    }

    #[test]
    fn what_comes_is_expected_as_it_was_four_beats_ago() {
        // Every tenth of a second, as loud as it is long ago.
        let sound: Vec<(f32, f32)> = (0..40).rev().map(|i| (i as f32 / 10.0 + 0.05, i as f32)).collect();
        let next = expected(&sound, 0.5);
        assert_eq!(next.iter().map(|s| s.1).collect::<Vec<_>>(), (10..20).rev().map(|i| i as f32).collect::<Vec<_>>());
        assert!((next[0].0 + 0.05).abs() < 1e-4 && (next[9].0 + 0.95).abs() < 1e-4);
        assert_eq!(expected(&sound, 1.5).len(), 10, "two of the slowest");
        assert!(expected(&[], 0.5).is_empty());
    }

    #[test]
    fn tapping_along_sets_the_timing() {
        let around = |late: f32| (0..10).map(|i| (late + 0.03 * ((i % 3) as f32 - 1.0)).rem_euclid(1.0)).collect::<Vec<_>>();
        // Half a second from beat to beat.
        for (late, expected) in [(0.1, (50, false)), (-0.06, (-30, false)), (0.0, (0, false)), (0.56, (30, true)), (0.44, (-30, true))] {
            let (ms, between) = tapped_late(&around(late), 0.5).unwrap();
            assert!((ms - expected.0).abs() <= 3 && between == expected.1, "{late}: {ms} {between}");
        }
        // Twice as fast as the beats, and anywhere.
        assert_eq!(tapped_late(&[0.0, 0.5, 0.0, 0.5, 0.0, 0.5], 0.5), None);
        assert_eq!(tapped_late(&[0.0, 0.3, 0.7, 0.1, 0.5, 0.9], 0.5), None);
    }

    #[test]
    fn what_has_no_beat_has_none() {
        assert!(beats_at(|_| 0.0, 5).is_empty());
        let tone = beats_at(|i| 0.5 * (TAU * 70.0 * i as f32 / RATE as f32).sin(), 8);
        assert!(tone.is_empty(), "{tone:?}");
        let high = beats_at(|i| 0.5 * (TAU * 2000.0 * i as f32 / RATE as f32).sin(), 8);
        assert!(high.is_empty(), "{high:?}");
    }

    /// What the camera does to a sound, every hundredth of a second, as it
    /// would while the sound comes in.
    fn danced(sound: impl Fn(usize) -> f32, seconds: usize) -> (Dance, Vec<[Option<f32>; COUNT]>) {
        let (mut dance, mut beats, mut all) = (Dance::NEW, Beats::default(), Vec::new());
        for step in 0..seconds * 100 {
            let hit = (0..STEP).filter_map(|i| beats.next(sound(step * STEP + i), 50)).last();
            dance.level = beats.level();
            dance.hit = dance.hit.max(hit.unwrap_or(0.0));
            dance.follow(beats.rhythm.now());
            all.push(dance.moves(&Music::OFF));
            dance.step(0.01);
        }
        (dance, all)
    }

    /// A song with its beats this far apart, with drums between them.
    fn song(gap: f32) -> impl Fn(usize) -> f32 {
        move |i| {
            let t = i as f32 / RATE as f32;
            let (beat, since) = ((t / gap) as usize, t % gap);
            let kick = |since: f32| (TAU * 55.0 * since).sin() * (-since * 14.0).exp();
            // One more between the third beat and the fourth.
            let between = if beat % 4 == 2 && since > gap / 2.0 { 0.6 * kick(since - gap / 2.0) } else { 0.0 };
            let hats = (fastrand::f32() - 0.5) * (-(t % (gap / 4.0)) * 60.0).exp();
            0.5 * (kick(since) + between) + 0.1 * (TAU * 440.0 * t).sin() + 0.1 * (TAU * 80.0 * t).sin() + 0.15 * hats
        }
    }

    #[test]
    fn it_flows_and_keeps_time() {
        std::thread::scope(|scope| {
            for gap in [0.36f32, 0.4412, 0.5, 0.6283, 0.74] {
                scope.spawn(move || {
                    let (dance, all) = danced(song(gap), 16);
                    assert!((dance.gap - gap).abs() < 0.003, "{gap}: {}", dance.gap);
                    // Never a jump: a tenth of the way at most in a hundredth of a second.
                    for (part, most) in [(VIEW, 1.5), (TURN, 0.4), (TILT, 0.3), (ZOOM, 0.3)] {
                        let jump = all.windows(2).map(|w| (w[1][part].unwrap() - w[0][part].unwrap()).abs()).fold(0.0, f32::max);
                        assert!(jump < most, "{gap}: {part} by {jump}");
                    }
                    // Furthest in when the beat is heard, not after it.
                    let view = |i: usize| all[i][VIEW].unwrap();
                    for beat in (8.0 / gap) as usize..(15.0 / gap) as usize {
                        let at = beat as f32 * gap * 100.0;
                        let around = (at - gap * 50.0) as usize..(at + gap * 50.0) as usize;
                        let most = around.min_by(|&a, &b| view(a).total_cmp(&view(b))).unwrap();
                        assert!((most as f32 - at).abs() <= 2.5, "{gap}: beat {beat} at {at}, but {most}");
                        assert!(view(most) < -2.0, "{gap}: only {}", view(most));
                    }
                    // One side at one beat, the other at the next.
                    let turn = |beat: usize| all[(beat as f32 * gap * 100.0) as usize][TURN].unwrap();
                    let last = (15.0 / gap) as usize;
                    assert!(turn(last) * turn(last - 1) < 0.0 && turn(last).abs() > 1.5 && turn(last - 1).abs() > 1.5);
                });
            }
        });
    }

    #[test]
    fn it_finds_its_way_into_the_next_song() {
        let (first, second) = (song(0.5), song(0.42));
        let (dance, all) = danced(|i| if i < 10 * RATE { first(i) } else { second(i - 10 * RATE) }, 22);
        assert!((dance.gap - 0.42).abs() < 0.003, "{}", dance.gap);
        let at = 1000.0 + 26.0 * 42.0;
        let most = (at as usize - 21..at as usize + 21).min_by(|&a, &b| all[a][VIEW].unwrap().total_cmp(&all[b][VIEW].unwrap())).unwrap();
        assert!((most as f32 - at).abs() <= 2.5, "{at}, but {most}");
    }

    #[test]
    fn the_timing_can_be_set() {
        let (mut dance, _) = danced(song(0.5), 10);
        (dance.phase, dance.late) = (0.9, 0.0);
        let with = |timing| dance.moves(&Music { timing, ..Music::OFF })[VIEW].unwrap();
        // The beat is 50 ms away.
        assert!(with(-50) < with(0) && with(0) < with(50), "{} {} {}", with(-50), with(0), with(50));
    }

    #[test]
    fn it_comes_to_rest_when_the_music_stops() {
        let (mut dance, _) = danced(song(0.5), 10);
        dance.level = 0.0;
        (0..6000).for_each(|_| dance.step(0.01));
        assert!(dance.moves(&Music::OFF).iter().flatten().all(|p| p.abs() < 0.02));
        // Only what is chosen moves.
        let only = Music { breathe: false, sway: false, ..Music::OFF };
        assert_eq!(dance.moves(&only).iter().flatten().count(), 1);
        assert_eq!(push(&Music::OFF), [None; COUNT]);
    }

    /// Plays drums, far too quiet to hear, and listens to this program itself.
    #[test]
    #[ignore]
    fn a_program_is_heard() {
        wasapi::initialize_mta().ok().unwrap();
        let play = std::thread::spawn(|| {
            wasapi::initialize_mta().ok().unwrap();
            let device = wasapi::DeviceEnumerator::new().unwrap().get_default_device(Direction::Render).unwrap();
            let mut client = device.get_iaudioclient().unwrap();
            let format = WaveFormat::new(32, 32, SampleType::Float, RATE, 2, None);
            let mode = StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 500_000 };
            client.initialize_client(&format, Direction::Render, mode, None).unwrap();
            let event = client.set_get_eventhandle().unwrap();
            let render = client.get_audiorenderclient().unwrap();
            client.start_stream().unwrap();
            let mut i = 0;
            while i < 7 * RATE {
                let frames = client.get_available_space_in_frames().unwrap() as usize;
                let bytes: Vec<u8> = (i..i + frames).flat_map(|i| [0.004 * drums(i); 2]).flat_map(f32::to_le_bytes).collect();
                render.write_to_device(&bytes, None).unwrap();
                i += frames;
                event.wait_for_event(1000).unwrap();
            }
        });
        let started = Instant::now();
        let mut found = Vec::new();
        let mut go_on = || (started.elapsed() < Duration::from_secs(6)).then_some(50);
        listen(std::process::id(), &mut go_on, &mut |heard| found.extend(heard.hit.map(|s| (started.elapsed().as_secs_f32(), s)))).unwrap();
        play.join().unwrap();
        println!("{found:?}");
        assert!((9..=13).contains(&found.len()), "{} beats", found.len());
        let gaps: Vec<f32> = found.windows(2).map(|w| w[1].0 - w[0].0).collect();
        assert!(gaps.iter().all(|g| (0.4..0.6).contains(g)), "{gaps:?}");
    }

    /// Needs Spotify playing. Tells how well the beats it expects go with the
    /// hits that are heard, without keeping any sound.
    #[test]
    #[ignore]
    fn follows_what_spotify_plays() {
        wasapi::initialize_mta().ok().unwrap();
        let program = spotify()[0];
        let started = Instant::now();
        let (mut told, mut off) = (0, Vec::new());
        let mut go_on = || (started.elapsed() < Duration::from_secs(35)).then_some(50);
        listen(program, &mut go_on, &mut |heard| {
            let Some(beat) = heard.beat else { return };
            if heard.hit.is_some() {
                let part = beat.ago / beat.gap;
                off.push(((part - part.round()) * beat.gap * 1000.0) as i32);
            }
            if started.elapsed().as_secs() > told {
                told = started.elapsed().as_secs() + 2;
                println!("{:5.1} s: {:.1} bpm, sure {:.2}, drive {:.2}, hits off by {:?} ms", started.elapsed().as_secs_f32(), 60.0 / beat.gap, beat.sure, beat.drive, std::mem::take(&mut off));
            }
        }).unwrap();
    }
}
