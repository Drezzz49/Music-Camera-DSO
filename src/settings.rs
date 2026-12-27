//! What the user chose, and the file it is kept in.

use crate::layout::{Align, Layout, Mark, Pos};
use crate::music::Music;
use serde_json::{Map, Value, json};
use std::fs;
use std::path::{Path, PathBuf};

/// The range of the size of what is on top of the game, in percent.
pub const SCALE_MIN: i32 = 50;
pub const SCALE_MAX: i32 = 200;
/// The range of the graph's width, in pixels at 100 %. 0 is the usual one.
pub const WIDTH_MIN: i32 = 160;
pub const WIDTH_MAX: i32 = 800;

/// Something of the music on top of the game.
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    pub on: bool,
    /// In percent of the usual size.
    pub scale: i32,
    /// Of the graph, set by pulling a side; 0 for the usual one.
    pub width: i32,
    /// What stays in place when its text gets longer.
    pub align: Align,
    /// How thick the dark edge is, in pixels at the usual size.
    pub outline: i32,
    /// Of the graph the waves, the beats and the line for now. A text only has
    /// the first.
    pub colours: [[u8; 3]; 3],
}

impl Element {
    pub const GRAPH: usize = 0;
    pub const TEMPO: usize = 1;
    /// What each is called in the file, in the order of `Mark::ALL`.
    pub const MUSIC: [&str; 3] = ["MusicGraph", "MusicTempo", "MusicSong"];
    pub const THICKEST: i32 = 8;

    /// How one is until it is changed.
    pub fn usual(index: usize) -> Self {
        let graph = index == Self::GRAPH;
        let gold = [255, 216, 92];
        let colours = if graph { [[70, 130, 190], gold, [255, 50, 40]] } else { [gold; 3] };
        Self { on: false, scale: 100, width: 0, align: Align::Left, outline: if graph { 0 } else { 2 }, colours }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub music: Music,
    pub elements: [Element; Element::MUSIC.len()],
    pub layout: Layout,
    /// Whether the elements are hidden while another window is in front.
    pub only_in_game: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            music: Music::OFF,
            elements: std::array::from_fn(Element::usual),
            layout: Layout::default(),
            only_in_game: false,
        }
    }
}

/// Moves one value to or from the file, so each name is listed only once.
trait Visitor {
    fn text(&mut self, key: &str, value: &mut String);
    fn flag(&mut self, key: &str, value: &mut bool);
    fn int(&mut self, key: &str, value: &mut i32);
}

struct Reader<'a>(&'a Value);

impl Visitor for Reader<'_> {
    fn text(&mut self, key: &str, value: &mut String) {
        if let Some(v) = self.0[key].as_str() {
            v.clone_into(value);
        }
    }

    fn flag(&mut self, key: &str, value: &mut bool) {
        *value = self.0[key].as_bool().unwrap_or(*value);
    }

    fn int(&mut self, key: &str, value: &mut i32) {
        if let Some(v) = self.0[key].as_i64() {
            *value = v.clamp(i32::MIN.into(), i32::MAX.into()) as i32;
        }
    }
}

struct Writer(Map<String, Value>);

impl Visitor for Writer {
    fn text(&mut self, key: &str, value: &mut String) {
        self.0.insert(key.to_owned(), value.as_str().into());
    }

    fn flag(&mut self, key: &str, value: &mut bool) {
        self.0.insert(key.to_owned(), (*value).into());
    }

    fn int(&mut self, key: &str, value: &mut i32) {
        self.0.insert(key.to_owned(), (*value).into());
    }
}

impl Settings {
    fn visit(&mut self, v: &mut dyn Visitor) {
        let music = &mut self.music;
        v.flag("CameraMusic", &mut music.on);
        v.flag("CameraMusicView", &mut music.view);
        v.flag("CameraMusicBreathe", &mut music.breathe);
        v.flag("CameraMusicSway", &mut music.sway);
        v.int("CameraMusicStrength", &mut music.strength);
        v.int("CameraMusicSensitivity", &mut music.sensitivity);
        v.int("CameraMusicTiming", &mut music.timing);
        for (element, key) in self.elements.iter_mut().zip(Element::MUSIC) {
            v.flag(key, &mut element.on);
            v.int(&format!("{key}Scale"), &mut element.scale);
            v.int(&format!("{key}Width"), &mut element.width);
            v.int(&format!("{key}Outline"), &mut element.outline);
            let mut align = element.align.name().to_owned();
            v.text(&format!("{key}Align"), &mut align);
            element.align = Align::ALL.into_iter().find(|a| a.name() == align).unwrap_or(element.align);
            for (i, colour) in element.colours.iter_mut().enumerate() {
                for (channel, value) in ["R", "G", "B"].iter().zip(colour) {
                    let mut wide = i32::from(*value);
                    v.int(&format!("{key}Color{}{channel}", i + 1), &mut wide);
                    *value = wide.clamp(0, 255) as u8;
                }
            }
        }
        v.flag("MusicOnlyInGame", &mut self.only_in_game);
    }

    /// What isn't in the file, or makes no sense, is as usual.
    fn from_value(all: &Value) -> Self {
        let mut s = Self::default();
        s.visit(&mut Reader(all));
        for mark in Mark::ALL {
            let at = &all["Layout"][mark.key()];
            s.layout.set(mark, at[0].as_f64().zip(at[1].as_f64()).map(|(x, y)| Pos { x, y }));
            // Without a side, as in older files, it hangs from the side of the
            // screen it is on.
            let i = mark as usize;
            if all[format!("{}Align", Element::MUSIC[i])].is_null() && s.layout.moved(mark).is_some_and(|at| at.x > 0.5) {
                s.elements[i].align = Align::Right;
            }
        }
        for element in &mut s.elements {
            element.scale = element.scale.clamp(SCALE_MIN, SCALE_MAX);
            element.width = if element.width <= 0 { 0 } else { element.width.clamp(WIDTH_MIN, WIDTH_MAX) };
            element.outline = element.outline.clamp(0, Element::THICKEST);
        }
        let music = &mut s.music;
        music.strength = music.strength.clamp(0, 100);
        music.sensitivity = music.sensitivity.clamp(0, 100);
        music.timing = music.timing.clamp(-crate::music::MOST_TIMING, crate::music::MOST_TIMING);
        s
    }

    fn to_value(&self) -> Value {
        let mut writer = Writer(Map::new());
        self.clone().visit(&mut writer);
        let mut map = writer.0;
        let moved = Mark::ALL.into_iter().filter_map(|m| self.layout.moved(m).map(|at| (m.key().to_owned(), json!([at.x, at.y]))));
        map.insert("Layout".into(), Value::Object(moved.collect()));
        Value::Object(map)
    }

    /// The settings in a file, or the usual ones if there is none yet, and what
    /// to tell the user. A damaged file is put aside rather than overwritten.
    pub fn load(file: &Path) -> Result<(Self, String), String> {
        let text = match fs::read(file) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Self::default(), String::new())),
            Err(e) => return Err(format!("Cannot read {}: {e}", file.display())),
        };
        if let Ok(all) = serde_json::from_slice::<Value>(&text) {
            return Ok((Self::from_value(&all), String::new()));
        }
        let aside = file.with_extension("damaged.json");
        fs::rename(file, &aside).map_err(|e| format!("{} is damaged and can't be moved away: {e}", file.display()))?;
        Ok((Self::default(), format!("The settings were damaged, so everything is as at first. The old file is now {}.", aside.display())))
    }
}

/// The settings with what the window and the engine tell each other.
pub struct State {
    pub settings: Settings,
    file: PathBuf,
    saved: Option<Settings>,
    /// What is being placed on the screen.
    pub aligning: Option<Mark>,
    /// Why they can't be saved, or empty.
    pub message: String,
    /// Something to tell from the start on, or empty.
    pub notice: String,
}

impl State {
    pub fn new(settings: Settings, file: PathBuf) -> Self {
        Self { settings, file, saved: None, aligning: None, message: String::new(), notice: String::new() }
    }

    /// Writes the file, if anything changed.
    pub fn save(&mut self) {
        if self.saved.as_ref() == Some(&self.settings) {
            return;
        }
        // Written beside it and renamed, so a crash can't leave half a file.
        let new = self.file.with_extension("tmp");
        let text = serde_json::to_string_pretty(&self.settings.to_value()).expect("a JSON map always serializes");
        self.message = match fs::write(&new, text).and_then(|()| fs::rename(&new, &self.file)) {
            Ok(()) => String::new(),
            Err(e) => format!("Cannot save the settings: {e}"),
        };
        self.saved = Some(self.settings.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_is_kept_and_nonsense_is_not() {
        let mut s = Settings { only_in_game: true, ..Settings::default() };
        (s.music.on, s.music.timing) = (true, -40);
        s.elements[2] = Element { on: true, scale: 83, width: 300, align: Align::Centre, outline: 5, colours: [[1, 2, 3], [4, 5, 6], [7, 8, 9]] };
        s.layout.set(Mark::Song, Some(Pos { x: 0.25, y: 0.5 }));
        let folder = std::env::temp_dir().join(format!("music-camera-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("settings.json");
        assert_eq!(Settings::load(&file), Ok((Settings::default(), String::new())));
        let mut state = State::new(s.clone(), file.clone());
        state.save();
        assert_eq!((state.message.as_str(), Settings::load(&file)), ("", Ok((s, String::new()))));
        fs::write(&file, "{ \"Cam").unwrap();
        let (s, told) = Settings::load(&file).unwrap();
        assert!(s == Settings::default() && !told.is_empty() && !file.exists());
        assert_eq!(fs::read(folder.join("settings.damaged.json")).unwrap(), b"{ \"Cam");
        fs::remove_dir_all(&folder).unwrap();

        let odd = json!({ "CameraMusicStrength": 9999, "CameraMusicTiming": "x", "MusicGraphScale": 1, "Layout": 3 });
        let s = Settings::from_value(&odd);
        assert_eq!((s.music.strength, s.music.timing), (100, 0));
        assert_eq!((s.elements[0].scale, s.layout), (SCALE_MIN, Layout::default()));
    }

    #[test]
    fn places_of_older_files_stay_where_they_are() {
        let old = json!({ "Layout": { "TempoCorner": [0.6, 0.8], "SongCorner": [0.4, 0.8] } });
        let s = Settings::from_value(&old);
        assert_eq!(s.elements.each_ref().map(|e| e.align), [Align::Left, Align::Right, Align::Left]);
        // One that was chosen is kept on either half.
        let new = json!({ "MusicTempoAlign": "Left", "Layout": { "TempoCorner": [0.6, 0.8] } });
        assert_eq!(Settings::from_value(&new).elements[Element::TEMPO].align, Align::Left);
    }
}
