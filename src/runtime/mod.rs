//! The part that runs inside the game.
//!
//! Calls between the menu and this code use the menu's System V convention, calls between the title and this code
//! the Win64 one.

mod adapters;
mod console;
mod entry;
mod files;
mod gfx;
mod hooks;
mod hud;
mod install;
mod keyboard;
mod log;
mod memory;
mod pads;
mod report;
#[cfg(test)]
mod smoke;
mod tick;
mod title;
mod views;

use crate::addresses::MENU_BASE;
use crate::menu::data::Files;
use std::ffi::c_void;
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{HINSTANCE, TRUE};
use windows_sys::Win32::System::LibraryLoader::DisableThreadLibraryCalls;
use windows_sys::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows_sys::core::BOOL;

/// Where everything ended up. Set once, before the first call into the menu.
struct Game {
    title: usize,
    /// The low block, `addresses::low`.
    low: usize,
    /// Zeros behind game data without a counterpart.
    unmapped: usize,
    /// What the menu and its loader share: `BBSMENL2` on the console.
    block: usize,
    /// The three request boxes of the console's helper.
    mailbox: usize,
    /// The memory the menu allocates from.
    arena: std::ops::Range<usize>,
    menu_end: usize,
    files: Files<'static>,
}

static GAME: OnceLock<Game> = OnceLock::new();

fn game() -> &'static Game {
    GAME.get().expect("installed")
}

impl Game {
    /// A value in the title's data.
    unsafe fn title_value<T: Copy>(&self, rva: u32) -> T {
        ((self.title + rva as usize) as *const T).read_unaligned()
    }
}

/// A variable of the menu.
fn menu_variable<T>(offset: u32) -> *mut T {
    (MENU_BASE + offset as u64) as *mut T
}

/// A function of the menu, with the type the caller expects.
macro_rules! menu_fn {
    ($offset:expr, fn($($argument:ty),*) $(-> $result:ty)?) => {
        std::mem::transmute::<usize, unsafe extern "sysv64" fn($($argument),*) $(-> $result)?>(
            $crate::addresses::MENU_BASE as usize + $offset as usize,
        )
    };
}
use menu_fn;

/// A function of the title.
macro_rules! title_fn {
    ($rva:expr, fn($($argument:ty),*) $(-> $result:ty)?) => {
        std::mem::transmute::<usize, unsafe extern "system" fn($($argument),*) $(-> $result)?>(
            $crate::runtime::game().title + $rva as usize,
        )
    };
}
use title_fn;

/// What the title passes to the handler of a native.
#[repr(C)]
struct NativeCall {
    arguments: *mut u64,
    result: *mut u64,
    count: i32,
}

unsafe fn call_native(rva: u32, arguments: &mut [u64]) -> u64 {
    let mut result = 0;
    let mut call = NativeCall { arguments: arguments.as_mut_ptr(), result: &mut result, count: arguments.len() as i32 };
    title_fn!(rva, fn(*mut NativeCall))(&mut call);
    result
}

#[unsafe(no_mangle)]
extern "system" fn DllMain(module: HINSTANCE, reason: u32, _: *mut c_void) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {
        unsafe { DisableThreadLibraryCalls(module) };
        // Windows holds a lock during this call that starting up would need.
        let module = module as usize;
        std::thread::spawn(move || install::run(module));
    }
    TRUE
}
