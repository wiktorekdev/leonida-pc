//! Tells in the log where the menu crashed, or what hangs. The emulator still handles the fault itself.

use super::log::log;
use super::{GAME, memory};
use crate::addresses::{CAVE_BASE, CAVE_LIMIT, MENU_BASE, low};
use crate::menu::image::u32_at;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::Duration;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Diagnostics::Debug::*;
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::Threading::*;

/// Threads that run the menu's code now. Emulators raise faults all the time on purpose, on threads that hold locks,
/// so the handler has to tell at once and without a thread local whether one is ours.
static INSIDE: [AtomicU32; 64] = [const { AtomicU32::new(0) }; 64];

pub struct Inside(Option<&'static AtomicU32>);

pub fn enter_menu() -> Inside {
    let thread = unsafe { GetCurrentThreadId() };
    let free = |slot: &&AtomicU32| slot.compare_exchange(0, thread, Ordering::Relaxed, Ordering::Relaxed).is_ok();
    Inside(INSIDE.iter().find(free))
}

impl Drop for Inside {
    fn drop(&mut self) {
        if let Some(slot) = self.0 {
            slot.store(0, Ordering::Relaxed);
        }
    }
}

/// Address and size of this DLL.
static MODULE: OnceLock<(usize, usize)> = OnceLock::new();

/// Frames the menu has run.
pub static FRAMES: AtomicU64 = AtomicU64::new(0);

pub fn start(module: usize) {
    let header = unsafe { std::slice::from_raw_parts(module as *const u8, 0x400) };
    let size = u32_at(header, u32_at(header, 60) as usize + 80) as usize;
    let _ = MODULE.set((module, size));
    // Last, after the handlers of the emulator.
    unsafe { AddVectoredExceptionHandler(0, Some(on_fault)) };
    std::thread::spawn(watch);
}

#[derive(Clone, Copy, PartialEq)]
enum Owner {
    Ours,
    Title,
    Unknown,
}

fn owner(address: usize) -> (Owner, String) {
    let (module, module_size) = MODULE.get().copied().unwrap_or_default();
    let mut areas = vec![("dll", module, module_size), ("cave", CAVE_BASE as usize, CAVE_LIMIT)];
    if let Some(game) = GAME.get() {
        areas.push(("menu", MENU_BASE as usize, game.menu_end - MENU_BASE as usize));
        areas.push(("low", game.low, low::SIZE));
        areas.push(("game", game.title, 0xb06_d000));
    }
    match areas.into_iter().find(|(_, start, size)| address.wrapping_sub(*start) < *size) {
        Some((name, start, _)) => {
            (if name == "game" { Owner::Title } else { Owner::Ours }, format!("{name}+{:x}", address - start))
        }
        None => (Owner::Unknown, format!("{address:x}")),
    }
}

/// Return addresses into the port or the menu, as far as they can be told from the stack's contents.
fn callers(context: &CONTEXT) -> String {
    let mut found = String::new();
    for i in 0..1024 {
        let at = context.Rsp as usize + 8 * i;
        if found.len() > 400 || !memory::readable(at, 8) {
            break;
        }
        if let (Owner::Ours, name) = owner(unsafe { *(at as *const usize) }) {
            found += " ";
            found += &name;
        }
    }
    found
}

unsafe extern "system" fn on_fault(fault: *mut EXCEPTION_POINTERS) -> i32 {
    static REPORTS: AtomicU32 = AtomicU32::new(0);
    let thread = GetCurrentThreadId();
    if INSIDE.iter().any(|slot| slot.load(Ordering::Relaxed) == thread) {
        let (record, context) = (&*(*fault).ExceptionRecord, &*(*fault).ContextRecord);
        let fatal = matches!(
            record.ExceptionCode,
            EXCEPTION_ACCESS_VIOLATION
                | EXCEPTION_ILLEGAL_INSTRUCTION
                | EXCEPTION_PRIV_INSTRUCTION
                | EXCEPTION_INT_DIVIDE_BY_ZERO
                | EXCEPTION_STACK_OVERFLOW
        );
        let (owner, place) = owner(context.Rip as usize);
        if fatal && REPORTS.fetch_add(1, Ordering::Relaxed) < 20 {
            let callers = callers(context);
            if owner == Owner::Ours || !callers.is_empty() {
                let c = context;
                log!(
                    "CRASH {:x} at {place}, address {:x}; rax {:x} rbx {:x} rcx {:x} rdx {:x} rsi {:x} rdi {:x} r8 {:x} \
                     r9 {:x};{callers}",
                    record.ExceptionCode,
                    record.ExceptionInformation[1],
                    c.Rax,
                    c.Rbx,
                    c.Rcx,
                    c.Rdx,
                    c.Rsi,
                    c.Rdi,
                    c.R8,
                    c.R9,
                );
            }
        }
    }
    EXCEPTION_CONTINUE_SEARCH
}

/// Watches the script thread, and reports every thread once when it stops.
fn watch() {
    /// A few seconds of play. Loading screens stop the scripts too.
    const SETTLED: u64 = 900;
    let (mut last, mut reported) = (0, 0);
    loop {
        std::thread::sleep(Duration::from_secs(4));
        let now = FRAMES.load(Ordering::Relaxed);
        if now > SETTLED && now == last && now != reported {
            log!("the game's scripts have stopped for 4 s");
            unsafe { log_threads() };
            reported = now;
        }
        last = now;
    }
}

unsafe fn log_threads() {
    let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
    if snapshot == INVALID_HANDLE_VALUE {
        return;
    }
    let mut entry = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
    let mut more = Thread32First(snapshot, &mut entry);
    while more != 0 {
        if entry.th32OwnerProcessID == GetCurrentProcessId() && entry.th32ThreadID != GetCurrentThreadId() {
            log_thread(entry.th32ThreadID);
        }
        more = Thread32Next(snapshot, &mut entry);
    }
    CloseHandle(snapshot);
}

unsafe fn log_thread(id: u32) {
    let thread = OpenThread(THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION, 0, id);
    if thread.is_null() {
        return;
    }
    // The thread may hold the heap's lock, so nothing may allocate until it runs again.
    let mut context = Aligned(CONTEXT::default());
    context.0.ContextFlags = CONTEXT_CONTROL_AMD64 | CONTEXT_INTEGER_AMD64;
    let known = SuspendThread(thread) != u32::MAX && GetThreadContext(thread, &mut context.0) != 0;
    ResumeThread(thread);
    CloseHandle(thread);
    if known {
        let ((owner, place), callers) = (owner(context.0.Rip as usize), callers(&context.0));
        if owner != Owner::Unknown || !callers.is_empty() {
            log!("  thread {id} at {place};{callers}");
        }
    }
}

/// Windows refuses a context that is not aligned.
#[repr(C, align(16))]
struct Aligned(CONTEXT);
