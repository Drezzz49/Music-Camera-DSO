//! What is in the window: the music, what of it is on top of the game, and
//! a guide.

use crate::camera;
use crate::engine;
use crate::graph;
use crate::layout::{Align, Mark};
use crate::music;
use crate::settings::{Element, SCALE_MAX, SCALE_MIN, State};
use crate::theme::{self, Art};
use eframe::egui::{self, Ui};

/// With less room than this there are two columns instead of three.
const WIDE: f32 = 1080.0;

pub fn show(ui: &mut Ui, art: Option<&Art>, state: &mut State) {
    let count = if ui.available_width() < WIDE { 2 } else { 3 };
    ui.columns(count, |columns| {
        let mut follows = state.settings.music.on;
        theme::module(&mut columns[0], art, "Move to the music", &mut follows, |ui| music(ui, art, state));
        state.settings.music.on = follows;
        theme::section(&mut columns[1], art, "On top of the game", |ui| elements(ui, art, state));
        theme::section(&mut columns[count - 1], art, "Guide", guide);
    });
}

const GUIDE: [(&str, &str); 6] = [
    ("Enter the game", "Start Drakensang Online and go in with a character."),
    ("Play a song", "Use the Spotify app on this PC. A song in the browser or on your phone isn't heard."),
    ("Turn on Move to the music", "Its switch is at the top left. After a few seconds the beat is found, and the light blinks with it."),
    (
        "Get it in time",
        "If the camera moves too early or too late, click Set timing by tapping and press the space bar on every beat you hear. Wireless headphones often need this.",
    ),
    ("Make it yours", "Tick the moves you like. Strength is how far the camera moves, and Sensitivity how many of the hits it reacts to."),
    (
        "Put the music on the screen",
        "Tick what you want to see, then Move on screen to drag it into place. Align says which side of a text stays there when the next one is longer or shorter.",
    ),
];

fn guide(ui: &mut Ui) {
    for (i, (title, text)) in GUIDE.into_iter().enumerate() {
        ui.label(egui::RichText::new(format!("{}. {title}", i + 1)).color(theme::GOLD));
        ui.label(text);
        ui.add_space(5.0);
    }
    ui.label(egui::RichText::new("Good to know").color(theme::GOLD));
    ui.label(
        "Only you see the camera move. It is done by changing the running game's memory, which is most likely against its rules, \
         so use it at your own risk. Turn it off or close Music Camera, and the camera is the game's own again.",
    );
}

fn music(ui: &mut Ui, art: Option<&Art>, state: &mut State) {
    ui.label("The camera moves in time with the song playing in Spotify on this PC. You don't need to log in.");
    ui.add_space(4.0);
    if state.settings.music.on {
        let now = music::status();
        ui.horizontal(|ui| {
            // A light that shows each beat, also without the game.
            let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
            let dark = egui::Color32::from_gray(60);
            ui.painter().circle_filled(rect.center(), 7.0, dark.lerp_to_gamma(theme::GOLD, music::pulse(&state.settings.music)));
            match &now.song {
                Some(song) => ui.add(egui::Label::new(egui::RichText::new(song).color(theme::GOLD)).truncate()),
                None if now.message.is_empty() => ui.label("Looking for Spotify…"),
                None => ui.add(egui::Label::new(now.message.as_str()).wrap()),
            };
        });
        let trouble = camera::message();
        if !trouble.is_empty() {
            ui.colored_label(theme::GOLD, trouble);
        }
        if now.song.is_some() {
            ui.label(music::tempo().map_or("Finding the beat…".to_owned(), |t| format!("{t:.0} beats a minute")));
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
            line_up(ui, art, &mut state.settings.music);
        }
        ui.add_space(4.0);
    }
    let music = &mut state.settings.music;
    theme::checkbox(ui, art, &mut music.view, "Push in with each beat");
    theme::checkbox(ui, art, &mut music.sway, "Sway from side to side in time");
    theme::checkbox(ui, art, &mut music.breathe, "Come closer when the song gets louder");
    ui.add_space(4.0);
    egui::Grid::new("camera-music").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
        ui.label("Strength");
        ui.add(theme::Slider::new(&mut music.strength, 0..=100).suffix(" %"));
        ui.end_row();
        let about = "Higher reacts to more hits, lower only to the hardest ones.";
        ui.label("Sensitivity").on_hover_text(about);
        ui.add(theme::Slider::new(&mut music.sensitivity, 0..=100).suffix(" %")).on_hover_text(about);
        ui.end_row();
        let about = "If the camera moves before you hear the beat, as with many wireless headphones, move this up. \
                     If it moves after the beat, move it down.";
        ui.label("Timing").on_hover_text(about);
        ui.add(theme::Slider::new(&mut music.timing, -music::MOST_TIMING..=music::MOST_TIMING).suffix(" ms")).on_hover_text(about);
        ui.end_row();
    });
}

/// The parts of the music on top of the game, each with its own place, size,
/// colours and edge.
fn elements(ui: &mut Ui, art: Option<&Art>, state: &mut State) {
    const SHOWN: [(Mark, &str, &str, &[&str]); Element::MUSIC.len()] = [
        (Mark::Graph, "The graph", "The bass and the camera's beats.", &["Waves", "Beats", "Now"]),
        (Mark::Tempo, "The BPM", "The song's beats a minute.", &["Colour"]),
        (Mark::Song, "The song's name", "Who it is by and what it is called.", &["Colour"]),
    ];
    ui.label("Shown while a song plays and Move to the music is on.");
    ui.add_space(4.0);
    for (i, (mark, title, about, colours)) in SHOWN.into_iter().enumerate() {
        let about = format!("{about} Clicks go through it.");
        theme::checkbox(ui, art, &mut state.settings.elements[i].on, title).on_hover_text(about);
        if state.settings.elements[i].on {
            ui.push_id(title, |ui| element(ui, art, state, i, mark, colours));
        }
    }
    let about = "Hides them while another window is in front of the game or in use.";
    theme::checkbox(ui, art, &mut state.settings.only_in_game, "Only while the game is the active window").on_hover_text(about);
}

fn element(ui: &mut Ui, art: Option<&Art>, state: &mut State, i: usize, mark: Mark, colours: &[&str]) {
    let usual = Element { on: true, ..Element::usual(i) };
    let about = "How large it is. The mouse wheel also changes it while you move it.";
    ui.horizontal(|ui| {
        ui.label("Size").on_hover_text(about);
        let size = egui::DragValue::new(&mut state.settings.elements[i].scale).range(SCALE_MIN..=SCALE_MAX).suffix(" %");
        theme::number(ui, size).on_hover_text(about);
        let hint = if mark.keeps_shape() {
            "Drag it where you want it. Pull a side or corner to change its size."
        } else {
            "Drag it where you want it.\nPull a side to change its width, a corner to change its size."
        };
        if theme::button(ui, art, "Move on screen", 150.0).on_hover_text(hint).clicked() {
            state.aligning = Some(mark);
        }
        let s = &mut state.settings;
        if (s.layout.moved(mark).is_some() || s.elements[i] != usual)
            && theme::button(ui, art, "Reset", 74.0).on_hover_text("Its usual place, size, alignment, colours and outline.").clicked()
        {
            s.layout.set(mark, None);
            s.elements[i] = usual;
        }
    });
    if mark != Mark::Graph {
        align(ui, state, i, mark);
    }
    let element = &mut state.settings.elements[i];
    ui.horizontal(|ui| {
        for (label, colour) in colours.iter().zip(&mut element.colours) {
            ui.label(*label);
            theme::colour(ui, colour);
        }
        let about = "How thick the dark edge around it is. 0 is without.";
        ui.label("Outline").on_hover_text(about);
        let thick = egui::DragValue::new(&mut element.outline).range(0..=Element::THICKEST).speed(0.1).suffix(" px");
        theme::number(ui, thick).on_hover_text(about);
    });
    ui.add_space(6.0);
}

/// Which side of a text stays in place. What is shown now stays where it is.
fn align(ui: &mut Ui, state: &mut State, i: usize, mark: Mark) {
    let about = "What stays in place when the text gets longer or shorter.";
    let before = state.settings.elements[i].align;
    let mut now = before;
    ui.horizontal(|ui| {
        ui.label("Align").on_hover_text(about);
        for align in Align::ALL {
            ui.selectable_value(&mut now, align, align.name()).on_hover_text(about);
        }
    });
    if now == before {
        return;
    }
    let s = &mut state.settings;
    let screen = engine::game_screen();
    let scale = screen.height as f32 / 1080.0 * s.elements[i].scale as f32 / 100.0;
    if let Some(shown) = graph::sample(i, &s.elements[i], 0, scale) {
        let mut at = s.layout.point(mark, screen);
        at.x += now.before(shown.width as i32) - before.before(shown.width as i32);
        s.layout.set(mark, Some(screen.locate(at)));
    }
    s.elements[i].align = now;
}

/// Shows the sound with the camera's beats over it, and sets the timing from
/// taps on the beats that are heard.
fn line_up(ui: &mut Ui, art: Option<&Art>, music: &mut music::Music) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 60.0), egui::Sense::hover());
    let music::Picture { sound, expected, beats } = music::picture(music);
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 2.0, egui::Color32::from_black_alpha(120));
    let across = |ago: f32| rect.left() + music::across(ago) * rect.width();
    let (blue, faint) = (egui::Color32::from_rgb(70, 130, 190), egui::Color32::from_rgb(35, 62, 90));
    let sound = sound.into_iter().map(|s| (s, blue)).chain(expected.into_iter().map(|s| (s, faint)));
    for ((ago, loud), colour) in sound {
        let top = rect.bottom() - 2.0 - loud.clamp(0.0, 1.0) * (rect.height() - 6.0);
        painter.vline(across(ago), top..=rect.bottom() - 2.0, egui::Stroke::new(1.5, colour));
    }
    for ago in beats {
        painter.vline(across(ago), rect.y_range(), egui::Stroke::new(1.5, theme::GOLD));
    }
    painter.vline(across(0.0), rect.y_range(), egui::Stroke::new(2.5, egui::Color32::from_rgb(255, 50, 40)));
    ui.label("Blue is the bass, each gold line is a beat of the camera, and the red line is now. After it is what the bass will likely be.");
    let message = egui::Id::unique("music-taps");
    if let Some(taps) = music::taps() {
        // Taken away, as the space bar also presses whatever was clicked last.
        let mut hits = 0;
        ui.input_mut(|i| {
            i.events.retain(|e| match e {
                egui::Event::Key { key: egui::Key::Space, pressed, repeat, .. } => {
                    hits += usize::from(*pressed && !repeat);
                    false
                }
                egui::Event::Text(text) => text != " ",
                _ => true,
            });
        });
        ui.label(egui::RichText::new(format!("Press the space bar on every beat you hear: {taps} of {}", music::TAPS)).color(theme::GOLD));
        if theme::button(ui, art, "Cancel", 100.0).clicked() {
            music::tapping(false);
        }
        for _ in 0..hits {
            let text = match music::tap() {
                None => continue,
                Some(Ok(timing)) => {
                    music.timing = timing.clamp(-music::MOST_TIMING, music::MOST_TIMING);
                    format!("Timing is set to {} ms.", music.timing)
                }
                Some(Err(problem)) => problem,
            };
            ui.data_mut(|d| d.insert_temp(message, text));
        }
    } else {
        ui.add_enabled_ui(music::tempo().is_some(), |ui| {
            let about = "Tap along with what you hear, and the timing is set from that.";
            if theme::button(ui, art, "Set timing by tapping", 200.0).on_hover_text(about).clicked() {
                ui.data_mut(|d| d.remove::<String>(message));
                music::tapping(true);
            }
        });
        if let Some(text) = ui.data(|d| d.get_temp::<String>(message)) {
            ui.label(text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{ROOM, SIZE};
    use eframe::egui::{Rect, vec2};

    /// Draws the page with everything on it as in the window at first, and tells
    /// how high it is.
    fn draw(ctx: &egui::Context, art: Option<&Art>) -> (f32, egui::FullOutput) {
        music::pretend();
        let mut state = State::new(Default::default(), std::path::PathBuf::new());
        state.settings.music.on = true;
        state.settings.elements.iter_mut().for_each(|e| e.on = true);
        state.settings.elements[0].scale = 120;
        let mut height = 0.0;
        let mut output = egui::FullOutput::default();
        for _ in 0..4 {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(SIZE[0], SIZE[1]))), ..Default::default() };
            let before = output.textures_delta;
            output = ctx.run_ui(input, |ui| {
                let frame = egui::Frame::new().inner_margin(18);
                egui::CentralPanel::default().frame(frame).show(ui, |ui| {
                    ui.add_space(ROOM);
                    height = ui.scope(|ui| show(ui, art, &mut state)).response.rect.height();
                });
            });
            let after = std::mem::replace(&mut output.textures_delta, before);
            output.textures_delta.append(after);
        }
        (height, output)
    }

    /// Also when a few more lines are told, such as that the game isn't running.
    const SPARE: f32 = 50.0;

    #[test]
    fn it_fits_the_window_without_scrolling() {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let (height, mut output) = draw(&ctx, None);
        output.textures_delta.clear();
        let room = SIZE[1] - 2.0 * 18.0 - ROOM - SPARE;
        println!("{height} of {room}");
        assert!(height <= room, "{height} is more than {room}");
    }

    /// Draws the page to a `.png` in `MUSIC_CAMERA_PREVIEW`.
    #[test]
    #[ignore]
    fn draws_the_page() {
        let Some(folder) = std::env::var_os("MUSIC_CAMERA_PREVIEW").map(std::path::PathBuf::from) else { return };
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let art = crate::art::load(&folder.join("art")).map(|images| Art::upload(&ctx, &images));
        let (height, mut output) = draw(&ctx, art.as_ref());
        println!("{height}");
        assert!(height <= SIZE[1] - 2.0 * 18.0 - ROOM - SPARE);
        let mut painter = crate::paint::Painter::default();
        painter.textures(&mut output.textures_delta);
        let meshes = ctx.tessellate(output.shapes, output.pixels_per_point);
        painter.save(&meshes, SIZE.map(|s| s as usize), &folder.join("page.png"));
    }
}
