//! Drawing into the game's HUD movie, with the functions the menu draws itself with.

use super::{menu_fn, menu_variable};
use crate::addresses::menu::draw;
use crate::addresses::{CONTROL_BASE, control};
use std::ffi::{CStr, CString, c_char};

/// A value of the movie: a number, a text, or an object.
#[repr(C, align(16))]
#[derive(Clone)]
pub struct Value([u8; 48]);

const BOOLEAN: u32 = 2;
const NUMBER: u32 = 5;

impl Value {
    unsafe fn empty() -> Self {
        let mut value = Self([0; 48]);
        value.0[..32].copy_from_slice(&*menu_variable::<[u8; 32]>(draw::EMPTY));
        value
    }

    fn number(number: f64) -> Self {
        let mut value = Self([0; 48]);
        value.0[..16].fill(0xff);
        value.0[24..28].copy_from_slice(&NUMBER.to_le_bytes());
        value.0[32..40].copy_from_slice(&number.to_le_bytes());
        value
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Movie(pub usize);

/// Text in the menu's font.
pub struct Style {
    pub align: &'static CStr,
    pub size: f64,
    pub color: u32,
}

impl Movie {
    unsafe fn set(self, object: &mut Value, name: &CStr, kind: u32, value: u64) {
        type Set = unsafe extern "sysv64" fn(usize, *mut Value, *const c_char, u64, u64) -> i32;
        let set: Set = menu_fn!(draw::SET, fn(usize, *mut Value, *const c_char, u64, u64) -> i32);
        set(self.0, object, name.as_ptr(), kind.into(), value);
    }

    pub unsafe fn show(self, object: &mut Value, visible: bool) {
        self.set(object, c"visible", BOOLEAN, visible.into());
    }

    unsafe fn invoke(self, object: *const Value, method: &CStr, arguments: &[Value]) {
        let call = menu_fn!(draw::CALL, fn(usize, *const Value, *const c_char, *const Value, u64) -> i32);
        call(self.0, object, method.as_ptr(), arguments.as_ptr(), arguments.len() as u64);
    }

    pub unsafe fn call(self, object: &Value, method: &CStr, numbers: &[f64]) {
        self.invoke(object, method, &numbers.iter().map(|&n| Value::number(n)).collect::<Vec<_>>());
    }

    /// Adds an object, or puts it above the others if it is there already.
    pub unsafe fn add(self, parent: &Value, child: &Value) {
        self.invoke(parent, c"addChild", std::slice::from_ref(child));
    }

    /// The same for the root the menu draws in.
    pub unsafe fn add_to_root(self, child: &Value) {
        self.add(&*((CONTROL_BASE as usize + control::ROOT) as *const Value), child);
    }

    pub unsafe fn create(self, class: &CStr) -> Option<Value> {
        type Create = unsafe extern "sysv64" fn(usize, *mut Value, *const c_char, u64, u64, u64) -> u8;
        let create: Create = std::mem::transmute(menu_variable::<u32>(draw::CREATE_OBJECT).read_unaligned() as usize);
        let mut value = Value::empty();
        (create(self.0, &mut value, class.as_ptr(), 0, 0, 0) != 0).then_some(value)
    }

    pub unsafe fn member(self, object: &Value, name: &CStr) -> Option<Value> {
        let mut value = Value::empty();
        let get = menu_fn!(draw::GET, fn(usize, *const Value, *const c_char, *mut Value) -> i32);
        (get(self.0, object, name.as_ptr(), &mut value) != 0).then_some(value)
    }

    pub unsafe fn text_field(self, parent: &Value) -> Option<Value> {
        let mut value = Value::empty();
        let scratch = CONTROL_BASE as usize + control::SCRATCH;
        let make = menu_fn!(draw::TEXT_FIELD, fn(usize, *const Value, *mut Value, usize) -> i32);
        let made = make(self.0, parent, &mut value, scratch) != 0;
        made.then(|| {
            self.show(&mut value, true);
            value
        })
    }

    /// Writes `text` into a field that spans `width` and is centred in `height`.
    pub unsafe fn write(self, field: &mut Value, text: &str, style: &Style, [x, y, width, height]: [f64; 4]) {
        let text = CString::new(escape(text)).unwrap_or_default();
        let color = CString::new(format!("#{:06X}", style.color)).unwrap();
        let font_size = menu_fn!(draw::FONT_SIZE, fn(f64) -> u32)(style.size);
        let theme = menu_fn!(draw::THEME, fn() -> *const u32)();
        let font = *theme.add(4);
        let mut html = [0; 512];
        let end = html.as_mut_ptr().add(html.len());
        type Format = unsafe extern "sysv64" fn(
            *mut c_char,
            *mut c_char,
            *const c_char,
            u32,
            u32,
            *const c_char,
            *const c_char,
        ) -> *mut c_char;
        let format: Format = menu_fn!(
            draw::FORMAT_TEXT,
            fn(*mut c_char, *mut c_char, *const c_char, u32, u32, *const c_char, *const c_char) -> *mut c_char
        );
        format(html.as_mut_ptr(), end, style.align.as_ptr(), font, font_size, color.as_ptr(), text.as_ptr());
        let place = menu_fn!(draw::PLACE_TEXT, fn(usize, *mut Value, *const c_char, f64, f64, f64, f64));
        place(self.0, field, html.as_ptr(), x, width, y, height);
    }
}

/// Texts are HTML to the movie.
pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// A colour of the menu's theme.
pub unsafe fn color(index: u64) -> u32 {
    menu_fn!(draw::COLOR, fn(u64) -> u32)(index)
}

pub unsafe fn measure(variable: u32) -> f64 {
    *menu_variable::<f64>(variable)
}
