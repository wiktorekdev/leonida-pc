//! The console's system calls the menu imports: the clock and its files under `/data/leonida`.

use crate::saves::Store;
use std::ffi::{CStr, c_char};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};

/// Error codes of the console's kernel.
const fn error(errno: u32) -> i32 {
    (0x8002_0000 | errno) as i32
}
const NOT_FOUND: i32 = error(2);
const BAD_FILE: i32 = error(9);
const EXISTS: i32 = error(17);
const INVALID: i32 = error(22);

static STORE: OnceLock<Store> = OnceLock::new();
static FILES: Mutex<Vec<Option<File>>> = Mutex::new(Vec::new());

pub fn set_store(store: Store) {
    let _ = STORE.set(store);
}

/// The table the menu expects: open, write, close, mkdir, rename, lseek, read.
pub fn file_calls() -> [usize; 7] {
    [
        open as *const () as usize,
        write as *const () as usize,
        close as *const () as usize,
        mkdir as *const () as usize,
        rename as *const () as usize,
        lseek as *const () as usize,
        read as *const () as usize,
    ]
}

unsafe fn path(name: *const c_char) -> std::path::PathBuf {
    STORE.get().expect("set before the menu runs").console_path(&CStr::from_ptr(name).to_string_lossy())
}

/// Runs `action` on an open file, if there is one.
fn with_file<T>(number: i32, action: impl FnOnce(&mut File) -> std::io::Result<T>) -> Option<std::io::Result<T>> {
    let mut files = FILES.lock().unwrap();
    usize::try_from(number).ok().and_then(|n| files.get_mut(n)).and_then(Option::as_mut).map(action)
}

pub unsafe extern "sysv64" fn gettimeofday(time: *mut [i64; 2]) -> i32 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    *time = [now.as_secs() as i64, now.subsec_micros().into()];
    0
}

pub unsafe extern "sysv64" fn utc_to_local(utc: i64, local: *mut i64, zone: *mut i64, daylight: *mut i32) -> i32 {
    let mut info = TIME_ZONE_INFORMATION::default();
    let extra = match GetTimeZoneInformation(&mut info) {
        1 => info.StandardBias,
        2 => info.DaylightBias,
        _ => 0,
    };
    let offset = -60 * i64::from(info.Bias + extra);
    if !local.is_null() {
        *local = utc + offset;
    }
    if !zone.is_null() {
        *zone = offset;
    }
    if !daylight.is_null() {
        *daylight = 0;
    }
    0
}

unsafe extern "sysv64" fn open(name: *const c_char, flags: i32, _mode: i32) -> i32 {
    const APPEND: i32 = 0x8;
    const CREATE: i32 = 0x200;
    const TRUNCATE: i32 = 0x400;
    const EXCLUSIVE: i32 = 0x800;
    let access = flags & 3;
    let writes = access != 0;
    let opened = OpenOptions::new()
        .read(access != 1)
        .write(writes)
        .append(writes && flags & APPEND != 0)
        .create(writes && flags & CREATE != 0)
        .create_new(writes && flags & (CREATE | EXCLUSIVE) == CREATE | EXCLUSIVE)
        .truncate(writes && flags & TRUNCATE != 0 && flags & APPEND == 0)
        .open(path(name));
    let Ok(file) = opened else { return NOT_FOUND };
    let mut files = FILES.lock().unwrap();
    let number = files.iter().position(Option::is_none).unwrap_or_else(|| {
        files.push(None);
        files.len() - 1
    });
    files[number] = Some(file);
    number as i32
}

unsafe extern "sysv64" fn write(number: i32, data: *const u8, size: u64) -> i64 {
    let data = std::slice::from_raw_parts(data, size as usize);
    match with_file(number, |file| file.write_all(data)) {
        Some(Ok(())) => size as i64,
        _ => BAD_FILE.into(),
    }
}

unsafe extern "sysv64" fn read(number: i32, data: *mut u8, size: u64) -> i64 {
    let data = std::slice::from_raw_parts_mut(data, size as usize);
    match with_file(number, |file| file.read(data)) {
        Some(Ok(size)) => size as i64,
        _ => BAD_FILE.into(),
    }
}

unsafe extern "sysv64" fn lseek(number: i32, offset: i64, origin: i32) -> i64 {
    let to = match origin {
        0 => SeekFrom::Start(offset as u64),
        1 => SeekFrom::Current(offset),
        2 => SeekFrom::End(offset),
        _ => return INVALID.into(),
    };
    match with_file(number, |file| file.seek(to)) {
        Some(Ok(position)) => position as i64,
        Some(Err(_)) => INVALID.into(),
        None => BAD_FILE.into(),
    }
}

unsafe extern "sysv64" fn close(number: i32) -> i32 {
    let mut files = FILES.lock().unwrap();
    match usize::try_from(number).ok().and_then(|n| files.get_mut(n)).and_then(Option::take) {
        Some(_) => 0,
        None => BAD_FILE,
    }
}

unsafe extern "sysv64" fn mkdir(name: *const c_char, _mode: i32) -> i32 {
    // The menu creates its folders at every start.
    if fs::create_dir(path(name)).is_ok() { 0 } else { EXISTS }
}

unsafe extern "sysv64" fn rename(from: *const c_char, to: *const c_char) -> i32 {
    if fs::rename(path(from), path(to)).is_ok() { 0 } else { NOT_FOUND }
}
