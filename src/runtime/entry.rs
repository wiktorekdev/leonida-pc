//! Shows [`crate::entry`] as a page of the menu while the menu waits for a text.
//!
//! The menu draws the page like any other, from rows written here. The keys are drawn on top of it.

use super::gfx::{self, Movie, Style, Value};
use super::memory::pointer;
use super::{game, menu_fn, menu_variable};
use crate::addresses::menu::draw;
use crate::addresses::{CONTROL_BASE, control, low, menu};
use crate::entry::{COLUMNS, Entry, Input, KEY_ROWS, Outcome, PadKeys, ROWS, TEXT_ROW};
use crate::input::Pad;
use crate::input::names::Family;
use std::collections::VecDeque;
use std::ffi::{CString, c_char};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;
use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

/// A page number the menu does not use.
const PAGE: i32 = 183;

/// What the menu sees in the low block.
mod status {
    pub const TYPING: u32 = 0;
    pub const ACCEPTED: u32 = 1;
    pub const CANCELLED: u32 = 2;
}

/// How the menu describes a page and its rows.
#[repr(C)]
#[derive(Clone, Copy)]
struct Page {
    rows: *const Row,
    count: u32,
    reserved: u32,
    title: *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Row {
    kind: u64,
    label: *const c_char,
    value: usize,
    reserved: [usize; 3],
    /// On the right side of the row.
    note: *const c_char,
    help: usize,
}

const _: () = assert!(size_of::<Row>() == 64 && size_of::<Page>() == 24);

/// A row with a note.
const NOTED: u64 = 5;

struct Session {
    entry: Entry,
    pad: PadKeys,
    family: Family,
    outcome: Option<Outcome>,
    changed: bool,
    /// Page, row and first row on screen to go back to.
    before: (i32, i32, i32),
    rows: Box<[Row; ROWS]>,
    /// The menu may still read texts that were replaced a moment ago.
    texts: VecDeque<Vec<CString>>,
}

// The pointers are to the session's own texts.
unsafe impl Send for Session {}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);

pub fn is_open() -> bool {
    SESSION.lock().unwrap().is_some()
}

/// Length and limit of the text that is being entered.
pub fn length() -> Option<(usize, usize)> {
    SESSION.lock().unwrap().as_ref().map(|open| open.entry.length())
}

unsafe fn page() -> *mut Page {
    menu_variable::<Page>(menu::PAGES as u32).add(PAGE as usize)
}

unsafe fn go_to(page: i32, row: i32) {
    menu_fn!(menu::GO_TO, fn(i32, i32) -> i32)(page, row);
}

unsafe fn status() -> *mut u32 {
    (game().low + low::ENTRY_STATUS as usize) as *mut u32
}

unsafe fn wide(text: *const u16) -> String {
    if text.is_null() {
        return String::new();
    }
    let length = (0..512).position(|i| *text.add(i) == 0).unwrap_or(0);
    String::from_utf16_lossy(std::slice::from_raw_parts(text, length))
}

/// What the menu asks the console's keyboard for.
#[repr(C)]
pub struct Request {
    reserved: u64,
    title: *const u16,
    description: *const u16,
    text: *const u16,
    limit: u32,
}

pub unsafe extern "sysv64" fn open(request: *const Request) {
    let mut session = SESSION.lock().unwrap();
    if session.is_some() {
        return;
    }
    let request = &*request;
    let variable = |offset| *menu_variable::<i32>(offset);
    *session = Some(Session {
        entry: Entry::new(wide(request.title), &wide(request.text), request.limit as usize),
        pad: PadKeys::new(),
        family: Family::Xbox,
        outcome: None,
        changed: true,
        before: (variable(menu::PAGE), variable(menu::ROW), variable(menu::SCROLL)),
        rows: Box::new(
            [Row { kind: 0, label: c"".as_ptr(), value: 0, reserved: [0; 3], note: c"".as_ptr(), help: 0 }; ROWS],
        ),
        texts: VecDeque::new(),
    });
    *status() = status::TYPING;
}

/// One frame of the script thread, before the menu's own.
pub unsafe fn update(pad: Option<(Pad, Family)>) {
    let mut session = SESSION.lock().unwrap();
    let Some(open) = session.as_mut() else { return };
    if let Some((pad, family)) = pad
        && let Some(input) = open.pad.read(&pad, Instant::now())
    {
        open.family = family;
        open.outcome = open.outcome.or(open.entry.press(input));
        open.changed = true;
    }
    if let Some(outcome) = open.outcome {
        let mut text = open.entry.text().into_bytes();
        if outcome == Outcome::Cancelled {
            text.clear();
        }
        text.push(0);
        let out = (game().low + low::ENTRY_TEXT as usize) as *mut u8;
        out.copy_from_nonoverlapping(text.as_ptr(), text.len());
        let (page_before, row, scroll) = open.before;
        go_to(page_before, row);
        *menu_variable::<i32>(menu::SCROLL) = scroll;
        page().write(Page { rows: std::ptr::null(), count: 0, reserved: 0, title: std::ptr::null() });
        *status() = if outcome == Outcome::Accepted { status::ACCEPTED } else { status::CANCELLED };
        // The rows stay a while: the frame being drawn may still use them.
        static LAST: Mutex<Option<Session>> = Mutex::new(None);
        *LAST.lock().unwrap() = session.take();
    } else if std::mem::take(&mut open.changed) {
        open.show();
        REVISION.fetch_add(1, Ordering::Relaxed);
    }
}

impl Session {
    unsafe fn show(&mut self) {
        /// What fits into a row.
        const VISIBLE: usize = 36;
        let entry = &self.entry;
        let (before, after) = entry.visible(VISIBLE);
        let [space, delete, capitals, accept, cancel] = match (entry.uses_keyboard(), self.family) {
            (true, _) => ["", "Backspace", "", "Enter", "Esc"],
            (false, Family::Xbox) => ["Y", "X", "LS", "Menu", "B"],
            (false, Family::PlayStation) => ["Triangle", "Square", "L3", "Options", "Circle"],
        };
        let mut rows = vec![(format!("{}|{}", gfx::escape(&before), gfx::escape(&after)), String::new())];
        rows.extend(KEY_ROWS.map(|_| (" ".to_owned(), String::new())));
        let state = if entry.has_capitals() { "on" } else { "off" };
        rows.extend([
            ("Space".to_owned(), space.to_owned()),
            ("Delete".to_owned(), delete.to_owned()),
            (format!("Capitals: {state}"), capitals.to_owned()),
            ("Done".to_owned(), accept.to_owned()),
            ("Cancel".to_owned(), cancel.to_owned()),
        ]);
        let text = |text: String| CString::new(text.replace('\0', "")).unwrap();
        let mut texts = vec![text(entry.title().to_owned())];
        for (row, (label, note)) in self.rows.iter_mut().zip(rows) {
            let (label, note) = (text(label), text(note));
            *row = Row { kind: NOTED, label: label.as_ptr(), note: note.as_ptr(), ..*row };
            texts.extend([label, note]);
        }
        page().write(Page { rows: self.rows.as_ptr(), count: ROWS as u32, reserved: 0, title: texts[0].as_ptr() });
        self.texts.push_back(texts);
        if self.texts.len() > 8 {
            self.texts.pop_front();
        }
        go_to(PAGE, self.entry.selected().map_or(TEXT_ROW, |(row, _)| row) as i32);
        *menu_variable::<u32>(menu::ROWS_CHANGED) += 1;
    }
}

// ---- The keyboard ----

/// A key went down in the game's window.
pub unsafe fn type_key(window: HWND, key: WPARAM, details: LPARAM) {
    let inputs = match key as VIRTUAL_KEY {
        VK_RETURN => vec![Input::Accept],
        VK_ESCAPE => vec![Input::Cancel],
        VK_BACK => vec![Input::Delete],
        VK_DELETE => vec![Input::DeleteNext],
        VK_LEFT => vec![Input::CaretLeft],
        VK_RIGHT => vec![Input::CaretRight],
        VK_HOME => vec![Input::Start],
        VK_END => vec![Input::End],
        key => {
            let text =
                if key == VK_V && GetKeyState(VK_CONTROL.into()) < 0 { clipboard(window) } else { typed(key, details) };
            text.chars().take_while(|c| !matches!(c, '\r' | '\n')).map(Input::Character).collect()
        }
    };
    if let Some(open) = SESSION.lock().unwrap().as_mut() {
        for input in inputs {
            open.outcome = open.outcome.or(open.entry.type_in(input));
            open.changed = true;
        }
    }
}

/// The characters a key stands for in the player's layout.
unsafe fn typed(key: VIRTUAL_KEY, details: LPARAM) -> String {
    let mut keys = [0; 256];
    let mut text = [0; 8];
    let scan = details as u32 >> 16 & 0xff;
    GetKeyboardState(keys.as_mut_ptr());
    let size = ToUnicode(key.into(), scan, keys.as_ptr(), text.as_mut_ptr(), text.len() as i32, 0);
    String::from_utf16_lossy(&text[..size.max(0) as usize])
}

unsafe fn clipboard(window: HWND) -> String {
    const UNICODE_TEXT: u32 = 13;
    if OpenClipboard(window) == 0 {
        return String::new();
    }
    let data = GetClipboardData(UNICODE_TEXT);
    let text = if data.is_null() { std::ptr::null() } else { GlobalLock(data).cast::<u16>() };
    let copied = wide(text);
    if !text.is_null() {
        GlobalUnlock(data);
    }
    CloseClipboard();
    copied
}

// ---- The keys on the page ----

/// Counts changes of the page.
static REVISION: AtomicU32 = AtomicU32::new(0);

struct Keys {
    movie: Movie,
    /// Holds the rest.
    sprite: Value,
    /// Graphics of the mark behind the selected key.
    mark: Value,
    fields: Vec<Value>,
    revision: u32,
    shown: bool,
}

impl Keys {
    unsafe fn new(movie: Movie) -> Option<Self> {
        let sprite = movie.create(c"flash.display.Sprite")?;
        let shape = movie.create(c"flash.display.Shape")?;
        let mark = movie.member(&shape, c"graphics")?;
        movie.add(&sprite, &shape);
        let fields: Option<Vec<_>> = (0..KEY_ROWS.len() * COLUMNS).map(|_| movie.text_field(&sprite)).collect();
        movie.add_to_root(&sprite);
        Some(Self { movie, sprite, mark, fields: fields?, revision: 0, shown: false })
    }

    unsafe fn show(&mut self, visible: bool) {
        if self.shown != visible {
            self.shown = visible;
            self.movie.show(&mut self.sprite, visible);
        }
    }

    unsafe fn write(&mut self, entry: &Entry) {
        let (left, width) = (gfx::measure(draw::LEFT), gfx::measure(draw::WIDTH));
        let (top, height) = (gfx::measure(draw::FIRST_ROW), gfx::measure(draw::ROW_HEIGHT));
        let scale = gfx::measure(draw::SCALE);
        let (first, count) = (*menu_variable::<i32>(menu::SCROLL), *menu_variable::<i32>(menu::VISIBLE_ROWS));
        let margin = 18.0 * scale;
        let key_width = (width - 2.0 * margin) / COLUMNS as f64;
        let place = |row: usize, column: usize| {
            let x = left + margin + key_width * column as f64;
            [x, top + height * (row as i32 - first) as f64, key_width, height]
        };
        let on_screen = |row: usize| (first..first + count).contains(&(row as i32));

        self.movie.call(&self.mark, c"clear", &[]);
        let selected = entry.selected().filter(|(row, _)| KEY_ROWS.contains(row) && on_screen(*row));
        if let Some((row, column)) = selected {
            const ACCENT: u64 = 0;
            let [x, y, width, height] = place(row, column);
            let gap = 4.0 * scale;
            self.movie.call(&self.mark, c"beginFill", &[gfx::color(ACCENT).into(), 1.0]);
            let corner = 14.0 * scale;
            let area = [x + gap, y + gap, width - 2.0 * gap, height - 2.0 * gap, corner, corner];
            self.movie.call(&self.mark, c"drawRoundRect", &area);
            self.movie.call(&self.mark, c"endFill", &[]);
        }
        const TEXT_COLOR: u64 = 22;
        let style = Style { align: c"center", size: 34.0, color: gfx::color(TEXT_COLOR) };
        for (index, field) in self.fields.iter_mut().enumerate() {
            let (row, column) = (KEY_ROWS.start + index / COLUMNS, index % COLUMNS);
            let text = if on_screen(row) { entry.key(row, column).to_string() } else { String::new() };
            self.movie.write(field, &text, &style, place(row, column));
        }
    }
}

static KEYS: Mutex<Option<Keys>> = Mutex::new(None);

/// Called in place of the menu's own drawing.
pub unsafe extern "sysv64" fn draw_menu(view: usize) {
    menu_fn!(menu::HUD_DRAW, fn(usize))(view);
    let mut keys = KEYS.lock().unwrap();
    let entry = SESSION.lock().unwrap().as_ref().map(|open| open.entry.clone());
    if keys.is_none() && entry.is_none() {
        return;
    }
    let in_control = |offset: usize| (CONTROL_BASE as usize + offset) as *const u64;
    let movie = Movie(pointer(pointer(view + 192) + 24));
    if movie.0 == 0
        || *in_control(control::DRAWING) != control::DRAWING_MARK
        || *in_control(control::VIEW) != view as u64
    {
        return;
    }
    if keys.as_ref().is_some_and(|keys| keys.movie != movie) {
        *keys = None;
    }
    let on_page = *menu_variable::<i32>(menu::PAGE) == PAGE && *menu_variable::<u32>(menu::OPEN) != 0;
    let Some(entry) = entry.filter(|_| on_page) else {
        if let Some(keys) = keys.as_mut() {
            keys.show(false);
        }
        return;
    };
    if keys.is_none() {
        *keys = Keys::new(movie);
    }
    let Some(keys) = keys.as_mut() else { return };
    // The menu may have drawn over the keys.
    movie.add_to_root(&keys.sprite);
    keys.show(true);
    let revision = REVISION.load(Ordering::Relaxed);
    if keys.revision != revision {
        keys.revision = revision;
        keys.write(&entry);
    }
}
