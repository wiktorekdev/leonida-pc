//! Prepares the menu while the game starts, then connects the two.

use super::log::{self, log, tell_player};
use super::memory::{patch, reserve, reserve_code_in};
use super::{GAME, Game, adapters, console, files, game, hooks, hud, menu_variable, pads, report, tick, title};
use crate::addresses::{AUTHOR_SLOT, CAMERA_SLOT, CAVE_BASE, CONTROL_BASE, CONTROL_SIZE, MENU_BASE};
use crate::addresses::{control, low, menu, ps5, title as rva};
use crate::menu::image;
use crate::menu::package::{self, Package};
use crate::menu::port::{Place, Port, Value};
use crate::saves::Store;
use std::fs;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, PAGE_READWRITE};

/// What the menu would allocate from on the console.
const ARENA_SIZE: usize = 0x29_0000;
const BLOCK_SIZE: usize = 0x4000;

/// Everything from the DLL's start. Runs for as long as the game does.
pub fn run(module: usize) {
    report::start(module);
    run_in(&folder_of(module));
}

pub fn run_in(mods: &Path) {
    let home = mods.join("leonida");
    let _ = fs::create_dir_all(&home);
    log::start(&home);
    log!("Leonida PC {} in {}", env!("CARGO_PKG_VERSION"), std::env::current_exe().unwrap_or_default().display());

    let Some(package) = find_package(mods, &home) else {
        return tell_player(&format!(
            "The menu's file is missing. Put {} next to leonida.dll in\n{}\n\nThe game will run without the menu.",
            package::FILE_NAME,
            mods.display()
        ));
    };
    bring_old_files(mods, &home);
    let store = Store::new(home);

    std::thread::spawn(pads::watch_playstation);
    let base = title::wait();
    log!("the game is at {base:#x}");
    if let Err(reason) = unsafe { start(base, package, store) } {
        tell_player(&format!("The menu cannot start: {reason}.\n\nThe game will run without it."));
    }
}

fn folder_of(module: usize) -> PathBuf {
    let mut path = vec![0; 32768];
    let size = unsafe { GetModuleFileNameW(module as *mut _, path.as_mut_ptr(), path.len() as u32) };
    let path = PathBuf::from(std::ffi::OsString::from_wide(&path[..size as usize]));
    path.parent().map(Path::to_owned).unwrap_or_default()
}

/// The console loader's file, under any name.
fn find_package(mods: &Path, home: &Path) -> Option<&'static Package> {
    let files = [mods, home].into_iter().filter_map(|folder| fs::read_dir(folder).ok()).flatten().flatten();
    files
        .filter(|file| file.metadata().is_ok_and(|data| data.is_file() && data.len() == package::SIZE))
        .find_map(|file| Package::new(fs::read(file.path()).ok()?))
        .map(|package| &*Box::leak(Box::new(package)))
}

/// Settings of the port of v0.6 lay in another folder. Copies them once.
fn bring_old_files(mods: &Path, home: &Path) {
    fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)?.flatten() {
            let (from, to) = (entry.path(), to.join(entry.file_name()));
            if entry.file_type()?.is_dir() {
                copy(&from, &to)?;
            } else {
                fs::copy(from, to)?;
            }
        }
        Ok(())
    }
    let old = mods.join("leonida-v06").join("data").join("leonida");
    if old.is_dir() && !home.join("config").exists() {
        match copy(&old, home) {
            Ok(()) => log!("copied the settings of v0.6"),
            Err(error) => log!("the settings of v0.6 could not be copied: {error}"),
        }
    }
}

unsafe fn start(base: usize, package: &'static Package, store: Store) -> Result<(), String> {
    let value = |rva: u32| ((base + rva as usize) as *const usize).read_volatile();
    while value(rva::ACQUIRE_SLOT) != base + rva::ACQUIRE as usize || value(rva::HUD_OBJECT) == 0 {
        std::thread::sleep(Duration::from_millis(100));
    }
    log!("the game is ready");
    let port = map_menu(base, package)?;
    connect_menu(&port, store);
    connect_title()?;
    log!("installed, F4 opens the menu");
    watch(&port.missing)
}

unsafe fn take(address: Option<u64>, size: usize, code: bool) -> Result<usize, String> {
    let protection = if code { PAGE_EXECUTE_READWRITE } else { PAGE_READWRITE };
    reserve(address.map(|a| a as usize), size, protection).ok_or_else(|| match address {
        Some(_) => "another copy of Leonida is loaded. Keep only leonida.dll in the mods folder".to_owned(),
        None => "there is not enough memory".to_owned(),
    })
}

unsafe fn write(at: usize, bytes: &[u8]) {
    (at as *mut u8).copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
}

/// Puts the translated menu at its address.
unsafe fn map_menu(title: usize, package: &'static Package) -> Result<Port, String> {
    let mut menu_image = image::load(package.menu());
    let seal = image::seal_record(&menu_image).ok_or("its file is damaged")?;
    let port = Port::new(&menu_image).map_err(|error| error.to_string())?;
    image::relocate(package.menu(), &mut menu_image);

    take(Some(CONTROL_BASE), CONTROL_SIZE, true)?;
    take(Some(MENU_BASE), menu_image.len(), true)?;
    take(Some(CAVE_BASE), port.cave.len(), true)?;
    let low = reserve_code_in(0x100_0000..0xffff_0000, low::SIZE).ok_or("there is no free memory below 4 GiB")?;
    let arena = take(None, ARENA_SIZE, false)?;
    let game = Game {
        title,
        low,
        unmapped: take(None, ps5::UNMAPPED_SIZE, false)?,
        block: take(None, BLOCK_SIZE, false)?,
        mailbox: take(None, files::MAILBOX_SIZE, false)?,
        arena: arena..arena + ARENA_SIZE,
        menu_end: MENU_BASE as usize + menu_image.len(),
        files: package.data(),
    };
    write(MENU_BASE as usize, &menu_image);
    write(CAVE_BASE as usize, &port.cave);
    write(low, &port.low);
    write(CONTROL_BASE as usize + control::SEAL_RECORD, &seal);
    for edit in &port.edits {
        write(MENU_BASE as usize + edit.offset as usize, &edit.bytes);
    }
    for fixup in &port.fixups {
        let place = match fixup.place {
            Place::Menu => MENU_BASE as usize,
            Place::Cave => CAVE_BASE as usize,
            Place::Low => low,
        };
        let at = place + fixup.offset as usize;
        let native = |offset: u32| low + offset as usize - ps5::NATIVE_BIAS as usize;
        let value = match fixup.value {
            Value::Low32(offset) => {
                (at as *mut u32).write_unaligned((low + offset as usize) as u32);
                continue;
            }
            Value::NativeLow32(offset) => {
                (at as *mut u32).write_unaligned(native(offset) as u32);
                continue;
            }
            Value::Low(offset) => low + offset as usize,
            Value::NativeLow(offset) => native(offset),
            Value::Title(offset) => title + offset as usize,
            Value::Unmapped(offset) => game.unmapped + offset as usize,
            Value::Adapter(adapter) => adapters::address(adapter),
        };
        (at as *mut usize).write_unaligned(value);
    }
    log!("the menu is ready: {} edits, {} addresses", port.edits.len(), port.fixups.len());
    GAME.set(game).ok().expect("installed once");
    Ok(port)
}

/// Does what the console's loader does after loading the menu.
unsafe fn connect_menu(port: &Port, store: Store) {
    let game = game();
    let control = |offset: usize| (CONTROL_BASE as usize + offset) as *mut u64;
    let slot = |offset: u32| menu_variable::<usize>(offset);
    let acquire = game.low + port.acquire as usize;

    slot(menu::IMPORT_TIME).write(console::gettimeofday as *const () as usize);
    slot(menu::IMPORT_LOCAL_TIME).write(console::utc_to_local as *const () as usize);
    menu_variable::<[usize; 7]>(menu::IMPORT_FILES).write(console::file_calls());
    console::set_store(store.clone());

    write(game.arena.start, b"LEARNA1\0");
    ((game.arena.start + 8) as *mut [usize; 2]).write([ARENA_SIZE, game.arena.start]);
    control(control::ARENA).write(game.arena.start as u64);

    files::prepare(game.mailbox);
    control(control::MAILBOX).write(game.mailbox as u64);
    control(control::MAILBOX_READY).cast::<u32>().write(1);

    // The base of the game stays zero here: the menu's code holds whole addresses.
    write(game.block, b"BBSMENL2");
    let block = |offset: usize| (game.block + offset) as *mut u64;
    block(0x20).write(MENU_BASE);
    block(0x30).write(tick::read_pad as *const () as u64);
    block(0x38).write(acquire as u64);
    slot(menu::STATE_BLOCK).write(game.block);

    // What the menu calls after its hooks. The picture loader is handled on this side.
    slot(menu::PAD_ORIGINAL).write(tick::read_pad as *const () as usize);
    slot(menu::IMAGE_ORIGINAL).write(0);
    slot(menu::ACQUIRE_ORIGINAL).write(acquire);
    ((game.low + low::HOOK_SLOTS as usize) as *mut [u64; 3])
        .write([menu::PAD_HOOK, menu::IMAGE_HOOK, menu::ACQUIRE_HOOK].map(|offset| MENU_BASE + offset as u64));
    ((game.low + low::ENTRY_STATUS as usize) as *mut u32).write(2);

    (CAMERA_SLOT as *mut usize).write(hud::update_camera as *const () as usize);
    (AUTHOR_SLOT as *mut usize).write(hooks::label as *const () as usize);
    hooks::install();
    std::thread::spawn(move || files::serve(store));
}

/// Makes the title call the port.
unsafe fn connect_title() -> Result<(), String> {
    let game = game();
    let set_slot = |slot: u32, function: usize| patch(game.title + slot as usize, &function.to_le_bytes());
    let image: usize = game.title_value(rva::IMAGE_SLOT);
    let hooked =
        image == game.title + rva::IMAGE as usize && set_slot(rva::IMAGE_SLOT, hud::load_image as *const () as usize);
    if !hooked {
        log!("no blur behind the menu: something else has the picture loader");
        ((game.low + low::HOOK_SLOTS as usize + 8) as *mut usize).write(0);
    }
    if !set_slot(rva::ACQUIRE_SLOT, hud::acquired as *const () as usize) {
        return Err("the game's memory cannot be changed".to_owned());
    }

    // push rdi; call the address at +40; pop rdi; ret. The menu finds this page through the return address.
    let page = take(None, 0x1_0000, true)?;
    write(page, &[0x57, 0xff, 0x15, 0x39, 0, 0, 0, 0x5f, 0xc3]);
    ((page + 0x40) as *mut u64).write(MENU_BASE + menu::ENTRY as u64);
    tick::start(std::mem::transmute::<usize, unsafe extern "sysv64" fn()>(page));

    // PLAYER_PED_ID takes a lock first, which its scripts do all the time. Run the menu before that:
    // push rcx; sub rsp, 32; call the tick; add rsp, 32; pop rcx; jmp to the lock.
    let site = game.title + rva::TICK_CALL as usize;
    let near = game.title.saturating_sub(0x7000_0000)..game.title;
    let stub = reserve_code_in(near, 0x1000).ok_or("there is no free memory near the game")?;
    write(stub, &[0x51, 0x48, 0x83, 0xec, 0x20, 0xff, 0x15, 0x35, 0, 0, 0]);
    write(stub + 11, &[0x48, 0x83, 0xc4, 0x20, 0x59, 0xff, 0x25, 0x32, 0, 0, 0]);
    let targets = [tick::on_script as *const () as usize, game.title + rva::LOCK as usize];
    ((stub + 0x40) as *mut [usize; 2]).write(targets);
    let distance = (stub as isize - (site as isize + 5)) as i32;
    if !patch(site + 1, &distance.to_le_bytes()) {
        return Err("the game's code cannot be changed".to_owned());
    }
    Ok(())
}

/// Follows the HUD, and logs what the menu misses.
unsafe fn watch(missing: &[u64]) -> ! {
    let game = game();
    let mut called = vec![false; missing.len()];
    let mut error = 0;
    loop {
        hud::find(game);
        let now = menu_variable::<u32>(menu::FIRST_ERROR).read_volatile();
        if now != error {
            error = now;
            log!("the menu's own check failed: {error}");
        }
        for (bit, (address, called)) in missing.iter().zip(&mut called).enumerate() {
            let byte = (game.low + low::MISSING as usize + bit / 8) as *const u8;
            if !*called && byte.read_volatile() >> (bit % 8) & 1 != 0 {
                *called = true;
                log!("the menu called {address:#x}, which has no counterpart");
            }
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}
