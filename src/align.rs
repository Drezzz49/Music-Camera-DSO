//! Placing a part of the music on the screen: a picture of it over the game, to
//! drag and to pull larger or smaller, and a panel with buttons. Clicks
//! anywhere else go to the game.

use crate::art::{self, Image};
use crate::layout::{Align, Layout, Mark, Point, Screen};
use crate::overlay::{self, Area, Canvas, Rgb, Writer, inset};
use crate::settings::{SCALE_MAX, SCALE_MIN, WIDTH_MAX, WIDTH_MIN};
use crate::win::wide;
use std::cell::RefCell;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, ReleaseCapture, SetCapture};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const PANEL: (i32, i32) = (450, 146);
/// Each with where it is on the panel.
const BUTTONS: [(Button, &str, (i32, i32)); 5] = [
    (Button::Save, "Save", (12, 64)),
    (Button::Reset, "Usual place", (158, 64)),
    (Button::Cancel, "Cancel", (304, 64)),
    // At the ends of a second row, the size between.
    (Button::Smaller, "Smaller", (12, 102)),
    (Button::Larger, "Larger", (304, 102)),
];
const BUTTON: (i32, i32) = (134, 30);
const SIZE_STEP: i32 = 5;
/// How close to the border counts as on it.
const EDGE: i32 = 8;

const GOLD: Rgb = [240, 208, 136];
const BRONZE: Rgb = [128, 94, 52];
const DARK: Rgb = [28, 22, 16];
const WHITE: Rgb = [255, 255, 255];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Button {
    Save,
    Reset,
    Cancel,
    Smaller,
    Larger,
}

/// Which edges of the picture the mouse is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Edges {
    left: bool,
    right: bool,
    top: bool,
    bottom: bool,
}

impl Edges {
    fn any(self) -> bool {
        self != Self::default()
    }

    /// The mouse cursor to show.
    fn cursor(self) -> windows_sys::core::PCWSTR {
        match (self.left || self.right, self.top || self.bottom) {
            (true, true) if self.left == self.top => IDC_SIZENWSE,
            (true, true) => IDC_SIZENESW,
            (true, false) => IDC_SIZEWE,
            _ => IDC_SIZENS,
        }
    }
}

#[derive(Clone, Copy)]
enum Drag {
    /// The picture or the panel, and where its corner is from the mouse.
    Picture(i32, i32),
    Panel(i32, i32),
    /// Which edges, where the picture was, its size in pixels and in percent.
    Resize(Edges, Point, (i32, i32), i32),
}

/// Draws it `width` wide, or as usual with 0, at a scale.
pub type Draw = Box<dyn Fn(i32, f32) -> Option<Canvas>>;

/// What is being placed. All points are relative to the game's drawing area.
pub struct Editor {
    mark: Mark,
    screen: Screen,
    /// Its upper left corner.
    at: Point,
    pub percent: i32,
    /// 0 until a side is pulled.
    pub width: i32,
    /// Which part of it its place is that of.
    pub align: Align,
    draw: Draw,
    look: Canvas,
    panel: Point,
    drag: Option<Drag>,
}

impl Editor {
    pub fn new(mark: Mark, layout: &Layout, screen: Screen, (percent, width, align): (i32, i32, Align), draw: Draw) -> Option<Self> {
        let look = draw(width, screen.height as f32 / 1080.0 * percent as f32 / 100.0)?;
        let panel = Point { x: (screen.width - PANEL.0) / 2, y: screen.height / 10 };
        let mut editor = Self { mark, screen, at: panel, percent, width, align, draw, look, panel, drag: None };
        editor.show(layout, align);
        Some(editor)
    }

    fn size(&self) -> (i32, i32) {
        (self.look.width as i32, self.look.height as i32)
    }

    fn show(&mut self, layout: &Layout, align: Align) {
        let corner = layout.point(self.mark, self.screen);
        let shift = align.before(self.size().0);
        self.place(Point { x: corner.x - self.screen.left - shift, y: corner.y - self.screen.top });
    }

    /// Kept on the screen.
    fn place(&mut self, at: Point) {
        self.at = Point {
            x: at.x.clamp(0, (self.screen.width - self.size().0).max(0)),
            y: at.y.clamp(0, (self.screen.height - 1).max(0)),
        };
    }

    /// Notes its place. The graph is as wide as it was made, so it keeps to the
    /// side of the screen it is on. A text keeps the side that was chosen, no
    /// matter how long the one shown just now is.
    pub fn apply(&mut self, layout: &mut Layout) {
        let width = self.size().0;
        if self.mark == Mark::Graph {
            self.align = if self.at.x + width / 2 > self.screen.width / 2 { Align::Right } else { Align::Left };
        }
        let x = self.at.x + self.align.before(width);
        let corner = Point { x: self.screen.left + x, y: self.screen.top + self.at.y };
        layout.place(self.mark, corner, self.screen);
    }

    fn scale(&self) -> f32 {
        self.screen.height as f32 / 1080.0 * self.percent as f32 / 100.0
    }

    fn redraw(&mut self) {
        if let Some(look) = (self.draw)(self.width, self.scale()) {
            self.look = look;
        }
    }

    fn resize(&mut self, percent: i32) {
        self.percent = percent.clamp(SCALE_MIN, SCALE_MAX);
        self.redraw();
    }

    /// The edges of the picture `at` is on.
    fn edges(&self, at: Point) -> Edges {
        let (x, y, (w, h)) = (at.x - self.at.x, at.y - self.at.y, self.size());
        if !(0..w).contains(&x) || !(0..h).contains(&y) {
            return Edges::default();
        }
        Edges { left: x < EDGE, right: x >= w - EDGE, top: y < EDGE, bottom: y >= h - EDGE }
    }

    fn press_picture(&mut self, at: Point) {
        let edges = self.edges(at);
        self.drag = Some(if edges.any() {
            Drag::Resize(edges, self.at, self.size(), self.percent)
        } else {
            Drag::Picture(self.at.x - at.x, self.at.y - at.y)
        });
    }

    /// The mouse went down on the panel. Returns the button hit, if any.
    fn press_panel(&mut self, at: Point) -> Option<Button> {
        let (x, y) = (at.x - self.panel.x, at.y - self.panel.y);
        let hit = BUTTONS.iter().find(|(_, _, (l, t))| (*l..l + BUTTON.0).contains(&x) && (*t..t + BUTTON.1).contains(&y));
        if hit.is_none() {
            self.drag = Some(Drag::Panel(-x, -y));
        }
        hit.map(|b| b.0)
    }

    /// The mouse moved. Whether anything did with it.
    fn moved(&mut self, at: Point) -> bool {
        match self.drag {
            None => return false,
            Some(Drag::Picture(dx, dy)) => self.place(Point { x: at.x + dx, y: at.y + dy }),
            Some(Drag::Panel(dx, dy)) => {
                self.panel = Point {
                    x: (at.x + dx).clamp(0, (self.screen.width - PANEL.0).max(0)),
                    y: (at.y + dy).clamp(0, (self.screen.height - PANEL.1).max(0)),
                };
            }
            Some(Drag::Resize(edges, origin, (width, height), percent)) => {
                // How large the picture would be with its edge under the mouse.
                let wider = if edges.right { at.x - origin.x } else { origin.x + width - at.x };
                let taller = if edges.bottom { at.y - origin.y } else { origin.y + height - at.y };
                let ratio = |now: i32, before: i32| now as f32 / before.max(1) as f32;
                match (edges.left || edges.right, edges.top || edges.bottom) {
                    // A side alone only stretches it.
                    (true, false) if !self.mark.keeps_shape() => {
                        let at_full = (wider as f32 / overlay::limited(self.scale())).round() as i32;
                        self.width = at_full.clamp(WIDTH_MIN, WIDTH_MAX);
                        self.redraw();
                    }
                    (across, down) => {
                        let by = match (across, down) {
                            (true, true) => ratio(wider, width).max(ratio(taller, height)),
                            (true, false) => ratio(wider, width),
                            _ => ratio(taller, height),
                        };
                        self.resize((percent as f32 * by).round() as i32);
                    }
                }
                // The opposite edge stays where it was.
                let size = self.size();
                self.place(Point {
                    x: if edges.left { origin.x + width - size.0 } else { origin.x },
                    y: if edges.top { origin.y + height - size.1 } else { origin.y },
                });
            }
        }
        true
    }

    /// Larger or smaller around its place.
    fn step(&mut self, by: i32) {
        self.resize(self.percent + by);
        self.place(self.at);
    }

    /// Handles mouse and keys. `Some` when the user is done: whether to save.
    fn input(&mut self, on_panel: bool, input: Input) -> Option<bool> {
        match input {
            Input::Down(at) if on_panel => match self.press_panel(at)? {
                Button::Save => return Some(true),
                Button::Cancel => return Some(false),
                Button::Reset => {
                    self.width = 0;
                    self.resize(100);
                    self.show(&Layout::default(), Align::Left);
                }
                Button::Smaller => self.step(-SIZE_STEP),
                Button::Larger => self.step(SIZE_STEP),
            },
            Input::Down(at) => self.press_picture(at),
            Input::Move(at) => drop(self.moved(at)),
            Input::Up => self.drag = None,
            Input::Wheel(steps) => self.step(steps * SIZE_STEP),
            Input::Key(key, far) => {
                let step = if far { 10 } else { 1 };
                let (dx, dy) = match key {
                    0x0D => return Some(true),
                    0x1B => return Some(false),
                    0x25 => (-step, 0),
                    0x26 => (0, -step),
                    0x27 => (step, 0),
                    0x28 => (0, step),
                    _ => return None,
                };
                self.place(Point { x: self.at.x + dx, y: self.at.y + dy });
            }
        }
        None
    }
}

#[derive(Clone, Copy)]
enum Input {
    /// Points are relative to the game's drawing area.
    Down(Point),
    Move(Point),
    Up,
    /// Wheel notches, away from the user being positive.
    Wheel(i32),
    /// A virtual key, and whether Shift is held.
    Key(usize, bool),
}

/// The picture inside a bright edge.
fn highlighted(look: &Canvas) -> Canvas {
    let mut canvas = Canvas::new(look.width, look.height);
    canvas.pixels.copy_from_slice(&look.pixels);
    let (w, h) = (canvas.width as f32, canvas.height as f32);
    for side in [[0.0, 0.0, w, 2.0], [0.0, h - 2.0, w, h], [0.0, 0.0, 2.0, h], [w - 2.0, 0.0, w, h]] {
        canvas.fill(side, GOLD, 255);
    }
    canvas
}

fn panel(writer: &mut Writer, mark: Mark, percent: i32, button: Option<&Image>) -> Canvas {
    let area: Area = [0.0, 0.0, PANEL.0 as f32, PANEL.1 as f32];
    let mut canvas = Canvas::new(PANEL.0 as usize, PANEL.1 as usize);
    canvas.fill(area, BRONZE, 255);
    canvas.fill(inset(area, 2.0), DARK, 240);
    writer.font(16, true);
    writer.write(&mut canvas, 14, 10, &format!("Place the {}", mark.label()), GOLD);
    writer.font(13, false);
    let help = if mark.keeps_shape() { "Drag to move, sides or corners for size." } else { "Drag to move, sides for width, corners for size." };
    writer.write(&mut canvas, 14, 36, help, [230, 221, 203]);
    writer.font(14, true);
    for (_, label, (x, y)) in BUTTONS {
        let area = [x as f32, y as f32, (x + BUTTON.0) as f32, (y + BUTTON.1) as f32];
        if let Some(image) = button {
            canvas.sprite(image, [1.0, 2.0, 255.0, 89.0], area, WHITE, (false, false));
        } else {
            canvas.fill(area, BRONZE, 255);
            canvas.fill(inset(area, 1.0), [20, 62, 115], 255);
        }
        let (width, height) = writer.measure(label);
        writer.write(&mut canvas, x + (BUTTON.0 - width) / 2, y + (BUTTON.1 - height) / 2, label, WHITE);
    }
    writer.font(15, true);
    let size = format!("Size {percent} %");
    let (width, height) = writer.measure(&size);
    writer.write(&mut canvas, (PANEL.0 - width) / 2, 102 + (BUTTON.1 - height) / 2, &size, GOLD);
    canvas
}

struct Open {
    editor: Editor,
    picture: HWND,
    panel: HWND,
    button: Option<Image>,
    writer: Writer,
    /// Told when the user is done.
    owner: HWND,
    message: u32,
}

impl Open {
    /// Puts a picture on one of our windows at a point of the game's area.
    fn present(&self, window: HWND, at: Point, canvas: &Canvas) {
        let screen = self.editor.screen;
        unsafe { overlay::present(window, Point { x: at.x + screen.left, y: at.y + screen.top }, canvas) };
    }

    fn draw(&mut self) {
        self.present(self.picture, self.editor.at, &highlighted(&self.editor.look));
        let panel = panel(&mut self.writer, self.editor.mark, self.editor.percent, self.button.as_ref());
        self.present(self.panel, self.editor.panel, &panel);
    }
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

/// Shows the editor over the game. When the user is done, `message` is posted to
/// `owner` with `wparam` 1 for save; then call [`close`]. Must be called on a
/// thread with a message loop.
pub fn open(editor: Editor, owner: HWND, message: u32, images: Option<&art::Images>) {
    close();
    let Some(writer) = Writer::new(600, 48) else {
        // Told as cancelled rather than leave the program waiting.
        unsafe { PostMessageW(owner, message, 0, 0) };
        return;
    };
    let button = images.and_then(|all| all.get(art::BUTTON));
    let button = button.map(|i| Image { width: i.width, height: i.height, rgba: i.rgba.clone() });
    let class = wide("MusicCameraAlign");
    let window = || unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let definition =
            WNDCLASSW { lpfnWndProc: Some(window_proc), hInstance: instance, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&definition); // fails harmlessly after the first time
        let (style, none) = (WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW, std::ptr::null_mut());
        CreateWindowExW(style, class.as_ptr(), class.as_ptr(), WS_POPUP, 0, 0, 0, 0, none, none, instance, std::ptr::null())
    };
    let mut open = Open { editor, picture: window(), panel: window(), button, writer, owner, message };
    open.draw();
    for window in [open.picture, open.panel] {
        unsafe { ShowWindow(window, SW_SHOWNOACTIVATE) };
    }
    OPEN.set(Some(open));
}

/// Removes the windows and hands back what was edited.
pub fn close() -> Option<Editor> {
    let open = OPEN.take()?;
    for window in [open.picture, open.panel] {
        unsafe { DestroyWindow(window) };
    }
    Some(open.editor)
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // `try_borrow_mut`: creating, moving and destroying windows sends messages here too.
    let handled = OPEN.with(|cell| {
        let Ok(mut open) = cell.try_borrow_mut() else { return false };
        let Some(open) = open.as_mut() else { return false };
        // Where the mouse is now: the window itself moves while dragging.
        let mouse = || {
            let mut at = POINT { x: 0, y: 0 };
            unsafe { GetCursorPos(&mut at) };
            Point { x: at.x - open.editor.screen.left, y: at.y - open.editor.screen.top }
        };
        let input = match message {
            WM_LBUTTONDOWN => {
                unsafe { SetCapture(window) };
                Input::Down(mouse())
            }
            WM_MOUSEMOVE if open.editor.drag.is_none() => return true,
            WM_MOUSEMOVE => Input::Move(mouse()),
            WM_LBUTTONUP => {
                unsafe { ReleaseCapture() };
                Input::Up
            }
            WM_MOUSEWHEEL => Input::Wheel(i32::from((w >> 16) as u16 as i16).signum()),
            WM_KEYDOWN => Input::Key(w, unsafe { GetKeyState(0x10) } < 0),
            WM_SETCURSOR => {
                let edges = if window == open.picture { open.editor.edges(mouse()) } else { Edges::default() };
                let shape = if window == open.panel {
                    IDC_ARROW
                } else if edges.any() {
                    edges.cursor()
                } else {
                    IDC_SIZEALL
                };
                unsafe { SetCursor(LoadCursorW(std::ptr::null_mut(), shape)) };
                return true;
            }
            _ => return false,
        };
        match open.editor.input(window == open.panel, input) {
            Some(save) => drop(unsafe { PostMessageW(open.owner, open.message, usize::from(save), 0) }),
            None => open.draw(),
        }
        true
    });
    if handled {
        // WM_SETCURSOR wants "done", the others zero.
        LRESULT::from(message == WM_SETCURSOR)
    } else {
        unsafe { DefWindowProcW(window, message, w, l) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Screen = Screen { left: 100, top: 50, width: 1920, height: 1080 };

    fn editor(mark: Mark, layout: &Layout, align: Align) -> Editor {
        // As wide as asked, or 300, and 50 high.
        let draw = |width: i32, scale: f32| {
            let width = if width == 0 { 300 } else { width };
            Some(Canvas::new((width as f32 * scale) as usize, (50.0 * scale) as usize))
        };
        Editor::new(mark, layout, SCREEN, (100, 0, align), Box::new(draw)).unwrap()
    }

    fn drag(editor: &mut Editor, from: (i32, i32), to: (i32, i32)) {
        editor.input(false, Input::Down(Point { x: from.0, y: from.1 }));
        editor.input(false, Input::Move(Point { x: to.0, y: to.1 }));
        editor.input(false, Input::Up);
    }

    #[test]
    fn it_is_kept_where_it_is_put_on_either_side() {
        let mut layout = Layout::default();
        let mut align = Align::Left;
        for (x, corner) in [(200, 200), (1500, 1800)] {
            let mut e = editor(Mark::Graph, &layout, align);
            let grab = (e.at.x + 100, e.at.y + 25);
            drag(&mut e, grab, (x + 100, 325));
            assert_eq!(e.at, Point { x, y: 300 });
            e.apply(&mut layout);
            align = e.align;
            assert_eq!(layout.point(Mark::Graph, SCREEN), Point { x: 100 + corner, y: 350 });
            // Opened again it is still there.
            assert_eq!(editor(Mark::Graph, &layout, align).at, e.at);
        }
    }

    #[test]
    fn a_text_keeps_its_side_however_long_it_is() {
        // 300 wide, over the middle of the screen.
        for (align, x) in [(Align::Left, 900), (Align::Centre, 1050), (Align::Right, 1200)] {
            let mut layout = Layout::default();
            let mut e = editor(Mark::Song, &layout, align);
            let grab = (e.at.x + 100, e.at.y + 25);
            drag(&mut e, grab, (1000, 325));
            e.apply(&mut layout);
            assert_eq!((e.align, layout.point(Mark::Song, SCREEN)), (align, Point { x: 100 + x, y: 350 }));
            assert_eq!(editor(Mark::Song, &layout, align).at, e.at);
        }
    }

    #[test]
    fn sides_and_corners_change_the_size_around_the_opposite_one() {
        let mut e = editor(Mark::Graph, &Layout::default(), Align::Left);
        let at = e.at;
        drag(&mut e, (at.x + 298, at.y + 25), (at.x + 400, at.y + 25));
        assert_eq!((e.width, e.percent, e.at), (400, 100, at));
        drag(&mut e, (at.x + 1, at.y + 1), (at.x - 200, at.y - 25));
        assert_eq!((e.width, e.percent, e.size()), (400, 150, (600, 75)));
        assert_eq!(e.at, Point { x: at.x - 200, y: at.y - 25 });
        // A text has no width of its own.
        let mut e = editor(Mark::Song, &Layout::default(), Align::Left);
        let at = e.at;
        drag(&mut e, (at.x + 298, at.y + 25), (at.x + 450, at.y + 25));
        assert_eq!((e.width, e.percent), (0, 150));
    }

    #[test]
    fn the_buttons_and_keys_work() {
        let mut e = editor(Mark::Graph, &Layout::default(), Align::Left);
        let usual = e.at;
        let press = |e: &mut Editor, i: usize| {
            let (x, y) = BUTTONS[i].2;
            e.input(true, Input::Down(Point { x: e.panel.x + x + 5, y: e.panel.y + y + 5 }))
        };
        assert_eq!((press(&mut e, 4), e.percent), (None, 105));
        e.input(false, Input::Wheel(-2));
        e.input(false, Input::Key(0x27, true));
        assert_eq!((e.percent, e.at.x), (95, usual.x + 10));
        press(&mut e, 1);
        assert_eq!((e.percent, e.at), (100, usual));
        let mut layout = Layout::default();
        e.apply(&mut layout);
        assert_eq!(layout, Layout::default());
        assert_eq!((press(&mut e, 0), press(&mut e, 2), e.input(false, Input::Key(0x1b, false))), (Some(true), Some(false), Some(false)));
    }
}
