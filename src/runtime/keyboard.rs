//! The keyboard, from the messages of the game's window.

use super::entry;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Windows this takes part in, and what handled their messages before.
static WINDOWS: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

/// Keys that went down since they were last asked about, a bit each. Windows keeps such a note too, but only for the
/// first one in the process who asks, and the emulator asks as well.
static TAPPED: [AtomicU32; 8] = [const { AtomicU32::new(0) }; 8];

/// Whether the game is in front. Its window is listened to from then on.
pub unsafe fn listen() -> bool {
    let window = GetForegroundWindow();
    let mut process = 0;
    GetWindowThreadProcessId(window, &mut process);
    if process != GetCurrentProcessId() {
        return false;
    }
    let mut windows = WINDOWS.lock().unwrap();
    if !windows.iter().any(|(known, _)| *known == window as usize) {
        let before = SetWindowLongPtrW(window, GWLP_WNDPROC, on_message as *const () as isize);
        windows.push((window as usize, before as usize));
    }
    true
}

/// Whether a key is down, or was for a moment since the last call.
pub fn pressed(key: i32) -> bool {
    let bit = 1 << (key % 32);
    let tapped = TAPPED[key as usize / 32].fetch_and(!bit, Ordering::Relaxed) & bit != 0;
    tapped || is_down(key)
}

pub fn is_down(key: i32) -> bool {
    unsafe { GetAsyncKeyState(key) < 0 }
}

/// Forgets keys that went down while nobody asked.
pub fn forget() {
    TAPPED.iter().for_each(|keys| keys.store(0, Ordering::Relaxed));
}

unsafe extern "system" fn on_message(window: HWND, message: u32, key: WPARAM, details: LPARAM) -> LRESULT {
    const REPEATED: LPARAM = 1 << 30;
    let before = {
        let mut windows = WINDOWS.lock().unwrap();
        let index = windows.iter().position(|(known, _)| *known == window as usize);
        let before = index.map(|index| windows[index].1);
        // The number of a window that is gone can come back for another one.
        if let (WM_NCDESTROY, Some(index)) = (message, index) {
            windows.remove(index);
        }
        before
    };
    if message == WM_KEYDOWN && key < 256 && details & REPEATED == 0 {
        TAPPED[key / 32].fetch_or(1 << (key % 32), Ordering::Relaxed);
    }
    if entry::is_open() {
        match message {
            WM_KEYDOWN => {
                entry::type_key(window, key, details);
                return 0;
            }
            WM_CHAR | WM_SYSCHAR | WM_DEADCHAR => return 0,
            _ => {}
        }
    }
    match before {
        Some(before) if before != 0 => {
            CallWindowProcW(std::mem::transmute::<usize, WNDPROC>(before), window, message, key, details)
        }
        _ => DefWindowProcW(window, message, key, details),
    }
}
