//! Small Win32 helpers.

use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// A zero-terminated UTF-16 string.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub fn app_icon() -> HICON {
    // Resource 1 is the icon embedded by build.rs.
    unsafe { LoadIconW(GetModuleHandleW(std::ptr::null()), std::ptr::without_provenance(1)) }
}

/// Shows what went wrong, and waits for it to be closed.
pub fn error_box(text: &str) {
    let (text, title) = (wide(text), wide("Music Camera - DSO"));
    let style = MB_OK | MB_ICONERROR | MB_TOPMOST | MB_SETFOREGROUND;
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), style) };
}

/// Has Windows keep exact time for this program, also while the game covers its
/// window. Else short waits may take three times as long then.
pub fn keep_time() {
    use windows_sys::Win32::System::Threading::*;
    let exact = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
        StateMask: 0,
    };
    // SAFETY: it is as large as said, and outlives the call. Older versions of
    // Windows refuse it, and don't need it.
    unsafe {
        SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, (&raw const exact).cast(), size_of_val(&exact) as u32);
        windows_sys::Win32::Media::timeBeginPeriod(1);
    }
}
