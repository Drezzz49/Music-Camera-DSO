// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod align;
mod art;
mod camera;
mod engine;
mod gamefont;
mod graph;
mod layout;
mod memory;
mod music;
mod overlay;
mod page;
#[cfg(test)]
mod paint;
mod scan;
mod settings;
mod theme;
mod ui;
mod win;

use eframe::egui;
use settings::{Settings, State};
use std::path::PathBuf;

/// Opens the settings. `MUSIC_CAMERA_DATA` names another folder to use.
fn load_state() -> Result<(State, PathBuf), String> {
    let appdata = PathBuf::from(std::env::var_os("APPDATA").ok_or("APPDATA is not set.")?);
    let folder = std::env::var_os("MUSIC_CAMERA_DATA").map_or_else(|| appdata.join("MusicCameraDSO"), PathBuf::from);
    std::fs::create_dir_all(&folder).map_err(|e| format!("Cannot create {}: {e}", folder.display()))?;
    camera::set_file(folder.join("camera.json"));
    let file = folder.join("settings.json");
    let (settings, notice) = Settings::load(&file)?;
    let mut state = State::new(settings, file);
    state.notice = notice;
    tell_of_errors(folder.join("error.txt"));
    // Copies of the game's art go next to the settings.
    Ok((state, folder.join("art")))
}

/// Without a console an error would end the program without a word. It is written
/// to a file, and the first one is told.
fn tell_of_errors(file: PathBuf) {
    let told = std::sync::Once::new();
    std::panic::set_hook(Box::new(move |error| {
        let text = format!("Music Camera {}\n{error}\n", env!("CARGO_PKG_VERSION"));
        told.call_once(|| {
            let _ = std::fs::write(&file, &text);
            win::error_box(&format!("Something went wrong. Please start Music Camera again.\n\nWhat happened is in {}", file.display()));
        });
    }));
}

fn main() {
    win::keep_time();
    // Two would each take what the other does to the camera for the game's own.
    if engine::is_open() {
        return;
    }
    let (shared, art_dir) = match load_state() {
        Ok((state, art_dir)) => (engine::Shared::new(state), art_dir),
        Err(e) => return win::error_box(&e),
    };
    let options = eframe::NativeOptions {
        centered: true,
        viewport: egui::ViewportBuilder::default()
            .with_title("Music Camera - DSO")
            .with_inner_size(ui::SIZE)
            .with_min_inner_size([860.0, 600.0])
            // The window draws its own game-style frame and title.
            .with_decorations(false)
            // Otherwise eframe replaces the program's icon with its own logo.
            .with_icon(egui::IconData::default()),
        ..Default::default()
    };
    // The engine starts after the window library has made the process DPI aware,
    // so what is on top of the game is in real screen pixels.
    let mut engine = None;
    let result = eframe::run_native(
        "MusicCameraDSO",
        options,
        Box::new(|cc| {
            let app = ui::App::new(cc, shared.clone(), art_dir);
            engine = Some(engine::Engine::start(shared.clone()));
            Ok(Box::new(app))
        }),
    );
    // This also puts the game's camera back.
    drop(engine);
    if let Err(e) = result {
        win::error_box(&format!("Could not open the window: {e}"));
    }
}
