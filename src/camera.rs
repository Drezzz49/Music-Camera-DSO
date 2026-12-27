//! The game's camera: where it is and how it looks at the player. Its numbers
//! are changed in the running game from outside, and only while the
//! music moves it. Everything goes back to the game's own once it is let go.

use crate::engine::{self, Shared};
use crate::memory::{self, Process, follow as pointer};
use crate::music::{self, Music};
use crate::scan;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const COUNT: usize = 4;
/// How far it is from the character.
pub const ZOOM: usize = 0;
/// How wide the view is.
pub const VIEW: usize = 1;
/// How steeply it looks down, and from which side.
pub const TILT: usize = 2;
pub const TURN: usize = 3;

/// Which of the numbers read from the game each is.
const PLACES: [usize; COUNT] = [5, 12, 10, 11];

/// How far each is moved from where the game has it, the angles in degrees.
pub type Moves = [Option<f32>; COUNT];

/// Where the numbers read begin, before the first of the settings, and how
/// many there are.
const BEFORE: usize = 0x1c;
const READ: usize = 15;
/// The distance chosen with the mouse wheel, and the least and most of it.
const WHEEL: usize = 0;
const LEAST: usize = 7;
const MOST: usize = 8;

type Numbers = [f32; READ];

/// From degrees to what the game has.
fn unit(field: usize, v: f32) -> f32 {
    if field == ZOOM { v } else { v.to_radians() }
}

/// Whether these can be a camera's numbers: were they elsewhere than thought,
/// they would not look like this.
fn likely(n: &Numbers) -> bool {
    let within = |at: usize, range: std::ops::RangeInclusive<f32>| range.contains(&n[at]);
    // Those from 1 to 4 are of no use here. The second is part of a clock, which
    // may look like anything.
    n[5..].iter().all(|v| v.is_finite())
        && within(LEAST, 0.1..=1000.0)
        && within(MOST, 0.1..=1000.0)
        && within(5, 0.0..=1000.0)
        && within(9, -10.0..=1000.0)
        && within(10, -7.0..=7.0)
        && within(11, -7.0..=7.0)
        && within(12, 0.05..=3.1)
        && within(13, -500.0..=500.0)
        && within(14, -500.0..=500.0)
}

/// What the game had and what was put there instead.
#[derive(Clone, Default, Debug, PartialEq)]
struct Held {
    game: u32,
    camera: usize,
    /// The game's own, in its units.
    normal: [f32; COUNT],
    wrote: [Option<f32>; COUNT],
}

impl Held {
    /// What to write now, in the game's units, given what is there. `push` is
    /// added to the game's own.
    fn step(&mut self, game: u32, camera: usize, now: &Numbers, push: &Moves) -> Vec<(usize, f32)> {
        if (self.game, self.camera) != (game, camera) {
            // A new map has a new camera, which is the game's own.
            *self = Self { game, camera, ..Self::default() };
        }
        let mut writes = Vec::new();
        for (i, at) in PLACES.into_iter().enumerate() {
            let there = now[at];
            // The game changed it since.
            if self.wrote[i].is_none_or(|w| w != there) {
                self.normal[i] = there;
                self.wrote[i] = None;
            }
            if i == ZOOM {
                self.normal[i] = now[WHEEL];
            }
            let aim = push[i].map(|p| self.normal[i] + unit(i, p));
            let put = aim.or(self.wrote[i].map(|_| self.normal[i]));
            if let Some(v) = put.filter(|&v| v != there) {
                writes.push((at, v));
            }
            self.wrote[i] = aim;
        }
        writes
    }

    fn to_json(&self) -> String {
        json!({ "Game": self.game, "Camera": self.camera, "Normal": self.normal, "Wrote": self.wrote }).to_string()
    }

    fn from_json(text: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(text).ok()?;
        let (normal, wrote) = (value["Normal"].as_array()?, value["Wrote"].as_array()?);
        let number = |list: &Vec<Value>, i: usize| list.get(i).and_then(Value::as_f64).map(|v| v as f32);
        let mut held = Self {
            game: value["Game"].as_u64()? as u32,
            camera: value["Camera"].as_u64()? as usize,
            ..Self::default()
        };
        for i in 0..COUNT {
            held.normal[i] = number(normal, i)?;
            held.wrote[i] = number(wrote, i);
        }
        Some(held)
    }
}

static FILE: OnceLock<PathBuf> = OnceLock::new();
static END: AtomicBool = AtomicBool::new(false);

/// What keeps the camera from being moved, for the window. Empty if nothing.
static MESSAGE: Mutex<String> = Mutex::new(String::new());

/// Where what the game had is remembered, should Music Camera end unexpectedly.
pub fn set_file(file: PathBuf) {
    let _ = FILE.set(file);
}

pub fn message() -> String {
    MESSAGE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Follows the settings until the end of Music Camera.
pub struct Follower(Option<JoinHandle<()>>);

impl Follower {
    pub fn start(shared: Arc<Shared>) -> Self {
        Self(Some(std::thread::spawn(move || follow(&shared))))
    }
}

impl Drop for Follower {
    fn drop(&mut self) {
        END.store(true, SeqCst);
        if let Some(thread) = self.0.take() {
            let _ = thread.join();
        }
    }
}

/// The running game, and where in it the world is kept.
struct Link {
    id: u32,
    game: Process,
    world: usize,
    scan: Arc<scan::Scan>,
}

fn connect() -> Result<Link, &'static str> {
    let id = memory::running().ok_or("The game isn't running yet. The camera moves once you are in it.")?;
    let scan = scan::of_game(id).ok_or("Looking through the game…")?;
    let Some(at) = &scan.camera else {
        return Err("The camera wasn't found in this version of the game, so nothing is changed. Look for a newer Music Camera.");
    };
    let game = Process::open(id, true).map_err(|_| "Windows doesn't let Music Camera reach the game. If the game runs as administrator, start Music Camera that way too.")?;
    // One of the game's threads has the world the player is in, in a place that
    // stays the same while the game runs.
    let places = memory::own_memory(&game, id).into_iter().map(|own| own + at.world);
    let world = places.into_iter().find(|&place| pointer(&game, place).and_then(|w| pointer(&game, w + at.player)).is_some()).ok_or(OUTSIDE)?;
    Ok(Link { id, game, world, scan })
}

/// Each would take what the other does to the camera for the game's own.
const OTHER: &str = "Another program is moving the camera, so nothing is changed. Close it to use this one.";
const OUTSIDE: &str = "Enter the game with a character first.";

impl Link {
    /// The camera on the player's character.
    fn camera(&self) -> Option<usize> {
        let camera = self.scan.camera.as_ref()?;
        let character = pointer(&self.game, pointer(&self.game, self.world)? + camera.entity)?;
        let count = memory::u32_at(&self.game, character + camera.parts).filter(|c| (1..=100).contains(c))? as usize;
        let parts = self.game.bytes(pointer(&self.game, character + camera.parts + 8)?, 8 * count);
        parts.as_chunks::<8>().0.iter().map(|p| u64::from_le_bytes(*p) as usize).find(|&p| p > 0xffff && self.is_camera(p))
    }

    /// Known by its table of functions, which has one only cameras have.
    fn is_camera(&self, at: usize) -> bool {
        let (Some(camera), Some(table)) = (&self.scan.camera, pointer(&self.game, at)) else { return false };
        let table = self.game.bytes(table, 0x100);
        table.as_chunks::<8>().0.iter().any(|f| camera.functions.contains(&(u64::from_le_bytes(*f) as usize)))
    }

    fn numbers(&self, camera: usize) -> Option<Numbers> {
        let start = camera + self.scan.camera.as_ref()?.settings - BEFORE;
        let bytes = self.game.bytes(start, 4 * READ);
        let read: Vec<f32> = bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
        read.try_into().ok().filter(likely)
    }

    fn write(&self, camera: usize, at: usize, values: &[f32]) -> bool {
        let Some(found) = &self.scan.camera else { return false };
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        // It may have gone just now, with its map.
        self.is_camera(camera) && self.game.write(camera + found.settings - BEFORE + 4 * at, &bytes).is_ok()
    }
}

fn follow(shared: &Shared) {
    let mut held = FILE.get().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| Held::from_json(&t)).unwrap_or_default();
    let mut saved = held.clone();
    let mut link: Option<Link> = None;
    // The camera has to be there twice before anything is written, so not
    // while a map is still being loaded.
    let mut seen = 0;
    // How to move, as of the last time the settings could be read.
    let mut plan = Music::OFF;
    // When it was last looked for another program that moves the camera.
    let mut checked: Option<Instant> = None;
    let mut other = engine::other_is_open();
    loop {
        let end = END.load(SeqCst);
        if checked.is_none_or(|t| t.elapsed() >= Duration::from_millis(12)) {
            checked = Some(Instant::now());
            other = engine::other_is_open();
        }
        // The window keeps the settings while it is drawn. The camera must not
        // wait for that, or it would stutter.
        if end || other {
            plan = Music::OFF;
        } else if let Some(state) = shared.try_state() {
            plan = state.settings.music;
        }
        let push = music::push(&plan);
        // Often enough for every picture the game draws, while it moves.
        let mut wait = 250;
        let message = match update(&mut link, &mut held, &mut seen, &push) {
            Ok(()) => {
                if push.iter().any(Option::is_some) {
                    wait = 3;
                }
                String::new()
            }
            Err(message) => message.to_owned(),
        };
        let message = if other { OTHER.to_owned() } else { message };
        // Only the game's own numbers and which were changed; what they are
        // changed to may differ every time.
        let changed = |h: &Held| (h.game, h.camera, h.normal, h.wrote.map(|w| w.is_some()));
        if changed(&held) != changed(&saved)
            && (held.wrote.iter().any(Option::is_some) || saved.wrote.iter().any(Option::is_some))
        {
            if let Some(file) = FILE.get() {
                let _ = std::fs::write(file, held.to_json());
            }
            saved = held.clone();
        }
        {
            let mut told = MESSAGE.lock().unwrap_or_else(|e| e.into_inner());
            if *told != message {
                *told = message;
                shared.repaint_ui();
            }
        }
        if end {
            return;
        }
        std::thread::sleep(Duration::from_millis(wait));
    }
}

/// All that is to be written as one piece, with what is there in between. One
/// after the other, the game could draw a picture with only some of them, and
/// the camera would shiver.
fn at_once(now: &Numbers, writes: &[(usize, f32)]) -> Option<(usize, Vec<f32>)> {
    let first = writes.iter().map(|w| w.0).min()?;
    let last = writes.iter().map(|w| w.0).max()?;
    let mut all = *now;
    writes.iter().for_each(|&(at, v)| all[at] = v);
    Some((first, all[first..=last].to_vec()))
}

/// Brings the game's camera to what is wanted.
fn update(link: &mut Option<Link>, held: &mut Held, seen: &mut usize, push: &Moves) -> Result<(), &'static str> {
    if link.as_ref().is_none_or(|l| l.game.ended()) {
        *link = None;
        *seen = 0;
        *link = Some(connect()?);
    }
    let current = link.as_ref().expect("it was just made");
    let Some((camera, numbers)) = current.camera().and_then(|c| Some((c, current.numbers(c)?))) else {
        *seen = 0;
        return Err(OUTSIDE);
    };
    if *seen != camera {
        *seen = camera;
        return Ok(());
    }
    let writes = held.step(current.id, camera, &numbers, push);
    if let Some((at, values)) = at_once(&numbers, &writes)
        && !current.write(camera, at, &values)
    {
        *seen = 0;
        return Err(OUTSIDE);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers() -> Numbers {
        let mut n = [0.0; READ];
        n[WHEEL] = 20.0;
        for (at, v) in [(5, 20.0), (6, 20.0), (LEAST, 10.0), (MOST, 25.0), (9, 25.0), (10, -0.785), (11, -0.785), (12, 0.534), (14, 0.5)] {
            n[at] = v;
        }
        n
    }

    fn put(now: &mut Numbers, writes: &[(usize, f32)]) {
        for &(at, v) in writes {
            now[at] = v;
        }
    }

    const STILL: Moves = [None; COUNT];

    #[test]
    fn nothing_is_written_until_it_moves_and_all_goes_back() {
        let (mut held, mut now) = (Held::default(), numbers());
        assert!(likely(&now));
        assert!(held.step(1, 9, &now, &STILL).is_empty());
        let push = [Some(-4.0), Some(5.0), Some(1.0), Some(-3.0)];
        // Again and again it is moved from the game's own, not further and further.
        for _ in 0..3 {
            let writes = held.step(1, 9, &now, &push);
            put(&mut now, &writes);
            assert_eq!(now[5], 16.0);
            for (at, before, by) in [(12, 0.534, 5f32), (10, -0.785, 1.0), (11, -0.785, -3.0)] {
                assert!((now[at] - before - by.to_radians()).abs() < 1e-6);
            }
        }
        // Known also after an unexpected end.
        let mut held = Held::from_json(&held.to_json()).unwrap();
        let writes = held.step(1, 9, &now, &STILL);
        put(&mut now, &writes);
        assert_eq!(now, numbers());
        assert!(held.step(1, 9, &now, &STILL).is_empty());
    }

    #[test]
    fn all_is_written_as_one_piece() {
        let now = numbers();
        assert_eq!(at_once(&now, &[]), None);
        let (at, values) = at_once(&now, &[(13, 3.0), (10, -1.0)]).unwrap();
        assert_eq!((at, &values[..]), (10, &[-1.0, now[11], now[12], 3.0][..]));
    }

    #[test]
    fn the_wheel_and_new_maps_are_followed() {
        let (mut held, mut now) = (Held::default(), numbers());
        let push = [Some(-2.0), None, None, None];
        let writes = held.step(1, 9, &now, &push);
        put(&mut now, &writes);
        // The wheel sets both numbers, and is followed from there.
        (now[WHEEL], now[5]) = (15.0, 15.0);
        assert_eq!(held.step(1, 9, &now, &push), [(5, 13.0)]);
        now[5] = 13.0;
        assert_eq!(held.step(1, 9, &now, &STILL), [(5, 15.0)]);
        // A new camera has numbers of its own.
        assert!(held.step(1, 10, &numbers(), &STILL).is_empty());
        assert_eq!(held.step(1, 10, &numbers(), &push), [(5, 18.0)]);
    }

    /// A stand-in for the game in this program's own memory.
    #[test]
    fn the_camera_is_found_among_the_parts_and_written() {
        let address = |p: *const u8| p as u64;
        let (other, table) = ([1u64; 32], {
            let mut t = [2u64; 32];
            t[15] = 0x1234_5678;
            t
        });
        let mut camera = vec![0u8; 0x200];
        camera[..8].copy_from_slice(&address(table.as_ptr().cast()).to_le_bytes());
        for (i, n) in numbers().iter().enumerate() {
            camera[0x64 + 4 * i..][..4].copy_from_slice(&n.to_le_bytes());
        }
        let not = [address(other.as_ptr().cast()); 0x40];
        let parts = [address(not.as_ptr().cast()), address(camera.as_ptr())];
        let mut character = vec![0u64; 0x40];
        character[0x70 / 8] = 2;
        character[0x78 / 8] = address(parts.as_ptr().cast());
        let mut world = vec![0u64; 0x100];
        world[0x678 / 8] = address(character.as_ptr().cast());
        let place = [address(world.as_ptr().cast())];
        let found = scan::Camera { world: 0x58, player: 0x670, entity: 0x678, parts: 0x70, settings: 0x80, functions: vec![0x1234_5678] };
        let id = std::process::id();
        let game = Process::open(id, true).unwrap();
        let mut link = Some(Link { id, game, world: place.as_ptr() as usize, scan: Arc::new(scan::Scan { camera: Some(found) }) });
        let (mut held, mut seen) = (Held::default(), 0);
        let push = [Some(-5.0), None, None, None];
        let distance = || unsafe { camera.as_ptr().add(0x64 + 4 * 5).cast::<f32>().read_volatile() };
        // Not the first time it is seen.
        update(&mut link, &mut held, &mut seen, &push).unwrap();
        assert_eq!(distance(), 20.0);
        update(&mut link, &mut held, &mut seen, &push).unwrap();
        assert_eq!(distance(), 15.0);
        update(&mut link, &mut held, &mut seen, &STILL).unwrap();
        assert_eq!(distance(), 20.0);
    }

    /// Only reads the running game: how its camera changes by itself, and how
    /// long reading takes.
    #[test]
    #[ignore]
    fn watches_the_camera_of_the_running_game() {
        while scan::of_game(memory::running().unwrap()).is_none() {
            std::thread::sleep(Duration::from_millis(100));
        }
        let link = connect().map_err(|e| panic!("{e}")).unwrap();
        let started = std::time::Instant::now();
        let (mut before, mut rounds, mut changes, mut missed) = (None, 0, 0, 0);
        while started.elapsed() < Duration::from_secs(8) {
            let now = link.camera().and_then(|c| link.numbers(c));
            rounds += 1;
            missed += u32::from(now.is_none());
            if now != before {
                changes += 1;
                if changes <= 40 {
                    println!("{:6.3} {now:.3?}", started.elapsed().as_secs_f32());
                }
                before = now;
            }
        }
        println!("{rounds} rounds, {changes} changes, {missed} times without a camera");
    }

    #[test]
    fn other_things_are_not_taken_for_a_camera() {
        let mut n = numbers();
        n[12] = 0.0;
        assert!(!likely(&n));
        n[12] = f32::NAN;
        assert!(!likely(&n));
        n = numbers();
        n[1] = f32::NAN;
        assert!(likely(&n), "a clock, not one of the camera's");
    }
}
