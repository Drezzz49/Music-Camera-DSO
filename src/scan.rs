//! Looks through the game's program for what the camera needs of it, so that it
//! keeps working when the game is updated.
//!
//! Functions are found by the names the game carries for its own error
//! messages. Where the game keeps its things is read from the instructions of
//! functions that use them. What isn't found is not used: the parts that need
//! it say so instead.

use crate::memory::{self, Process};
use regex::bytes::Regex;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Ways an instruction can hold a number.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Form {
    /// The address of something in something else, more than 127 bytes on.
    Lea,
    /// The same in a single byte.
    LeaShort,
    /// A number by itself.
    Const,
}

impl Form {
    fn pattern(self) -> String {
        let short = match self {
            Self::Const => return r"(?s-u)[\xb8-\xbf](.{4})".to_owned(),
            Self::Lea => false,
            Self::LeaShort => true,
        };
        // The byte that says which registers, leaving out what is on the stack.
        let all = (0..8u8).flat_map(|m| (0..8u8).map(move |r| (m, r)));
        let used = all.filter(|&(_, r)| r != 4 && !(short && r == 5));
        let bytes: String = used.map(|(m, r)| format!("\\x{:02x}", if short { 0x40 } else { 0x80 } | m << 3 | r)).collect();
        format!(r"(?s-u)[\x48-\x4f]\x8d[{bytes}]{}", if short { "(.)" } else { "(.{4})" })
    }
}

const CAMERA_DRAWS: &str = "void __cdecl Properties::ObserverCameraProperty::OnRender(void)";
const ATTACH: &str = "void __cdecl Game::Entity::AttachProperty(const class Core::Ptr<class Game::Property> &)";
const NEAR: &str = "bool __cdecl Game::ClientGameWorld::IsPlayerCloseToItem(const class Core::Ptr<class Game::GameItem> &) const";
const IN_RANGE: &str = "bool __cdecl Properties::PlayerInputProperty::IsInRange(const class Core::Ptr<class Game::Entity> &) const";
const NAMES: [&str; 4] = [CAMERA_DRAWS, ATTACH, NEAR, IN_RANGE];

/// Where the version this was made for keeps the world, in the storage of the
/// game's own thread, and in that the player and their character.
const KNOWN: [usize; 3] = [0x58, 0x670, 0x678];

/// The game's program, to find its functions in.
pub struct Code {
    pub base: usize,
    pub image: Vec<u8>,
    pub text: std::ops::Range<usize>,
    /// Start, end and unwinding data of each part of a function, in order.
    pub parts: Vec<[usize; 3]>,
}

impl Code {
    fn number(&self, at: usize) -> Option<usize> {
        Some(u32::from_le_bytes(self.image.get(at..at + 4)?.try_into().ok()?) as usize)
    }

    fn read(game: &Process, id: u32) -> Option<Self> {
        let (base, image) = game.image(id)?;
        Self::new(base, image)
    }

    fn new(base: usize, image: Vec<u8>) -> Option<Self> {
        let mut code = Self { base, image, text: 0..0, parts: Vec::new() };
        let header = code.number(60)?;
        let optional = code.number(header + 20)? & 0xffff;
        for section in 0..code.number(header + 4)? >> 16 {
            let at = header + 24 + optional + 40 * section;
            let (size, start) = (code.number(at + 8)?, code.number(at + 12)?);
            if code.image.get(at..at + 6)? == b".text\0" {
                code.text = start..(start + size).min(code.image.len());
            }
        }
        let (list, size) = (code.number(header + 24 + 112 + 24)?, code.number(header + 24 + 112 + 28)?);
        code.parts = (list..list + size)
            .step_by(12)
            .filter_map(|at| Some([code.number(at)?, code.number(at + 4)?, code.number(at + 8)?]))
            .filter(|p| p[0] != 0)
            .collect();
        (!code.text.is_empty()).then_some(code)
    }

    /// Where the function begins that `at` is in.
    pub fn function(&self, at: usize) -> Option<usize> {
        let i = self.parts.partition_point(|p| p[0] <= at).checked_sub(1)?;
        let mut part = *self.parts.get(i).filter(|p| at < p[1])?;
        // Parts moved away from the rest of their function lead back to it.
        for _ in 0..32 {
            let about = self.image.get(part[2]..part[2] + 4)?;
            if about[0] >> 3 & 4 == 0 {
                return Some(part[0]);
            }
            let next = part[2] + 4 + 2 * ((usize::from(about[2]) + 1) & !1);
            part = [self.number(next)?, self.number(next + 4)?, self.number(next + 8)?];
        }
        None
    }

    /// Where a four byte distance at `at` leads.
    fn target(&self, at: usize) -> Option<usize> {
        (at + 4).checked_add_signed(self.number(at)? as u32 as i32 as isize)
    }

    /// The functions with these names, if each is found just once.
    fn named(&self, names: &[String]) -> Vec<Option<usize>> {
        self.described(&names.iter().map(|name| regex::escape(name)).collect::<Vec<_>>())
    }

    /// The same for functions whose texts are like these patterns.
    fn described(&self, texts: &[String]) -> Vec<Option<usize>> {
        let mut places = HashMap::new();
        for (i, text) in texts.iter().enumerate() {
            let Ok(pattern) = Regex::new(&format!("(?-u)\\x00{text}\\x00")) else { continue };
            places.extend(pattern.find_iter(&self.image).map(|m| (m.start() + 1, i)));
        }
        let mut found = vec![Vec::new(); texts.len()];
        for at in self.text.start..self.text.end.saturating_sub(6) {
            if self.image[at] == 0x8d
                && self.image[at + 1] & 0xc7 == 5
                && let Some(&i) = self.target(at + 2).and_then(|t| places.get(&t))
                && let Some(function) = self.function(at)
                && !found[i].contains(&function)
            {
                found[i].push(function);
            }
        }
        found.into_iter().map(|f| <[usize; 1]>::try_from(f).ok().map(|f| f[0])).collect()
    }

    /// The one function that calls another.
    fn caller(&self, function: usize) -> Option<usize> {
        let calls = (self.text.start..self.text.end.saturating_sub(5))
            .filter(|&at| self.image[at] == 0xe8 && self.target(at + 1) == Some(function));
        let mut callers: Vec<usize> = calls.filter_map(|at| self.function(at)).collect();
        callers.dedup();
        <[usize; 1]>::try_from(callers).ok().map(|c| c[0])
    }

    /// The one place in the program's tables that leads to a function.
    fn slot(&self, function: usize) -> Option<usize> {
        let wanted = (self.base + function) as u64;
        let tables = self.text.end.next_multiple_of(8)..self.image.len() - 8;
        let mut found = tables.step_by(8).filter(|&at| self.image[at..at + 8] == wanted.to_le_bytes());
        found.next().filter(|_| found.next().is_none())
    }

    /// Where the camera's eight settings begin in it: the function in its table
    /// that is given messages stores each of them, and they are side by side.
    fn camera_settings(&self, draws: usize) -> Option<usize> {
        // Eighth and sixteenth in the table.
        let at = self.slot(draws)?.checked_sub(0x50)?;
        let function = usize::try_from(u64::from_le_bytes(self.image.get(at..at + 8)?.try_into().ok()?)).ok()?.checked_sub(self.base)?;
        let part = self.parts.iter().find(|p| p[0] == function)?;
        let stores = Regex::new(r"(?s-u)\xf3\x0f\x11[\x80-\x83\x85-\x8b\x8d-\x93\x95-\x9b\x9d-\xa3\xa5-\xab\xad-\xb3\xb5-\xbb\xbd-\xbf](.{4})").ok()?;
        let read = |m: regex::bytes::Captures| u32::from_le_bytes(m[1].try_into().expect("it is four long")) as usize;
        let mut all: Vec<usize> = stores.captures_iter(self.image.get(part[0]..part[1])?).map(read).collect();
        all.sort_unstable();
        all.dedup();
        let first = *all.first()?;
        (first < 0x1000 && all.iter().copied().eq((first..).step_by(4).take(8))).then_some(first)
    }

    /// The numbers of a form in a function, in order.
    fn numbers(&self, function: usize, form: Form) -> Vec<usize> {
        let part = self.parts.iter().find(|p| p[0] == function);
        let bytes = part.and_then(|p| self.image.get(p[0]..p[1])).unwrap_or_default();
        let Ok(pattern) = Regex::new(&form.pattern()) else { return Vec::new() };
        let read = |m: regex::bytes::Captures| m[1].iter().rev().fold(0, |n, &b| n << 8 | usize::from(b));
        // Whatever isn't within reason was not one: things other than flags are
        // at whole steps.
        let step = if form == Form::Const { 8 } else { 4 };
        let likely = |n: &usize| (8..0x4000).contains(n) && n % step == 0;
        pattern.captures_iter(bytes).map(read).filter(likely).collect()
    }

    /// When the program was made, which tells its versions apart.
    pub fn version(&self) -> u32 {
        self.number(60).and_then(|header| self.number(header + 8)).unwrap_or_default() as u32
    }
}

/// Where the camera is.
#[derive(Debug)]
pub struct Camera {
    /// Where the player is found, as in `KNOWN`.
    pub world: usize,
    pub player: usize,
    pub entity: usize,
    /// A character's parts, one of which is the camera: how many, and 8 bytes on
    /// where they are.
    pub parts: usize,
    /// The first of its settings.
    pub settings: usize,
    /// Functions of its own, by which it is known.
    pub functions: Vec<usize>,
}

/// What was found in one version of the game.
#[derive(Debug, Default)]
pub struct Scan {
    /// Nothing, unless all of it was found.
    pub camera: Option<Camera>,
}

impl Scan {
    /// `base` is where the program is when it runs.
    fn new(code: &Code, base: usize) -> Self {
        let named = code.named(&NAMES.map(str::to_owned));
        let mut functions: HashMap<&str, usize> = NAMES.into_iter().zip(&named).filter_map(|(n, &f)| Some((n, f?))).collect();
        // An update may give a function one more thing to take, which changes its
        // text, but not what it is called.
        let changed: Vec<(&str, String)> = NAMES
            .into_iter()
            .filter(|n| !functions.contains_key(n))
            .filter_map(|n| Some((n, format!(r"[^\x00]{{0,200}}__cdecl {}\([^\x00]{{0,600}}", regex::escape(n.split_once("__cdecl ")?.1.split_once('(')?.0)))))
            .collect();
        let patterns: Vec<String> = changed.iter().map(|c| c.1.clone()).collect();
        let again = if patterns.is_empty() { Vec::new() } else { code.described(&patterns) };
        let changed: HashMap<&str, usize> = changed.iter().zip(again).filter_map(|(c, f)| Some((c.0, f?))).collect();
        functions.extend(&changed);

        // Were the function changed, another number may be in that place now.
        let read = |name: &str, form, nth: usize, known: usize| {
            let now = *code.numbers(*functions.get(name)?, form).get(nth)?;
            (now == known || !changed.contains_key(name)).then_some(now)
        };
        let camera = || {
            let draws = *functions.get(CAMERA_DRAWS)?;
            Some(Camera {
                world: read(IN_RANGE, Form::Const, 0, KNOWN[0])?,
                player: read(NEAR, Form::Lea, 0, KNOWN[1])?,
                entity: read(NEAR, Form::Lea, 1, KNOWN[2])?,
                // Lists have their length 8 bytes on.
                parts: code.numbers(*functions.get(ATTACH)?, Form::LeaShort).first()? + 8,
                settings: code.camera_settings(draws)?,
                // The player's own kind of camera uses the general one's.
                functions: std::iter::once(draws).chain(code.caller(draws)).map(|f| base + f).collect(),
            })
        };
        Self { camera: camera() }
    }
}

/// The last scan of a running game: its number, when, and what was found once
/// that is known.
static LAST: Mutex<Option<(u32, Instant, Option<Arc<Scan>>)>> = Mutex::new(None);

/// What was found in the running game, or nothing while it is being looked
/// through, which is done on the side.
pub fn of_game(id: u32) -> Option<Arc<Scan>> {
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((game, when, scan)) = last.as_ref()
        && *game == id
    {
        // The game may not have been there completely.
        let again = scan.as_ref().is_some_and(|s| s.camera.is_none()) && when.elapsed() > Duration::from_secs(30);
        if !again {
            return scan.clone();
        }
    }
    *last = Some((id, Instant::now(), None));
    std::thread::spawn(move || {
        let read = || {
            let game = Process::open(id, false).ok()?;
            let base = memory::base(id)?;
            // Its file is better than its memory, which may have been changed.
            // But it has to be the same version.
            let running = Code { base, image: game.bytes(base, 0x1000), text: 0..0, parts: Vec::new() }.version();
            let code = match installed().filter(|code| code.version() == running) {
                Some(code) => code,
                None => Code::read(&game, id)?,
            };
            Some(Scan::new(&code, base))
        };
        let scan = read();
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if last.as_ref().is_some_and(|l| l.0 == id) {
            *last = scan.map(|scan| (id, Instant::now(), Some(Arc::new(scan))));
        }
    });
    None
}

/// The program of the installed game.
fn installed() -> Option<Code> {
    laid_out(&std::fs::read(program()).ok()?)
}

fn program() -> PathBuf {
    std::env::temp_dir().join("DSOClient").join("dlcache").join("dro_client64.exe")
}

/// A program file as it is when it runs.
fn laid_out(file: &[u8]) -> Option<Code> {
    let get = |at: usize| Some(u32::from_le_bytes(file.get(at..at + 4)?.try_into().ok()?) as usize);
    let header = get(60)?;
    let base = get(header + 48)? | get(header + 52)? << 32;
    let mut image = vec![0; get(header + 80).filter(|&size| size < 1 << 30)?];
    image.get_mut(..4096)?.copy_from_slice(file.get(..4096)?);
    for section in 0..get(header + 4)? >> 16 {
        let at = header + 24 + (get(header + 20)? & 0xffff) + 40 * section;
        let (to, size, from) = (get(at + 12)?, get(at + 16)?, get(at + 20)?);
        let size = size.min(image.len().checked_sub(to)?);
        image[to..to + size].copy_from_slice(file.get(from..from + size)?);
    }
    Code::new(base, image)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_read_from_instructions() {
        let image = [
            0x90, 0x48, 0x8d, 0x8e, 0x78, 0x06, 0, 0, // lea rcx, [rsi + 0x678]
            0x48, 0x8d, 0x4b, 0x70, // lea rcx, [rbx + 0x70]
            0x48, 0x8d, 0x4c, 0x24, 0x20, // lea rcx, [rsp + 0x20], on the stack
            0xb9, 0x58, 0, 0, 0, // mov ecx, 0x58
        ];
        let code = Code { base: 0, image: image.to_vec(), text: 0..image.len(), parts: vec![[0, image.len(), 0]] };
        assert_eq!(code.numbers(0, Form::Lea), [0x678]);
        assert_eq!(code.numbers(0, Form::LeaShort), [0x70]);
        assert_eq!(code.numbers(0, Form::Const), [0x58]);
    }

    /// Only reads the file of the game installed on this PC.
    #[test]
    #[ignore]
    fn everything_is_found_in_the_installed_game() {
        let code = installed().expect("the game is installed");
        let found = Scan::new(&code, code.base);
        println!("{found:x?}");
        let camera = found.camera.expect("the camera");
        assert_eq!([camera.world, camera.player, camera.entity], KNOWN);
        assert_eq!((camera.parts, camera.settings), (0x70, 0x80));
    }
}
