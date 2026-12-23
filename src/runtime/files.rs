//! The mailbox of the console's helper: the menu writes a request into one of three boxes, and waits until the
//! number in it is repeated back.

use super::log::{self, log};
use super::{Game, game, memory};
use crate::addresses::{MENU_BASE, menu};
use crate::menu::data::{self, Refused};
use crate::saves::{Service, Store};
use std::ops::Range;
use std::sync::atomic::{AtomicU32, Ordering, fence};
use std::time::Duration;

const FILES: usize = 0xfc50;
const RANGE: usize = 0xfc78;
const PAGES: usize = 0xfca0;
pub const MAILBOX_SIZE: usize = 0x1_0000;

const REFUSED: i32 = -22;
/// Header of the menu's arena, which no request may overwrite.
const ARENA_HEADER: usize = 0x40;

/// A box whose request number is `request`, answered through `answer`. The menu writes an odd number first.
trait Request: Copy {
    const MAGIC: [u8; 4];
    fn numbers(&self) -> (u32, u32);
}

#[repr(C)]
#[derive(Clone, Copy)]
struct FileRequest {
    magic: [u8; 4],
    operation: u32,
    number: u32,
    answered: u32,
    buffer: usize,
    capacity: u32,
    length: u32,
    status: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RangeRequest {
    magic: [u8; 4],
    operation: u32,
    number: u32,
    answered: u32,
    buffer: usize,
    length: u32,
    actual: u32,
    status: i32,
    source: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PageRequest {
    magic: [u8; 4],
    number: u32,
    answered: u32,
    file: u32,
    buffer: usize,
    count: u32,
    status: i32,
    pages: [u32; 16],
    slots: [u16; 16],
}

const _: () = assert!(size_of::<RangeRequest>() == 0x28 && size_of::<PageRequest>() == 0x80);

impl Request for FileRequest {
    const MAGIC: [u8; 4] = *b"HOF1";
    fn numbers(&self) -> (u32, u32) {
        (self.number, self.answered)
    }
}

impl Request for RangeRequest {
    const MAGIC: [u8; 4] = *b"HAN1";
    fn numbers(&self) -> (u32, u32) {
        (self.number, self.answered)
    }
}

impl Request for PageRequest {
    const MAGIC: [u8; 4] = *b"HDT1";
    fn numbers(&self) -> (u32, u32) {
        (self.number, self.answered)
    }
}

/// Reads a box if it holds a complete request that waits for an answer.
unsafe fn waiting<T: Request>(at: *mut T) -> Option<T> {
    let request = at.read_volatile();
    let (number, answered) = request.numbers();
    if !number.is_multiple_of(2) || number == answered {
        return None;
    }
    fence(Ordering::Acquire);
    (at.read_volatile().numbers().0 == number).then_some(request)
}

unsafe fn finish(answered: *mut u32, number: u32) {
    AtomicU32::from_ptr(answered).store(number, Ordering::Release);
}

/// Prepares the boxes. The menu checks for their names.
pub unsafe fn prepare(mailbox: usize) {
    ((mailbox + FILES) as *mut [u8; 4]).write(FileRequest::MAGIC);
    ((mailbox + RANGE) as *mut [u8; 4]).write(RangeRequest::MAGIC);
    ((mailbox + PAGES) as *mut [u8; 4]).write(PageRequest::MAGIC);
}

/// Answers requests for as long as the game runs.
pub fn serve(store: Store) {
    let game = game();
    let mut service = Service::new(store, log::write);
    loop {
        unsafe {
            serve_range(game);
            serve_pages(game);
            serve_files(game, &mut service);
        }
        service.tick();
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The part of the menu's memory that data may be written to, if all of `at..at + size` lies in it.
unsafe fn destination(game: &Game, at: usize, size: usize) -> Option<&'static mut [u8]> {
    let data: Range<usize> = MENU_BASE as usize + menu::DATA..game.menu_end;
    let arena = game.arena.start + ARENA_HEADER..game.arena.end;
    let end = at.checked_add(size)?;
    let inside = [data, arena].iter().any(|area| area.start <= at && end <= area.end);
    inside.then(|| std::slice::from_raw_parts_mut(at as *mut u8, size))
}

unsafe fn serve_range(game: &Game) {
    let at = (game.mailbox + RANGE) as *mut RangeRequest;
    let Some(request) = waiting(at) else { return };
    let answer = destination(game, request.buffer, request.length as usize).ok_or(Refused).and_then(|buffer| {
        match request.operation {
            3 => data::read(game.files, request.source, buffer),
            4 if request.source == 0 => data::clip_names(game.files[0], buffer).map(|()| buffer.len()),
            _ => Err(Refused),
        }
    });
    if answer.is_err() {
        log!("data: request {} for {} bytes at {:#x} refused", request.operation, request.length, request.source);
    }
    (*at).actual = answer.as_ref().map_or(0, |size| *size as u32);
    (*at).status = if answer.is_ok() { 0 } else { REFUSED };
    finish(&raw mut (*at).answered, request.number);
}

unsafe fn serve_pages(game: &Game) {
    let at = (game.mailbox + PAGES) as *mut PageRequest;
    let Some(request) = waiting(at) else { return };
    let copy = |page: u32, slot: u16| {
        let to = request.buffer.checked_add(slot as usize * data::PAGE).ok_or(Refused)?;
        let out = destination(game, to, data::PAGE).ok_or(Refused)?;
        data::read_page(game.files, request.file, page, out.try_into().map_err(|_| Refused)?)
    };
    let count = request.count as usize;
    let good =
        count <= 16 && request.pages[..count].iter().zip(request.slots).all(|(&page, slot)| copy(page, slot).is_ok());
    if !good {
        log!("data: request for {count} pages of file {} refused", request.file);
    }
    (*at).status = if good { 0 } else { REFUSED };
    finish(&raw mut (*at).answered, request.number);
}

unsafe fn serve_files(game: &Game, service: &mut Service) {
    let at = (game.mailbox + FILES) as *mut FileRequest;
    let Some(request) = waiting(at) else { return };
    let size = request.capacity as usize;
    let answer = if memory::writable(request.buffer, size) {
        let buffer = std::slice::from_raw_parts_mut(request.buffer as *mut u8, size);
        service.handle(request.operation, buffer, request.length as usize).map_err(|error| error.0)
    } else {
        Err(REFUSED)
    };
    if answer == Err(REFUSED) {
        log!("files: operation {} with {size} bytes refused", request.operation);
    }
    (*at).length = answer.map_or(0, |length| length as u32);
    (*at).status = answer.err().unwrap_or(0);
    finish(&raw mut (*at).answered, request.number);
}
