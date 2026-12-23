//! `mods/leonida/leonida.log`, and the message box for what the player has to fix.

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONWARNING, MB_SETFOREGROUND, MB_TOPMOST, MessageBoxW};

static LOG: OnceLock<(Mutex<File>, Instant)> = OnceLock::new();

/// Starts a new log and keeps the one from the last session next to it.
pub fn start(folder: &Path) {
    let path = folder.join("leonida.log");
    let _ = fs::rename(&path, folder.join("leonida.previous.log"));
    if let Ok(file) = File::create(path) {
        let _ = LOG.set((Mutex::new(file), Instant::now()));
    }
}

pub fn write(text: &str) {
    if let Some((file, start)) = LOG.get() {
        let line = format!("{:8.1} {text}\r\n", start.elapsed().as_secs_f32());
        let _ = file.lock().unwrap().write_all(line.as_bytes());
        #[cfg(test)]
        eprint!("{line}");
    }
}

macro_rules! log {
    ($($part:tt)*) => { $crate::runtime::log::write(&format!($($part)*)) };
}
pub(crate) use log;

/// Tells the player why there is no menu. Returns once the box is closed.
pub fn tell_player(text: &str) {
    write(text);
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<_>>();
    let (text, title) = (wide(text), wide("Leonida PC"));
    let style = MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST;
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), style) };
}
