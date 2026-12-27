//! The look: colours, fonts and widgets drawn with the game's art. Everything
//! also draws (more plainly) when the art isn't available.

use crate::art::{self, Images};
use eframe::egui::{
    self, Align2, Color32, ColorImage, CornerRadius, FontData, FontFamily, FontId, Painter, Rect, Response, Sense,
    Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2,
};
use std::collections::HashMap;
use std::sync::Arc;

pub const BACKGROUND: Color32 = Color32::from_rgb(38, 32, 25);
pub const PANEL: Color32 = Color32::from_rgb(50, 42, 33);
pub const INSET: Color32 = Color32::from_rgb(27, 22, 18);
pub const BRONZE: Color32 = Color32::from_rgb(128, 94, 52);
pub const GOLD: Color32 = Color32::from_rgb(240, 208, 136);
pub const TEXT: Color32 = Color32::from_rgb(230, 221, 203);

/// A rectangle in an atlas, in pixels: left, top, right, bottom.
type Src = [f32; 4];

const PLATE_END: Src = [24.0, 39.0, 112.0, 109.0];
/// The quilted middle of the plate, repeated by mirroring.
const PLATE_MIDDLE: Src = [112.0, 39.0, 412.0, 109.0];
/// What is used of the textures for boxes (128x64).
const BOX: Src = [4.0, 5.0, 124.0, 59.0];
const CORNER: Src = [45.0, 130.0, 81.0, 166.0];
const EDGE_TOP: Src = [110.0, 137.0, 142.0, 145.0];
const EDGE_LEFT: Src = [51.0, 200.0, 59.0, 232.0];
const CLOSE: Src = [90.0, 181.0, 146.0, 237.0];
const BLUE: Src = [1.0, 2.0, 255.0, 89.0];
const BROWN: Src = [14.0, 307.0, 123.0, 352.0];
const CHECK: Src = [253.0, 3.0, 312.0, 60.0];
/// The bar of a slider.
const RAIL: Src = [0.0, 32.0, 512.0, 63.0];
const TOOLTIP_FRAME: Src = [0.0, 0.0, 246.0, 34.0];
/// The little green and grey gems.
const GEM_ON: Src = [371.0, 490.0, 391.0, 510.0];
const GEM_OFF: Src = [393.0, 490.0, 413.0, 510.0];

#[derive(Clone)]
pub struct Art(HashMap<&'static str, TextureHandle>);

impl Art {
    pub fn upload(ctx: &egui::Context, images: &Images) -> Self {
        let art = Self::textures(ctx, images);
        // For the controls below, which are used where it isn't at hand.
        ctx.data_mut(|d| d.insert_temp(egui::Id::NULL, Arc::new(art.clone())));
        art
    }

    /// What was uploaded for this window, if anything.
    fn of(ui: &Ui) -> Option<Arc<Self>> {
        ui.data(|d| d.get_temp(egui::Id::NULL))
    }

    /// A sprite as one shape, its corners keeping their size. `border` is how
    /// wide and high those are in source pixels, drawn `scale` times that size.
    fn sliced(&self, name: &str, src: Src, to: Rect, (border, scale): (Vec2, f32), tint: Color32) -> egui::Shape {
        let Some(texture) = self.0.get(name) else { return egui::Shape::Noop };
        let size = texture.resolution_vec2();
        let edge = (border * scale).min(to.size() / 2.0);
        let xs = [(to.left(), src[0]), (to.left() + edge.x, src[0] + border.x), (to.right() - edge.x, src[2] - border.x), (to.right(), src[2])];
        let ys = [(to.top(), src[1]), (to.top() + edge.y, src[1] + border.y), (to.bottom() - edge.y, src[3] - border.y), (to.bottom(), src[3])];
        let mut mesh = egui::Mesh::with_texture(texture.id());
        for (y, v) in ys {
            for (x, u) in xs {
                mesh.vertices.push(egui::epaint::Vertex { pos: pos2(x, y), uv: pos2(u / size.x, v / size.y), color: tint });
            }
        }
        for at in (0..3).flat_map(|row| (0..3).map(move |column| row * 4 + column)) {
            mesh.add_triangle(at, at + 1, at + 4);
            mesh.add_triangle(at + 1, at + 5, at + 4);
        }
        egui::Shape::mesh(mesh)
    }

    fn textures(ctx: &egui::Context, images: &Images) -> Self {
        Self(
            images
                .iter()
                .map(|(&name, image)| {
                    let pixels = ColorImage::from_rgba_unmultiplied([image.width, image.height], &image.rgba);
                    // The stone background is tiled.
                    let options = if name == art::STONE {
                        TextureOptions::LINEAR_REPEAT
                    } else {
                        TextureOptions::LINEAR
                    };
                    (name, ctx.load_texture(name, pixels, options))
                })
                .collect(),
        )
    }

    /// Draws part of a texture, stretched to `to`, optionally mirrored.
    fn draw(&self, painter: &Painter, name: &str, src: Src, to: Rect, tint: Color32, (flip_x, flip_y): (bool, bool)) {
        let Some(texture) = self.0.get(name) else { return };
        let size = texture.resolution_vec2();
        let (mut left, mut right) = (src[0] / size.x, src[2] / size.x);
        let (mut top, mut bottom) = (src[1] / size.y, src[3] / size.y);
        if flip_x {
            std::mem::swap(&mut left, &mut right);
        }
        if flip_y {
            std::mem::swap(&mut top, &mut bottom);
        }
        let uv = Rect::from_min_max(pos2(left, top), pos2(right, bottom));
        painter.image(texture.id(), to, uv, tint);
    }

    fn part(&self, painter: &Painter, name: &str, src: Src, to: Rect, tint: Color32) {
        self.draw(painter, name, src, to, tint, (false, false));
    }

    /// Stretches the middle of a sprite while its corners keep their shape.
    /// `border` is in source pixels and is drawn `scale` times that size.
    fn slice(&self, painter: &Painter, name: &str, src: Src, to: Rect, (border, scale): (f32, f32), tint: Color32) {
        let edge = (border * scale).min(to.width() / 2.0).min(to.height() / 2.0);
        let xs = [src[0], src[0] + border, src[2] - border, src[2]];
        let ys = [src[1], src[1] + border, src[3] - border, src[3]];
        let to_x = [to.left(), to.left() + edge, to.right() - edge, to.right()];
        let to_y = [to.top(), to.top() + edge, to.bottom() - edge, to.bottom()];
        for row in 0..3 {
            for column in 0..3 {
                self.part(
                    painter,
                    name,
                    [xs[column], ys[row], xs[column + 1], ys[row + 1]],
                    Rect::from_min_max(pos2(to_x[column], to_y[row]), pos2(to_x[column + 1], to_y[row + 1])),
                    tint,
                );
            }
        }
    }

}

/// Dims or brightens a sprite according to what the mouse is doing.
fn feedback(response: &Response) -> Color32 {
    if response.is_pointer_button_down_on() {
        Color32::from_gray(170)
    } else if response.hovered() {
        Color32::WHITE
    } else {
        Color32::from_gray(215)
    }
}

/// Text with a dark outline, as the game draws its labels.
pub fn text(painter: &Painter, at: egui::Pos2, align: Align2, label: &str, font: FontId, colour: Color32) {
    let galley = painter.layout_no_wrap(label.to_owned(), font, colour);
    let min = align.anchor_size(at, galley.size()).min.round();
    let dark = Color32::from_black_alpha(190);
    for offset in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (1.0, 1.5)] {
        painter.galley_with_override_text_color(min + offset.into(), galley.clone(), dark);
    }
    painter.galley(min, galley, colour);
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

fn plain(painter: &Painter, rect: Rect, fill: Color32, response: &Response) {
    let edge = if response.hovered() { GOLD } else { BRONZE };
    painter.rect(rect, 4, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
}

/// The stone surface behind everything.
pub fn background(painter: &Painter, art: Option<&Art>, rect: Rect) {
    painter.rect_filled(rect, 0, BACKGROUND);
    if let Some(texture) = art.and_then(|a| a.0.get(art::STONE)) {
        let tiles = rect.size() / texture.resolution_vec2();
        let uv = Rect::from_min_size(pos2(0.0, 0.0), tiles);
        painter.image(
            texture.id(),
            rect,
            uv,
            Color32::from_rgba_unmultiplied(166, 150, 119, 200),
        );
    }
}

/// The bronze window border with its corner studs.
pub fn frame(painter: &Painter, art: Option<&Art>, rect: Rect) {
    let Some(art) = art else {
        painter.rect_stroke(rect.shrink(4.0), 2, Stroke::new(2.0, BRONZE), StrokeKind::Inside);
        return;
    };
    const SCALE: f32 = 0.8;
    let corner = Vec2::splat(36.0 * SCALE);
    // How far inside the outer edge the two kinds of line run.
    let (top, left, thick) = (7.0 * SCALE, 6.0 * SCALE, 8.0 * SCALE);
    let inner = rect.shrink2(corner - vec2(4.0, 4.0));
    for (y, flip) in [(rect.top() + top, false), (rect.bottom() - top - thick, true)] {
        let line = Rect::from_min_max(pos2(inner.left(), y), pos2(inner.right(), y + thick));
        art.draw(painter, art::DECO, EDGE_TOP, line, Color32::WHITE, (false, flip));
    }
    for (x, flip) in [(rect.left() + left, false), (rect.right() - left - thick, true)] {
        let line = Rect::from_min_max(pos2(x, inner.top()), pos2(x + thick, inner.bottom()));
        art.draw(painter, art::DECO, EDGE_LEFT, line, Color32::WHITE, (flip, false));
    }
    for (flip_x, flip_y) in [(false, false), (true, false), (false, true), (true, true)] {
        let x = if flip_x { rect.right() - corner.x } else { rect.left() };
        let y = if flip_y { rect.bottom() - corner.y } else { rect.top() };
        let to = Rect::from_min_size(pos2(x, y), corner);
        art.draw(painter, art::DECO, CORNER, to, Color32::WHITE, (flip_x, flip_y));
    }
}

/// The game's title plate: pointed ends around a quilted middle.
fn plate(painter: &Painter, art: Option<&Art>, rect: Rect) {
    let Some(art) = art else {
        painter.rect(rect, 4, INSET, Stroke::new(1.5, BRONZE), StrokeKind::Inside);
        return;
    };
    let scale = rect.height() / (PLATE_END[3] - PLATE_END[1]);
    let end = ((PLATE_END[2] - PLATE_END[0]) * scale).min(rect.width() / 2.0);
    // Both halves grow from their end towards the centre, flipping every other
    // piece, so no join shows anywhere.
    let half = rect.width() / 2.0 - end;
    let tile = (PLATE_MIDDLE[2] - PLATE_MIDDLE[0]) * scale;
    for right in [false, true] {
        let mut done = 0.0;
        let mut piece = 0;
        while done < half {
            let width = tile.min(half - done);
            let from = if right {
                rect.right() - end - done - width
            } else {
                rect.left() + end + done
            };
            let to = Rect::from_min_size(pos2(from, rect.top()), vec2(width, rect.height()));
            let flipped = piece % 2 == 1;
            let used = width / scale;
            let mut src = PLATE_MIDDLE;
            if flipped {
                src[0] = src[2] - used;
            } else {
                src[2] = src[0] + used;
            }
            art.draw(painter, art::DECO, src, to, Color32::WHITE, (flipped != right, false));
            done += width;
            piece += 1;
        }
    }
    let left = rect.with_max_x(rect.left() + end);
    art.part(painter, art::DECO, PLATE_END, left, Color32::WHITE);
    let right = rect.with_min_x(rect.right() - end);
    art.draw(painter, art::DECO, PLATE_END, right, Color32::WHITE, (true, false));
}

/// The window's title plate. Returns its response so it can drag the window.
pub fn title_plate(ui: &mut Ui, art: Option<&Art>, title: &str, width: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 48.0), Sense::click_and_drag());
    let painter = ui.painter();
    plate(painter, art, rect);
    text(painter, rect.center(), Align2::CENTER_CENTER, title, bold(20.0), GOLD);
    response
}

/// The red close button.
pub fn close_button(ui: &mut Ui, art: Option<&Art>) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
    let painter = ui.painter();
    if let Some(art) = art {
        art.part(painter, art::DECO, CLOSE, rect, feedback(&response));
    } else {
        plain(painter, rect, Color32::from_rgb(150, 30, 25), &response);
        text(
            painter,
            rect.center(),
            Align2::CENTER_CENTER,
            "X",
            FontId::proportional(16.0),
            Color32::WHITE,
        );
    }
    response
}

/// A small brown square button with a symbol.
pub fn small_button(ui: &mut Ui, art: Option<&Art>, symbol: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
    let painter = ui.painter();
    if let Some(art) = art {
        art.slice(painter, art::ICONS, BROWN, rect, (12.0, 0.7), feedback(&response));
    } else {
        plain(painter, rect, BRONZE, &response);
    }
    text(
        painter,
        rect.center(),
        Align2::CENTER_CENTER,
        symbol,
        FontId::proportional(18.0),
        GOLD,
    );
    response
}

/// The brown button with a window on it, or two once maximized.
pub fn maximize_button(ui: &mut Ui, art: Option<&Art>, maximized: bool) -> Response {
    let response = small_button(ui, art, "");
    let painter = ui.painter();
    let edge = Stroke::new(1.8, GOLD);
    let square = |centre, side| {
        let window = Rect::from_center_size(centre, Vec2::splat(side));
        painter.rect_stroke(window, 1, edge, StrokeKind::Middle);
        painter.hline(window.x_range(), window.top() + 2.0, edge);
    };
    let centre = response.rect.center();
    if maximized {
        square(centre + vec2(2.0, -2.0), 10.0);
        square(centre + vec2(-2.0, 2.0), 10.0);
    } else {
        square(centre, 13.0);
    }
    response
}

/// The glossy blue push button.
pub fn button(ui: &mut Ui, art: Option<&Art>, label: &str, width: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click());
    let painter = ui.painter();
    if let Some(art) = art {
        let scale = rect.height() / (BLUE[3] - BLUE[1]);
        art.slice(painter, art::BUTTON, BLUE, rect, (26.0, scale), feedback(&response));
    } else {
        plain(painter, rect, Color32::from_rgb(18, 62, 115), &response);
    }
    let font = bold(13.0);
    text(
        painter,
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        font,
        Color32::WHITE,
    );
    response
}

/// A checkbox with the game's green tick.
pub fn checkbox(ui: &mut Ui, art: Option<&Art>, value: &mut bool, label: &str) -> Response {
    let Some(art) = art else {
        return ui.checkbox(value, label);
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), FontId::proportional(13.0), TEXT);
    let size = vec2(24.0 + galley.size().x, galley.size().y.max(19.0));
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    let painter = ui.painter();
    let tick = Rect::from_min_size(pos2(rect.left(), rect.center().y - 8.5), Vec2::splat(17.0));
    let edge = if response.hovered() { GOLD } else { BRONZE };
    painter.rect(tick, 3, INSET, Stroke::new(1.0, edge), StrokeKind::Inside);
    if *value {
        let to = tick.translate(vec2(1.5, -1.5)).expand(1.0);
        art.part(painter, art::ICONS, CHECK, to, Color32::WHITE);
    }
    let at = pos2(rect.left() + 24.0, rect.center().y - galley.size().y / 2.0);
    painter.galley(at, galley, TEXT);
    response
}

/// Runs a control of egui's without its own box, and puts one of the game's
/// behind it.
fn boxed(ui: &mut Ui, texture: &str, add: impl FnOnce(&mut Ui) -> Response) -> Response {
    let Some(art) = Art::of(ui) else { return add(ui) };
    let behind = ui.painter().add(egui::Shape::Noop);
    let response = ui
        .scope(|ui| {
            let v = ui.visuals_mut();
            v.extreme_bg_color = Color32::TRANSPARENT;
            v.text_edit_bg_color = Some(Color32::TRANSPARENT);
            let w = &mut v.widgets;
            for widget in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
                widget.bg_fill = Color32::TRANSPARENT;
                widget.weak_bg_fill = Color32::TRANSPARENT;
                widget.bg_stroke = Stroke::NONE;
                widget.expansion = 0.0;
            }
            add(ui)
        })
        .inner;
    let (tint, edge) = if response.hovered() || response.has_focus() {
        (Color32::WHITE, GOLD)
    } else {
        (Color32::from_gray(225), BRONZE.gamma_multiply(0.7))
    };
    let back = art.sliced(texture, BOX, response.rect, (Vec2::splat(10.0), 0.45), tint);
    let edge = egui::Shape::rect_stroke(response.rect, 3, Stroke::new(1.0, edge), StrokeKind::Outside);
    ui.painter().set(behind, vec![back, edge]);
    response
}

/// A number to drag or type.
pub fn number(ui: &mut Ui, value: egui::DragValue<'_>) -> Response {
    boxed(ui, art::BOX_INSET, |ui| ui.add(value))
}

/// A colour to click and change.
pub fn colour(ui: &mut Ui, colour: &mut [u8; 3]) -> Response {
    boxed(ui, art::BOX, |ui| {
        ui.spacing_mut().interact_size = vec2(46.0, 22.0);
        ui.color_edit_button_srgb(colour)
    })
}

/// A slider: a bar of the game's with a round knob, and the number beside it.
pub struct Slider<'a, N> {
    value: &'a mut N,
    range: std::ops::RangeInclusive<N>,
    suffix: &'a str,
    step: f64,
    decimals: usize,
}

impl<'a, N: egui::emath::Numeric> Slider<'a, N> {
    pub fn new(value: &'a mut N, range: std::ops::RangeInclusive<N>) -> Self {
        let (step, decimals) = if N::INTEGRAL { (1.0, 0) } else { (0.0, 2) };
        Self { value, range, suffix: "", step, decimals }
    }

    pub fn suffix(self, suffix: &'a str) -> Self {
        Self { suffix, ..self }
    }
}

impl<N: egui::emath::Numeric> egui::Widget for Slider<'_, N> {
    fn ui(self, ui: &mut Ui) -> Response {
        let Self { value, range, suffix, step, decimals } = self;
        let Some(art) = Art::of(ui) else {
            return ui.add(egui::Slider::new(value, range).suffix(suffix).step_by(step).fixed_decimals(decimals));
        };
        let (least, most) = (range.start().to_f64(), range.end().to_f64());
        ui.horizontal(|ui| {
            let size = vec2(ui.spacing().slider_width, 22.0);
            let (rect, mut response) = ui.allocate_exact_size(size, Sense::click_and_drag());
            const KNOB: f32 = 19.0;
            let way = rect.shrink2(vec2(KNOB / 2.0, 0.0)).x_range();
            if let Some(at) = response.interact_pointer_pos() {
                let along = f64::from(egui::remap_clamp(at.x, way, 0.0..=1.0));
                let mut to = least + along * (most - least);
                if step > 0.0 {
                    to = (to / step).round() * step;
                }
                let to = N::from_f64(to.clamp(least, most));
                if to != *value {
                    *value = to;
                    response.mark_changed();
                }
            }
            response.widget_info(|| egui::WidgetInfo::slider(true, value.to_f64(), ""));
            let bar = Rect::from_center_size(rect.center(), vec2(rect.width(), 13.0));
            let painter = ui.painter();
            painter.add(art.sliced(art::BARS, RAIL, bar, (vec2(44.0, 8.0), 13.0 / 31.0), Color32::WHITE));
            let along = if most > least { ((value.to_f64() - least) / (most - least)).clamp(0.0, 1.0) } else { 0.0 };
            let knob = Rect::from_center_size(pos2(egui::lerp(way, along as f32), rect.center().y), Vec2::splat(KNOB));
            art.part(painter, art::RADIO_ON, [2.0, 2.0, 63.0, 63.0], knob, feedback(&response));
            let speed = if step > 0.0 { step } else { (most - least) / 300.0 };
            let typed = egui::DragValue::new(value).range(range).suffix(suffix).speed(speed).fixed_decimals(decimals);
            response | number(ui, typed)
        })
        .inner
    }
}

/// The box around a section, with the ornaments of the game's tooltips.
fn group(ui: &mut Ui, on: bool, contents: impl FnOnce(&mut Ui)) {
    let art = Art::of(ui);
    let edge = if on { BRONZE } else { Color32::from_gray(70) };
    let frame = egui::Frame::new().corner_radius(4).inner_margin(10);
    let frame = match art {
        Some(_) => frame,
        None => frame.fill(Color32::from_rgba_unmultiplied(22, 17, 12, 200)).stroke(Stroke::new(1.5, edge)),
    };
    let behind = ui.painter().add(egui::Shape::Noop);
    let shown = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        // Columns would stretch each line of a text to both sides.
        ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), contents);
    });
    if let Some(art) = art {
        let tint = if on { Color32::from_white_alpha(235) } else { Color32::from_rgba_unmultiplied(130, 130, 130, 225) };
        let corners = (vec2(34.0, 16.0), 0.8);
        ui.painter().set(behind, art.sliced(art::TOOLTIP, TOOLTIP_FRAME, shown.response.rect, corners, tint));
    }
}

/// A framed group with the title on a strip of the game's plate.
pub fn section(ui: &mut Ui, art: Option<&Art>, title: &str, contents: impl FnOnce(&mut Ui)) {
    group(ui, true, |ui| {
        heading(ui, art, title);
        contents(ui);
    });
}

/// A section with a switch in its heading. While that is off, the rest is
/// grey and can't be used.
pub fn module(ui: &mut Ui, art: Option<&Art>, title: &str, on: &mut bool, contents: impl FnOnce(&mut Ui)) {
    group(ui, *on, |ui| {
            let top = ui.scope(|ui| {
                if !*on {
                    ui.multiply_opacity(0.45);
                }
                heading(ui, art, title);
            });
            let top = top.response.rect;
            let to = Rect::from_center_size(pos2(top.right() - 54.0, top.top() + 15.0), vec2(38.0, 18.0));
            switch(ui, to, title, on);
            ui.add_enabled_ui(*on, contents);
        });
}

/// A switch that is on or off, also told by the side its knob is on.
fn switch(ui: &mut Ui, rect: Rect, title: &str, on: &mut bool) {
    let mut response = ui.interact(rect.expand(3.0), ui.scope_id().with(("switch", title)), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, title));
    let slide = ui.ctx().animate_bool(response.id, *on);
    let painter = ui.painter();
    if let Some(art) = Art::of(ui) {
        // One of the game's little gems, sliding in a groove.
        let tint = if response.hovered() { Color32::WHITE } else { Color32::from_gray(225) };
        painter.add(art.sliced(art::BOX_INSET, BOX, rect, (Vec2::splat(10.0), 0.4), tint));
        painter.rect_stroke(rect, 3, Stroke::new(1.0, if response.hovered() { GOLD } else { BRONZE }), StrokeKind::Outside);
        let x = egui::lerp(rect.left() + 10.0..=rect.right() - 10.0, slide);
        let knob = Rect::from_center_size(pos2(x, rect.center().y), Vec2::splat(14.0));
        art.part(painter, art::ICONS, if *on { GEM_ON } else { GEM_OFF }, knob, tint);
        return switch_about(response, *on);
    }
    let fill = if *on { Color32::from_rgb(58, 110, 48) } else { Color32::from_gray(45) };
    let edge = if response.hovered() { GOLD } else { BRONZE };
    painter.rect(rect, 9, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
    let x = egui::lerp(rect.left() + 9.0..=rect.right() - 9.0, slide);
    painter.circle_filled(pos2(x, rect.center().y), 6.0, if *on { GOLD } else { Color32::from_gray(150) });
    switch_about(response, *on);
}

fn switch_about(response: Response, on: bool) {
    let about = if on { "On. Click to turn it off." } else { "Off. Click to turn it on." };
    response.on_hover_text(about).on_hover_cursor(egui::CursorIcon::PointingHand);
}

pub fn heading(ui: &mut Ui, art: Option<&Art>, title: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
    let painter = ui.painter();
    plate(painter, art, rect);
    text(painter, rect.center(), Align2::CENTER_CENTER, title, bold(13.0), GOLD);
    ui.add_space(3.0);
}

/// Fonts and colours for the standard widgets.
pub fn apply(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    fonts
        .families
        .insert(FontFamily::Name("serif".into()), fallback.clone());
    fonts.families.insert(FontFamily::Name("bold".into()), fallback);
    // The game's look uses fonts that ship with Windows.
    let windows = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    let folder = std::path::Path::new(&windows).join("Fonts");
    for (file, family) in [
        ("tahoma.ttf", FontFamily::Proportional),
        ("timesbd.ttf", FontFamily::Name("serif".into())),
        // The game's own interface font is Tahoma.
        ("tahomabd.ttf", FontFamily::Name("bold".into())),
    ] {
        if let Ok(data) = std::fs::read(folder.join(file)) {
            fonts
                .font_data
                .insert(file.into(), Arc::new(FontData::from_owned(data)));
            fonts.families.entry(family).or_default().insert(0, file.into());
        }
    }
    ctx.set_fonts(fonts);

    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = vec2(6.0, 5.0);
        style.spacing.button_padding = vec2(8.0, 2.0);
        // Hover and open animations only add lag.
        style.animation_time = 0.0;
        let v = &mut style.visuals;
        v.panel_fill = BACKGROUND;
        v.window_fill = INSET;
        v.window_stroke = Stroke::new(1.5, BRONZE);
        v.extreme_bg_color = INSET;
        v.selection.bg_fill = Color32::from_rgb(105, 76, 40);
        v.selection.stroke = Stroke::new(1.0, GOLD);
        let radius = CornerRadius::same(4);
        for (widget, fill, edge) in [
            (&mut v.widgets.noninteractive, PANEL, BRONZE),
            (&mut v.widgets.inactive, Color32::from_rgb(76, 60, 42), BRONZE),
            (&mut v.widgets.hovered, Color32::from_rgb(103, 80, 52), GOLD),
            (&mut v.widgets.active, Color32::from_rgb(60, 46, 32), GOLD),
            (&mut v.widgets.open, Color32::from_rgb(76, 60, 42), GOLD),
        ] {
            widget.bg_fill = fill;
            widget.weak_bg_fill = fill;
            widget.bg_stroke = Stroke::new(1.0, edge);
            widget.fg_stroke.color = TEXT;
            widget.corner_radius = radius;
        }
    });
}
