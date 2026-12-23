//! Changes to what the menu's own functions return: names of buttons and the author line.

use super::{entry, menu_fn, menu_variable, pads, tick};
use crate::addresses::{HOOK_STUBS, MENU_BASE, menu};
use crate::input::names::{self, Family};
use std::ffi::{CStr, CString, c_char};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

/// `jmp` through the address that follows.
fn jump(target: usize) -> [u8; 14] {
    let mut code = [0xff, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    code[6..].copy_from_slice(&target.to_le_bytes());
    code
}

const STUB: usize = 0x40;

/// The operand of a relative jump or call at `from`.
fn distance(from: usize, to: usize) -> [u8; 4] {
    ((to as isize - (from as isize + 5)) as i32).to_le_bytes()
}

/// Sends the menu's calls of a function to `replacement`, through stub number `slot`. Returns the address to call the
/// original at.
unsafe fn replace(offset: u32, replacement: usize, slot: usize) -> usize {
    const PROLOGUE: [u8; 8] = [0x55, 0x48, 0x89, 0xe5, 0x41, 0x57, 0x41, 0x56]; // push rbp; mov rbp, rsp; push r15, r14
    let function = MENU_BASE as usize + offset as usize;
    let stub = HOOK_STUBS as usize + slot * STUB;
    let original = stub + 16;
    let start = function as *mut [u8; 8];
    assert_eq!(*start, PROLOGUE, "unexpected code at {offset:#x}");
    (stub as *mut [u8; 14]).write(jump(replacement));
    (original as *mut [u8; 8]).write(PROLOGUE);
    ((original + 8) as *mut [u8; 14]).write(jump(function + 8));
    let mut code = [0xe9, 0, 0, 0, 0, 0x90, 0x90, 0x90];
    code[1..5].copy_from_slice(&distance(function, stub));
    start.write(code);
    original
}

/// Sends one call to `replacement` instead of `original`.
unsafe fn redirect(call: u32, original: u32, replacement: usize, slot: usize) {
    let site = MENU_BASE as usize + call as usize;
    let stub = HOOK_STUBS as usize + slot * STUB;
    let operand = (site + 1) as *mut [u8; 4];
    assert_eq!(*operand, distance(site, MENU_BASE as usize + original as usize), "unexpected code at {call:#x}");
    (stub as *mut [u8; 14]).write(jump(replacement));
    operand.write(distance(site, stub));
}

static BUTTON_TEXT: AtomicUsize = AtomicUsize::new(0);

pub unsafe fn install() {
    replace(menu::COMBO_HELP, combo_help as *const () as usize, 0);
    BUTTON_TEXT.store(replace(menu::BUTTON_TEXT, button_text as *const () as usize, 1), Ordering::Relaxed);
    redirect(menu::HUD_DRAW_CALL, menu::HUD_DRAW, entry::draw_menu as *const () as usize, 2);
    redirect(menu::POSITION_CALL, menu::NUMBER, position as *const () as usize, 3);
    redirect(menu::COUNT_CALL, menu::NUMBER, count as *const () as usize, 4);
}

/// Writes `text` and a zero to `at` if they fit, and returns where the text ends.
unsafe fn put(at: *mut c_char, end: *mut c_char, text: &str) -> *mut c_char {
    if at >= end {
        return at;
    }
    let size = if text.len() < end.offset_from(at) as usize { text.len() } else { 0 };
    at.copy_from_nonoverlapping(text.as_ptr().cast(), size);
    *at.add(size) = 0;
    at.add(size)
}

/// How to open the menu. The notice at the start calls this first, and only names the pad's buttons if there is one.
unsafe extern "sysv64" fn combo_help(at: *mut c_char, end: *mut c_char) -> *mut c_char {
    static NOTICE: OnceLock<()> = OnceLock::new();
    let first = NOTICE.set(()).is_ok();
    let family = pads::read().map(|(_, family)| family);
    let mut text = "F4".to_owned();
    if family.is_some() || !first {
        let combo = *menu_variable::<[u32; 2]>(menu::COMBO_NOW);
        text += " / ";
        text += &names::combo(combo[0], combo[1], family.unwrap_or(Family::Xbox));
    }
    put(at, end, &text)
}

unsafe extern "sysv64" fn button_text(at: *mut c_char, end: *mut c_char, text: *const c_char) -> *mut c_char {
    type ButtonText = unsafe extern "sysv64" fn(*mut c_char, *mut c_char, *const c_char) -> *mut c_char;
    let original: ButtonText = std::mem::transmute(BUTTON_TEXT.load(Ordering::Relaxed));
    let written = original(at, end, text);
    if !tick::keyboard_in_use() {
        return written;
    }
    match CStr::from_ptr(at).to_str() {
        Ok(text) => put(at, end, &names::for_keyboard(text)),
        Err(_) => written,
    }
}

unsafe fn number(at: *mut c_char, number: i32) -> *mut c_char {
    menu_fn!(menu::NUMBER, fn(*mut c_char, i32) -> *mut c_char)(at, number)
}

/// The number of the selected row. While a text is entered, how long it is.
unsafe extern "sysv64" fn position(at: *mut c_char, row: i32) -> *mut c_char {
    number(at, entry::length().map_or(row, |(length, _)| length as i32))
}

/// The number of rows. While a text is entered, how long it may be.
unsafe extern "sysv64" fn count(at: *mut c_char, rows: i32) -> *mut c_char {
    number(at, entry::length().map_or(rows, |(_, limit)| limit as i32))
}

/// The menu's author line, with the port next to it.
pub unsafe extern "sysv64" fn label(index: i32) -> *const c_char {
    static AUTHORS: OnceLock<CString> = OnceLock::new();
    let label = menu_fn!(menu::LABEL, fn(i32) -> *const c_char)(index);
    if index != 0 || *label == 0 {
        return label;
    }
    let line = || CString::new([CStr::from_ptr(label).to_bytes(), b" | PC port by wiktorekdev"].concat()).unwrap();
    AUTHORS.get_or_init(line).as_ptr()
}
