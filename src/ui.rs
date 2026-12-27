//! The window.

use crate::art;
use crate::engine::Shared;
use crate::page;
use crate::settings::State;
use crate::theme::{self, Art};
use eframe::egui::{self, Color32, Ui, ViewportCommand, vec2};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// The window's size at first, in which all of the page fits, also on a small
/// screen, and what the title takes of it.
pub const SIZE: [f32; 2] = [1260.0, 680.0];
#[cfg(test)]
pub const ROOM: f32 = 48.0;

/// Changes are saved this often, besides at the end.
const SAVE_EACH: Duration = Duration::from_secs(5);

pub struct App {
    shared: Arc<Shared>,
    art: Option<Arc<Art>>,
    saved: Instant,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, shared: Arc<Shared>, art_dir: PathBuf) -> Self {
        if let Ok(RawWindowHandle::Win32(handle)) = cc.window_handle().map(|h| h.as_raw()) {
            let window = handle.hwnd.get();
            shared.main_window.store(window, Ordering::Release);
            for size in [ICON_SMALL, ICON_BIG] {
                let icon = crate::win::app_icon() as isize;
                unsafe { SendMessageW(window as HWND, WM_SETICON, size as usize, icon) };
            }
        }
        let _ = shared.ui.set(cc.egui_ctx.clone());
        theme::apply(&cc.egui_ctx);
        // Read on the side, so the window never waits for it.
        let for_thread = shared.clone();
        std::thread::spawn(move || {
            let _ = for_thread.art.set(art::load(&art_dir));
            for_thread.repaint_ui();
        });
        Self { shared, art: None, saved: Instant::now() }
    }

    fn title_bar(&self, ui: &mut Ui) {
        let art = self.art.as_deref();
        ui.horizontal(|ui| {
            let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            let width = ui.available_width() - 3.0 * (34.0 + ui.spacing().item_spacing.x);
            let plate = theme::title_plate(ui, art, "Music Camera  -  DSO", width);
            let send = |command| ui.ctx().send_viewport_cmd(command);
            if plate.drag_started() {
                send(ViewportCommand::StartDrag);
            }
            if theme::small_button(ui, art, "–").on_hover_text("Hide to tray").clicked() {
                ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
            }
            let hint = if maximized { "Restore" } else { "Maximize" };
            if theme::maximize_button(ui, art, maximized).on_hover_text(hint).clicked() || plate.double_clicked() {
                ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!maximized));
            }
            if theme::close_button(ui, art).on_hover_text("Exit").clicked() {
                ui.ctx().send_viewport_cmd(ViewportCommand::Close);
            }
        });
    }

    fn page(&self, ui: &mut Ui, state: &mut State) {
        for told in [&state.message, &state.notice].into_iter().filter(|t| !t.is_empty()) {
            ui.colored_label(Color32::LIGHT_RED, told);
        }
        page::show(ui, self.art.as_deref(), state);
    }
}

impl eframe::App for App {
    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Minimising hides to the tray.
        let window = self.shared.main_window.load(Ordering::Acquire) as HWND;
        unsafe {
            if !window.is_null() && IsIconic(window) != 0 && IsWindowVisible(window) != 0 {
                ShowWindow(window, SW_HIDE);
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        if self.art.is_none()
            && let Some(Some(images)) = self.shared.art.get()
        {
            self.art = Some(Arc::new(Art::upload(ui.ctx(), images)));
        }
        let shared = self.shared.clone();
        let mut state = shared.state();
        let state = &mut *state;

        let art = self.art.clone();
        let whole = ui.max_rect();
        theme::background(ui.painter(), art.as_deref(), whole);
        let inset = egui::Frame::new().inner_margin(18);
        egui::CentralPanel::default().frame(inset).show(ui, |ui| {
            self.title_bar(ui);
            ui.add_space(8.0);
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.page(ui, state));
        });
        theme::frame(ui.painter(), art.as_deref(), whole);

        // Without a system title bar, the bottom-right stud resizes the window.
        let grip = egui::Rect::from_min_max(whole.max - vec2(24.0, 24.0), whole.max);
        let grip = ui.interact(grip, ui.scope_id().with("resize"), egui::Sense::drag());
        if grip.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
        }
        if grip.drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::BeginResize(egui::ResizeDirection::SouthEast));
        }
        if self.saved.elapsed() > SAVE_EACH {
            self.saved = Instant::now();
            state.save();
        }
        // The engine only acts if something actually differs.
        shared.refresh();
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.shared.state().save();
    }
}
