//! Game structures the menu walks by itself, in the layout it knows from the console. The entries stay in place and
//! only the headers are copied, so the menu follows arrays that move.

use super::{Game, memory};
use crate::addresses::{low, ps5, title};

/// Looking up a page's protection is slow under Wine. What was fine stays trusted for this many frames.
const TRUSTED: u64 = 64;

#[derive(Default)]
struct Checked {
    address: usize,
    frame: u64,
}

impl Checked {
    fn readable(&mut self, address: usize, size: usize, frame: u64) -> bool {
        if address != 0 && self.address == address && frame - self.frame < TRUSTED {
            return true;
        }
        let good = memory::readable(address, size);
        *self = Self { address: if good { address } else { 0 }, frame };
        good
    }
}

/// Xbox has a list of free entries in front of the flags.
#[repr(C)]
#[derive(Clone, Copy)]
struct TitlePool {
    entries: usize,
    stride: u32,
    capacity: u32,
    count: u32,
    reserved: [u32; 3],
    free: usize,
    flags: usize,
    required: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
struct MenuPool {
    entries: usize,
    stride: u32,
    capacity: u32,
    count: u32,
    reserved: [u32; 3],
    flags: usize,
    required: u32,
}

const _: () = assert!(std::mem::offset_of!(TitlePool, flags) == 0x28 && std::mem::offset_of!(MenuPool, flags) == 0x20);

#[derive(Default)]
struct Pool {
    /// What the menu gets a pointer to.
    view: Box<MenuPool>,
    header: Checked,
    entries: usize,
    reserved: usize,
    committed: usize,
    frame: u64,
}

impl Pool {
    /// Returns the address of the view, or zero when there is no such pool now.
    fn refresh(&mut self, pool: usize, frame: u64) -> usize {
        if !self.header.readable(pool, size_of::<TitlePool>(), frame) {
            return 0;
        }
        let pool = unsafe { (pool as *const TitlePool).read_unaligned() };
        let filled = pool.entries != 0 && pool.flags != 0 && pool.stride != 0 && pool.count <= pool.capacity;
        if !filled || !(1..=0x2_0000).contains(&pool.capacity) {
            return 0;
        }
        // Xbox reserves a larger array than it commits, and the menu walks every entry, free ones too. Show it only
        // whole, readable ones.
        let stride = pool.stride as usize;
        let rows = self.committed_bytes(&pool, frame) / stride;
        if rows == 0 || rows < pool.count as usize {
            return 0;
        }
        let view = MenuPool {
            entries: pool.entries,
            stride: pool.stride,
            capacity: pool.capacity.min(rows as u32),
            count: pool.count,
            reserved: [0; 3],
            flags: pool.flags,
            required: pool.required,
        };
        if *self.view != view {
            *self.view = view;
        }
        &raw const *self.view as usize
    }

    fn committed_bytes(&mut self, pool: &TitlePool, frame: u64) -> usize {
        let stride = pool.stride as usize;
        let reserved = stride * pool.capacity as usize;
        let same = self.entries == pool.entries && self.reserved == reserved;
        if !same || frame - self.frame >= TRUSTED || stride * pool.count as usize > self.committed {
            self.committed = memory::readable_bytes(pool.entries, reserved);
            (self.entries, self.reserved, self.frame) = (pool.entries, reserved, frame);
        }
        self.committed
    }
}

/// Rows, their count and the hash buckets of a lookup table.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Catalog {
    rows: usize,
    count: u32,
    reserved: u32,
    buckets: usize,
}

#[derive(Default)]
pub struct Views {
    frame: u64,
    pools: [Pool; title::POOLS.len()],
    worlds: [Pool; 32],
    catalog: [Checked; 3],
    waypoint: [Checked; 2],
}

impl Views {
    /// To be called before each frame of the menu.
    pub fn refresh(&mut self, game: &Game) {
        self.frame += 1;
        let frame = self.frame;
        unsafe {
            let slots = (game.low + low::POOLS as usize) as *mut usize;
            for (i, (pool, rva)) in self.pools.iter_mut().zip(title::POOLS).enumerate() {
                slots.add(i).write(pool.refresh(game.title_value(rva), frame));
            }
            let slots = (game.low + low::WORLDS as usize) as *mut usize;
            for (i, pool) in self.worlds.iter_mut().enumerate() {
                slots.add(i).write(pool.refresh(game.title_value(title::WORLD_POOLS + 8 * i as u32), frame));
            }
            ((game.low + low::CATALOG as usize) as *mut Catalog).write(self.catalog(game).unwrap_or_default());
            let slot = game.unmapped + ps5::unmapped_offset(ps5::WAYPOINT) as usize;
            (slot as *mut usize).write(self.waypoint(game).unwrap_or(0));
        }
    }

    /// 65FB0 selects the table, 3E24460 searches its 208-byte buckets.
    unsafe fn catalog(&mut self, game: &Game) -> Option<Catalog> {
        let [table, rows, buckets] = &mut self.catalog;
        let tables: usize = game.title_value(title::TABLES);
        if !table.readable(tables, 48, self.frame) {
            return None;
        }
        let found = ((tables + 16) as *const Catalog).read_unaligned();
        let sized = found.count.is_power_of_two() && found.count <= 0x1_0000;
        let good = sized
            && rows.readable(found.rows, 88, self.frame)
            && buckets.readable(found.buckets, 208 * found.count as usize, self.frame);
        good.then_some(found)
    }

    /// A marker that is gone has a flag set.
    unsafe fn waypoint(&mut self, game: &Game) -> Option<usize> {
        const REMOVED: usize = 0x14a;
        let [owner, marker] = &mut self.waypoint;
        let at: usize = game.title_value(title::WAYPOINT_OWNER);
        if !owner.readable(at, 16, self.frame) {
            return None;
        }
        let found = ((at + 8) as *const usize).read_unaligned();
        let good = found != 0
            && found.is_multiple_of(8)
            && marker.readable(found, REMOVED + 1, self.frame)
            && ((found + REMOVED) as *const u8).read() == 0;
        good.then_some(found)
    }
}
