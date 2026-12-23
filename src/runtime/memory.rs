//! Access to memory the port does not own.

use std::ffi::c_void;
use std::ops::Range;
use windows_sys::Win32::System::Diagnostics::Debug::{FlushInstructionCache, ReadProcessMemory};
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// Windows hands out address space in steps of this size.
const GRANULE: usize = 0x1_0000;
/// Nothing is ever mapped below.
const LOWEST: usize = 0x1_0000;

pub fn region(address: usize) -> Option<MEMORY_BASIC_INFORMATION> {
    let mut info = MEMORY_BASIC_INFORMATION::default();
    let size = unsafe { VirtualQuery(address as *const c_void, &mut info, size_of_val(&info)) };
    (size != 0).then_some(info)
}

/// How many bytes from `address` on, up to `size`, are in regions that `accept` takes.
fn covered(address: usize, size: usize, accept: impl Fn(&MEMORY_BASIC_INFORMATION) -> bool) -> usize {
    let mut done = 0;
    while done < size {
        match region(address + done).filter(&accept) {
            Some(info) => done = info.BaseAddress as usize + info.RegionSize - address,
            None => break,
        }
    }
    done.min(size)
}

fn is_readable(info: &MEMORY_BASIC_INFORMATION) -> bool {
    info.State == MEM_COMMIT && info.Protect & (PAGE_NOACCESS | PAGE_GUARD) == 0
}

fn is_writable(info: &MEMORY_BASIC_INFORMATION) -> bool {
    const WRITE: u32 = PAGE_READWRITE | PAGE_WRITECOPY | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY;
    is_readable(info) && info.Protect & WRITE != 0
}

pub fn readable_bytes(address: usize, size: usize) -> usize {
    covered(address, size, is_readable)
}

pub fn readable(address: usize, size: usize) -> bool {
    address >= LOWEST && address.checked_add(size).is_some() && readable_bytes(address, size) == size
}

pub fn writable(address: usize, size: usize) -> bool {
    address >= LOWEST && address.checked_add(size).is_some() && covered(address, size, is_writable) == size
}

/// Follows a pointer that may be stale. Zero when there is nothing to read.
pub fn pointer(address: usize) -> usize {
    if readable(address, 8) { unsafe { (address as *const usize).read_unaligned() } } else { 0 }
}

/// Reads memory that another thread may unmap at the same time.
pub fn copy(address: usize, out: &mut [u8]) -> bool {
    let mut read = 0;
    let (from, to) = (address as *const c_void, out.as_mut_ptr().cast());
    unsafe { ReadProcessMemory(GetCurrentProcess(), from, to, out.len(), &mut read) != 0 && read == out.len() }
}

/// Every committed region at the start of an allocation. A mapped image shows up here with its header.
pub fn allocations() -> impl Iterator<Item = usize> {
    let mut next = LOWEST;
    std::iter::from_fn(move || {
        loop {
            let info = region(next)?;
            next = info.BaseAddress as usize + info.RegionSize;
            if is_readable(&info) && info.BaseAddress == info.AllocationBase {
                return Some(info.BaseAddress as usize);
            }
        }
    })
}

/// Memory of its own, at `address` or anywhere for `None`. Zeroed.
pub fn reserve(address: Option<usize>, size: usize, protection: PAGE_PROTECTION_FLAGS) -> Option<usize> {
    let at = address.unwrap_or(0) as *const c_void;
    let got = unsafe { VirtualAlloc(at, size, MEM_RESERVE | MEM_COMMIT, protection) };
    (!got.is_null()).then_some(got as usize)
}

/// Executable memory somewhere in `range`.
pub fn reserve_code_in(range: Range<usize>, size: usize) -> Option<usize> {
    let mut next = range.start;
    while next < range.end {
        let info = region(next)?;
        let end = info.BaseAddress as usize + info.RegionSize;
        let start = next.next_multiple_of(GRANULE);
        if info.State == MEM_FREE
            && start + size <= end.min(range.end)
            && let Some(at) = reserve(Some(start), size, PAGE_EXECUTE_READWRITE)
        {
            return Some(at);
        }
        next = end;
    }
    None
}

/// Overwrites code or a constant of a loaded module.
pub fn patch(address: usize, bytes: &[u8]) -> bool {
    let at = address as *mut u8;
    let mut old = 0;
    unsafe {
        if VirtualProtect(at.cast(), bytes.len(), PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            return false;
        }
        at.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
        VirtualProtect(at.cast(), bytes.len(), old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), at.cast(), bytes.len());
    }
    true
}
