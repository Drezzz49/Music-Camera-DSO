//! A background thread owning the tray icon and what is on top of the game, so
//! they keep working while the window is hidden.

use crate::align;
use crate::art::Images;
use crate::graph;
use crate::layout::{Mark, Point, Screen};
use crate::overlay;
use crate::settings::{Element, State};
use crate::win::{app_icon, wide};
use eframe::egui;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, TryLockError};
use std::thread::{self, JoinHandle};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_REFRESH: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
const WM_SHUTDOWN: u32 = WM_APP + 3;
const WM_ALIGNED: u32 = WM_APP + 4;
const WM_SHOW: u32 = WM_APP + 5;

const MENU_OPEN: usize = 1;
const MENU_MUSIC: usize = 2;
const MENU_EXIT: usize = 3;

/// A focus event can arrive before the switch has happened, so the window in
/// front is also checked this often. It costs microseconds.
const RECHECK_MS: u32 = 250;
/// The timer that is for, and the one for the music.
const RECHECK: usize = 1;
const MUSIC: usize = 2;

/// What Windows knows the engine's window by, in every version of it, and that
/// of another program that moves the camera.
const CLASS: &str = "MusicCameraEngine";
const OTHER: &str = "TheArchiveEngine";

fn find(class: &str) -> HWND {
    let class = wide(class);
    // SAFETY: the name ends in a zero and outlives the call.
    unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) }
}

/// Whether Music Camera is open already, which then shows its window. One that
/// is just closing gets a moment.
pub fn is_open() -> bool {
    let open = find(CLASS);
    if !open.is_null() {
        // Windows only lets the program just started hand on the front.
        unsafe {
            AllowSetForegroundWindow(ASFW_ANY);
            PostMessageW(open, WM_SHOW, 0, 0);
        }
    }
    for _ in 0..30 {
        if find(CLASS).is_null() {
            return false;
        }
        thread::sleep(std::time::Duration::from_millis(100));
    }
    true
}

/// Whether another program that moves the camera is open.
pub fn other_is_open() -> bool {
    !find(OTHER).is_null()
}

fn game_window() -> HWND {
    find("Nebula3::MainWindow")
}

/// The game's drawing area, or the main screen if the game isn't running or is
/// minimised.
pub fn game_screen() -> Screen {
    let game = game_window();
    unsafe {
        if !game.is_null() && IsIconic(game) == 0 {
            let (mut area, mut corner) = (std::mem::zeroed::<RECT>(), POINT { x: 0, y: 0 });
            let known = GetClientRect(game, &mut area) != 0 && ClientToScreen(game, &mut corner) != 0;
            if known && area.right > 0 && area.bottom > 0 {
                return Screen { left: corner.x, top: corner.y, width: area.right, height: area.bottom };
            }
        }
        Screen { left: 0, top: 0, width: GetSystemMetrics(SM_CXSCREEN), height: GetSystemMetrics(SM_CYSCREEN) }
    }
}

pub struct Shared {
    state: Mutex<State>,
    pub main_window: AtomicIsize,
    engine_window: AtomicIsize,
    pub ui: OnceLock<egui::Context>,
    /// The game's art, once read (`None` if it couldn't be).
    pub art: OnceLock<Option<Images>>,
}

impl Shared {
    pub fn new(state: State) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(state),
            main_window: AtomicIsize::new(0),
            engine_window: AtomicIsize::new(0),
            ui: OnceLock::new(),
            art: OnceLock::new(),
        })
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The same, unless someone else is using it right now.
    pub fn try_state(&self) -> Option<MutexGuard<'_, State>> {
        match self.state.try_lock() {
            Ok(state) => Some(state),
            Err(TryLockError::Poisoned(e)) => Some(e.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    /// Tells the engine that settings may have changed.
    pub fn refresh(&self) {
        let window = self.engine_window.load(Ordering::Acquire) as HWND;
        if !window.is_null() {
            unsafe { PostMessageW(window, WM_REFRESH, 0, 0) };
        }
    }

    pub fn repaint_ui(&self) {
        if let Some(ui) = self.ui.get() {
            ui.request_repaint();
        }
    }
}

pub struct Engine {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    _camera: crate::camera::Follower,
}

impl Engine {
    pub fn start(shared: Arc<Shared>) -> Self {
        let (ready, started) = mpsc::channel();
        crate::music::start(shared.clone());
        let for_thread = shared.clone();
        let thread = thread::spawn(move || message_loop(for_thread, ready));
        let _ = started.recv();
        Self { _camera: crate::camera::Follower::start(shared.clone()), shared, thread: Some(thread) }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let window = self.shared.engine_window.load(Ordering::Acquire) as HWND;
        unsafe { PostMessageW(window, WM_SHUTDOWN, 0, 0) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Context {
    shared: Arc<Shared>,
    window: HWND,
    music_windows: [HWND; Element::MUSIC.len()],
    /// Whether the music is being drawn, by a timer of its own.
    playing: Cell<bool>,
    /// Something is being placed.
    aligning: Cell<bool>,
    taskbar_created: u32,
}

thread_local! {
    static CONTEXT: RefCell<Option<Rc<Context>>> = const { RefCell::new(None) };
}

fn message_loop(shared: Arc<Shared>, ready: Sender<()>) {
    let class = wide(CLASS);
    unsafe {
        let (instance, none) = (GetModuleHandleW(std::ptr::null()), std::ptr::null_mut());
        let definition =
            WNDCLASSW { lpfnWndProc: Some(window_proc), hInstance: instance, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&definition);
        let window =
            CreateWindowExW(0, class.as_ptr(), class.as_ptr(), WS_OVERLAPPED, 0, 0, 0, 0, none, none, instance, std::ptr::null());
        let context = Rc::new(Context {
            window,
            music_windows: std::array::from_fn(|_| overlay::create()),
            playing: Cell::default(),
            aligning: Cell::default(),
            taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            shared,
        });
        CONTEXT.set(Some(context.clone()));
        context.shared.engine_window.store(window as isize, Ordering::Release);
        context.tray(NIM_ADD);
        // Told when another window comes to the front, as the music may only be
        // shown over the game.
        let event = EVENT_SYSTEM_FOREGROUND;
        let hook = SetWinEventHook(event, event, none, Some(foreground_changed), 0, 0, WINEVENT_OUTOFCONTEXT);
        SetTimer(window, RECHECK, RECHECK_MS, None);
        context.apply_state();
        let _ = ready.send(());

        let mut message: MSG = std::mem::zeroed();
        while GetMessageW(&mut message, none, 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        UnhookWinEvent(hook);
        CONTEXT.set(None);
    }
}

unsafe extern "system" fn foreground_changed(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    if let Some(context) = CONTEXT.with_borrow(Clone::clone) {
        unsafe { PostMessageW(context.window, WM_REFRESH, 0, 0) };
    }
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // Cloned out so that menus, which pump messages, can re-enter this function.
    let context = CONTEXT.with_borrow(Clone::clone);
    let Some(context) = context else { return unsafe { DefWindowProcW(window, message, w, l) } };
    match message {
        WM_TIMER if w == MUSIC => context.update_music(),
        WM_REFRESH | WM_TIMER => context.apply_state(),
        // Not over the game while something is being placed there.
        WM_SHOW if !context.aligning.get() => context.show_main_window(),
        WM_ALIGNED => context.finish_aligning(w != 0),
        WM_TRAY => match l as u32 {
            WM_LBUTTONDBLCLK => context.show_main_window(),
            WM_RBUTTONUP => context.menu(),
            _ => {}
        },
        WM_SHUTDOWN => {
            align::close();
            context.tray(NIM_DELETE);
            unsafe { PostQuitMessage(0) };
        }
        // Explorer restarted and forgot the icon.
        m if m == context.taskbar_created => context.tray(NIM_ADD),
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    }
    0
}

impl Context {
    /// Brings what is on top of the game in line with the current state.
    fn apply_state(&self) {
        self.start_aligning();
        self.update_music();
    }

    /// Shows the music the camera moves to.
    fn update_music(&self) {
        let screen = game_screen();
        let game = game_window();
        let in_game = !game.is_null() && unsafe { GetForegroundWindow() } == game;
        let (music, elements) = {
            let state = self.shared.state();
            let s = &state.settings;
            // While one is being placed, the others show where they are.
            let seen = !s.only_in_game || in_game || state.aligning.is_some();
            let on = s.music.on && seen && !other_is_open();
            let elements: [(Option<Element>, Point); Mark::ALL.len()] = Mark::ALL.map(|mark| {
                let element = &s.elements[mark as usize];
                // While it is being placed, that shows it.
                let shown = on && element.on && state.aligning != Some(mark);
                (shown.then(|| element.clone()), s.layout.point(mark, screen))
            });
            (s.music, elements)
        };
        let any = elements.iter().any(|e| e.0.is_some());
        if self.playing.replace(any) != any {
            unsafe {
                if any {
                    SetTimer(self.window, MUSIC, graph::EACH, None);
                } else {
                    KillTimer(self.window, MUSIC);
                }
            }
        }
        let scale = screen.height as f32 / 1080.0;
        for (i, (window, (element, at))) in self.music_windows.iter().zip(elements).enumerate() {
            graph::update(i, *window, element.as_ref(), &music, at, scale);
        }
    }

    fn start_aligning(&self) {
        if self.aligning.get() {
            return;
        }
        let editor = {
            let mut state = self.shared.state();
            let Some(mark) = state.aligning else { return };
            let element = state.settings.elements[mark as usize].clone();
            let look = (element.scale, element.width, element.align);
            let draw = move |width, scale| graph::sample(mark as usize, &element, width, scale);
            let editor = align::Editor::new(mark, &state.settings.layout, game_screen(), look, Box::new(draw));
            if editor.is_none() {
                state.aligning = None;
            }
            editor
        };
        let Some(editor) = editor else { return };
        self.aligning.set(true);
        // Get our own window out of the way and bring the game forward.
        let main = self.shared.main_window.load(Ordering::Acquire) as HWND;
        let game = game_window();
        unsafe {
            if !main.is_null() {
                ShowWindow(main, SW_HIDE);
            }
            if !game.is_null() {
                SetForegroundWindow(game);
            }
        }
        align::open(editor, self.window, WM_ALIGNED, self.shared.art.get().and_then(Option::as_ref));
    }

    fn finish_aligning(&self, keep: bool) {
        let edited = align::close();
        self.aligning.set(false);
        {
            let mut state = self.shared.state();
            if let Some((mark, mut editor)) = state.aligning.take().zip(edited).filter(|_| keep) {
                editor.apply(&mut state.settings.layout);
                let element = &mut state.settings.elements[mark as usize];
                (element.scale, element.width, element.align) = (editor.percent, editor.width, editor.align);
                state.save();
            }
        }
        self.show_main_window();
        self.apply_state();
    }

    fn tray(&self, operation: NOTIFY_ICON_MESSAGE) {
        unsafe {
            let mut icon: NOTIFYICONDATAW = std::mem::zeroed();
            icon.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            icon.hWnd = self.window;
            icon.uID = 1;
            icon.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            icon.uCallbackMessage = WM_TRAY;
            icon.hIcon = app_icon();
            let tip = wide("Music Camera - DSO");
            icon.szTip[..tip.len()].copy_from_slice(&tip);
            Shell_NotifyIconW(operation, &icon);
        }
    }

    fn show_main_window(&self) {
        let window = self.shared.main_window.load(Ordering::Acquire) as HWND;
        if !window.is_null() {
            unsafe {
                ShowWindow(window, if IsIconic(window) != 0 { SW_RESTORE } else { SW_SHOW });
                SetForegroundWindow(window);
            }
            self.shared.repaint_ui();
        }
    }

    fn menu(&self) {
        let choice = unsafe {
            let menu = CreatePopupMenu();
            let moves = if self.shared.state().settings.music.on { MF_CHECKED } else { MF_STRING };
            for (flags, id, text) in [(MF_STRING, MENU_OPEN, "Open"), (moves, MENU_MUSIC, "Move to the music"), (MF_STRING, MENU_EXIT, "Exit")] {
                AppendMenuW(menu, flags, id, wide(text).as_ptr());
            }
            let mut at = POINT { x: 0, y: 0 };
            GetCursorPos(&mut at);
            // Without this the menu doesn't close when clicking elsewhere.
            SetForegroundWindow(self.window);
            let choice = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, 0, self.window, std::ptr::null());
            DestroyMenu(menu);
            choice as usize
        };
        match choice {
            MENU_OPEN => self.show_main_window(),
            MENU_MUSIC => {
                let mut state = self.shared.state();
                state.settings.music.on = !state.settings.music.on;
                state.save();
            }
            MENU_EXIT => {
                // A hidden window wouldn't process the close request.
                self.show_main_window();
                let window = self.shared.main_window.load(Ordering::Acquire) as HWND;
                unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
            }
            _ => {}
        }
        self.apply_state();
        self.shared.repaint_ui();
    }
}
