//! Runs the real menu against an empty game: an address space with the game's header, where every function returns
//! zero. Needs the menu's file in `LEONIDA_ELF`, and Windows or Wine.

use super::memory::reserve;
use super::{GAME, menu_fn, menu_variable, pads, report, tick};
use crate::addresses::{control, low, menu, title};
use crate::entry::ROWS;
use crate::input::{Pad, button};
use std::ffi::{CStr, c_char};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::PAGE_EXECUTE_READWRITE;

const TITLE_SIZE: usize = 0xb06_d000;
const CODE_SIZE: usize = 0x5b0_0000;
const COMBO: u32 = button::R3 | button::RIGHT;

unsafe fn state(variable: u32) -> u32 {
    menu_variable::<u32>(variable).read_volatile()
}

unsafe fn frames(count: usize, press: u32) {
    for i in 0..count {
        let buttons = if i == 0 { press } else { 0 };
        pads::pretend(Pad { buttons, ..Pad::default() });
        tick::run_now();
        // The files have their own thread.
        if i % 4 == 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

unsafe fn empty_title() -> usize {
    let base = reserve(None, TITLE_SIZE, PAGE_EXECUTE_READWRITE).unwrap();
    let put = |rva: u32, bytes: &[u8]| {
        ((base + rva as usize) as *mut u8).copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
    };
    for at in (0x1000..CODE_SIZE as u32).step_by(16) {
        put(at, &[0x31, 0xc0, 0x31, 0xd2, 0x66, 0x0f, 0xef, 0xc0, 0xc3]); // xor eax, eax; edx; xmm0; ret
    }
    put(0, b"MZ");
    put(60, &0x80u32.to_le_bytes());
    put(0x80, b"PE\0\0");
    put(0x88, &title::TIMESTAMP.to_le_bytes());
    put(0x80 + 80, &(TITLE_SIZE as u32).to_le_bytes());
    put(title::TICK_CALL, &[0xe8]);
    put(title::TICK_CALL + 1, &(title::LOCK.wrapping_sub(title::TICK_CALL + 5)).to_le_bytes());
    let address = |rva: u32| (base + rva as usize).to_le_bytes();
    put(title::ACQUIRE_SLOT, &address(title::ACQUIRE));
    put(title::IMAGE_SLOT, &address(title::IMAGE));
    put(title::HUD_OBJECT, &address(0xb00_0000));
    // A player, and a yes to whether the game is ready, so the menu leaves its loading state.
    put(0xab5_6e38, &address(0xb00_0000));
    let one = [0x48, 0x8b, 0x41, 8, 0x48, 0xc7, 0, 1, 0, 0, 0, 0xc3]; // mov rax, [rcx+8]; mov qword [rax], 1; ret
    put(0x450_4480, &one); // PLAYER_PED_ID
    put(0x450_ac70, &one);
    base
}

#[test]
#[ignore = "needs LEONIDA_ELF"]
fn the_menu_runs() {
    let mods = std::env::temp_dir().join(format!("leonida-smoke-{}", std::process::id()));
    // Settings of the port of v0.6, which move along.
    let old = mods.join("leonida-v06").join("data").join("leonida").join("xml").join("garage");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join("My car.xml"), "<Vehicle/>").unwrap();
    let elf = std::env::var_os("LEONIDA_ELF").expect("LEONIDA_ELF");
    std::fs::copy(elf, mods.join("any name.bin")).unwrap();
    unsafe {
        let base = empty_title();
        report::start(GetModuleHandleW(std::ptr::null()) as usize);
        let folder = mods.clone();
        std::thread::spawn(move || super::install::run_in(&folder));
        let start = Instant::now();
        while !tick::is_ready() {
            assert!(start.elapsed() < Duration::from_secs(30), "the menu does not start");
            std::thread::sleep(Duration::from_millis(50));
        }
        println!("ready after {:?}", start.elapsed());
        assert!(mods.join("leonida").join("xml").join("garage").join("My car.xml").exists());
        assert_eq!(GAME.get().unwrap().title, base);

        structures(base);
        opens_and_closes();
        every_page_has_its_rows();
        text_entry();
        files();
    }
    std::fs::remove_dir_all(mods).unwrap();
}

/// Parts of the menu that read structures which differ on Xbox.
unsafe fn structures(base: usize) {
    let data = |rva: u32| (base + rva as usize) as *mut usize;

    // The waypoint is found through its owner, and is gone when it is marked so.
    let mut marker = [0u64; 0x2a];
    let marker = marker.as_mut_ptr() as usize;
    ((marker + 0xd0) as *mut [f32; 2]).write([-1234.5, 678.25]);
    let owner = [0, marker];
    data(title::WAYPOINT_OWNER).write(owner.as_ptr() as usize);
    let waypoint = menu_fn!(0x9_1730, fn(*mut [f32; 2]) -> i32);
    let mut found = [0.0; 2];
    tick::run_now();
    assert!(waypoint(&mut found) != 0 && found == [-1234.5, 678.25]);
    ((marker + 0x14a) as *mut u8).write(1);
    tick::run_now();
    assert_eq!(waypoint(&mut found), 0);
    data(title::WAYPOINT_OWNER).write(0);

    // A law incident is not a ped: its pool has to show up where the menu counts incidents.
    let (rows, flags) = ([0u64; 64], [1u32; 4]);
    let pool = [rows.as_ptr() as usize, 4 << 32 | 128, 2, 0, 0, flags.as_ptr() as usize, 1];
    data(0xa02_ceb8).write(pool.as_ptr() as usize);
    tick::run_now();
    let view = *((GAME.get().unwrap().low + low::POOLS as usize + 8 * 7) as *const usize);
    assert_eq!(*(view as *const usize), rows.as_ptr() as usize);
    assert_eq!(*((view + 0x20) as *const usize), flags.as_ptr() as usize);
    data(0xa02_ceb8).write(0);

    // The parameter reader, on an Xbox descriptor.
    let keys = [17u32, 1, 0, 17, 0x2dee_fadd, 2 << 16];
    let values = [0.0f32; 4];
    let (mut object, mut descriptor) = ([0usize; 32], [0usize; 8]);
    (descriptor[0], descriptor[6]) = (keys.as_ptr() as usize, 2);
    (object[13], object[14]) = (values.as_ptr() as usize, descriptor.as_ptr() as usize);
    let parameter = menu_fn!(0xb_e9ce, fn(*const usize, u32) -> *const f32);
    assert_eq!(parameter(object.as_ptr(), 17), &raw const values[2]);
    assert!(parameter(object.as_ptr(), 18).is_null() && parameter(object.as_ptr(), 0).is_null());

    // Vehicle colours carry their hash at +20.
    let (mut table, mut storage, mut colour) = ([0usize; 5], [0usize; 16], [0u8; 48]);
    let relative = 16u32;
    colour[0x14..0x17].copy_from_slice(&[0x12, 0x34, 0x56]);
    let record = storage.as_mut_ptr() as usize + relative as usize;
    ((table.as_mut_ptr() as usize + 0x14) as *mut u32).write(1);
    table[3] = &raw const relative as usize;
    (record as *mut usize).write(base + 0x63e_25d0);
    ((record + 0x10) as *mut usize).write(colour.as_ptr() as usize);
    ((record + 0x1c) as *mut [u32; 2]).write([42, 76]);
    data(0xa92_2f70).write(table.as_ptr() as usize);
    data(0xab8_3ec0).write(storage.as_ptr() as usize);
    let find = menu_fn!(0x9_e659, fn(u32, *mut u32) -> u32);
    let mut finish = 0;
    assert_eq!((find(76, &mut finish), find(42, &mut finish)), (0x12_3456, 0));
    data(0xa92_2f70).write(0);
    data(0xab8_3ec0).write(0);
}

unsafe fn opens_and_closes() {
    const INITIALISED: u32 = 0x19_9c1c;
    const ARENA: u32 = 0x19_6ed8;
    let part = menu_fn!(menu::COMBO_BUTTON, fn(i32) -> u32);
    assert_eq!(part(0) | part(1), COMBO);
    frames(100, 0);
    assert_eq!((state(INITIALISED), state(menu::FIRST_ERROR), state(menu::NOT_LIVE)), (1, 0, 0));
    assert_eq!(*menu_variable::<usize>(ARENA), GAME.get().unwrap().arena.start);
    let author = CStr::from_ptr(super::hooks::label(0));
    assert_eq!(author, c"Made By AlexZero | PC port by wiktorekdev");

    frames(20, COMBO);
    assert_eq!(state(menu::OPEN), 0, "the world has to settle first");
    std::thread::sleep(Duration::from_secs(5));
    frames(2, 0);
    frames(30, COMBO);
    assert_ne!(state(menu::OPEN), 0);
    frames(20, button::DOWN);
    assert_eq!(state(menu::ROW), 1);
    frames(20, button::UP);
    assert_eq!(state(menu::ROW), 0);
    for row in 0..15 {
        assert_eq!((state(menu::PAGE), state(menu::ROW)), (0, row));
        frames(20, button::CROSS);
        assert_ne!(state(menu::PAGE), 0, "row {row} opens nothing");
        frames(20, button::CIRCLE);
        if row < 14 {
            frames(12, button::DOWN);
        }
    }
    frames(30, COMBO);
    assert_eq!(state(menu::OPEN), 0);
    // The menu checks its read-only data every minute or so.
    frames(9000, 0);
    assert_eq!(state(menu::FIRST_ERROR), 0);
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Row {
    kind: u64,
    label: *const c_char,
    rest: [u64; 6],
}

const EMPTY: Row = Row { kind: 0, label: std::ptr::null(), rest: [0; 6] };

unsafe fn row_count(page: i32) -> i32 {
    menu_fn!(0xd_b153, fn(i32) -> i32)(page)
}

unsafe fn row(page: i32, index: i32, room: &mut [u8; 0x4000]) -> Option<String> {
    let mut row = EMPTY;
    room.fill(0);
    let get = menu_fn!(0xd_b1a8, fn(i32, i32, *mut Row, *mut u8) -> i32);
    let found = get(page, index, &mut row, room.as_mut_ptr()) != 0 && !row.label.is_null();
    found.then(|| CStr::from_ptr(row.label).to_string_lossy().into_owned())
}

unsafe fn every_page_has_its_rows() {
    /// What does not work here must stay out of sight.
    const GONE: [&str; 13] = [
        "AirPlay",
        "Leonida Player",
        "TV Menu",
        "Broweser",
        "engine sound",
        "force field",
        "Plugin",
        "(restart)",
        "Session Menu",
        "Radio",
        "Game Mods",
        "Header & footer",
        "temperature",
    ];
    let mut room = [0; 0x4000];
    let (mut pages, mut rows) = (0, 0);
    for page in 0..256 {
        let count = row_count(page);
        pages += i32::from(count > 0);
        for index in 0..count {
            rows += 1;
            if let Some(label) = row(page, index, &mut room) {
                assert!(!GONE.iter().any(|gone| label.contains(gone)), "page {page} still has {label:?}");
            }
        }
    }
    println!("{pages} pages with {rows} rows");
    assert_eq!([0, 53, 192, 227, 105, 141, 143].map(|page| row_count(page)), [15, 8, 3, 2, 0, 0, 0]);
    let mut labels = |page| (0..row_count(page)).filter_map(|i| row(page, i, &mut room)).collect::<Vec<_>>();
    assert_eq!(labels(0)[11..13], ["Particles Menu", "XML Community Menu"]);
    assert_eq!(labels(53)[3..6], ["Fonts", "Menu hue", "Manage"]);
}

unsafe fn text_entry() {
    const ASK: u32 = 0x9_ccd5;
    const KEYBOARD_PAGE: i32 = 183;
    let status = (GAME.get().unwrap().low + low::ENTRY_STATUS as usize) as *const u32;
    let text = (GAME.get().unwrap().low + low::ENTRY_TEXT as usize) as *const c_char;
    let ask = menu_fn!(ASK, fn(*const c_char, *const c_char) -> i32);
    let mut room = [0; 0x4000];

    frames(30, COMBO);
    let before = (state(menu::PAGE), state(menu::ROW));
    pads::pretend(Pad { buttons: button::CROSS, ..Pad::default() });
    assert_ne!(ask(c"Vehicle name".as_ptr(), c"a<b".as_ptr()), 0);
    frames(3, button::CROSS);
    assert_eq!((state(menu::PAGE), row_count(KEYBOARD_PAGE)), (KEYBOARD_PAGE as u32, ROWS as i32));
    assert_eq!(row(KEYBOARD_PAGE, 0, &mut room).unwrap(), "a&lt;b|", "the button that asked is not typed");
    for press in [button::CROSS, button::RIGHT, button::L3, button::CROSS, button::TRIANGLE, button::SQUARE] {
        frames(2, press);
    }
    assert_eq!(row(KEYBOARD_PAGE, 0, &mut room).unwrap(), "a&lt;bqW|");
    assert_eq!((status.read_volatile(), state(menu::ROW)), (0, 2));
    frames(2, button::OPTIONS);
    assert_eq!((status.read_volatile(), CStr::from_ptr(text)), (1, c"a<bqW"));
    assert_eq!((state(menu::PAGE), state(menu::ROW), row_count(KEYBOARD_PAGE)), (before.0, before.1, 0));

    frames(3, 0);
    assert_ne!(ask(c"Name".as_ptr(), std::ptr::null()), 0);
    frames(3, 0);
    frames(2, button::CIRCLE);
    assert_eq!((status.read_volatile(), *text), (2, 0));
    assert_eq!((state(menu::PAGE), state(menu::ROW)), before, "the menu must not see the button that cancelled");
    frames(30, COMBO);
}

/// The menu's favourites, through its mailbox.
unsafe fn files() {
    #[repr(C)]
    struct Mail {
        magic: [u8; 4],
        operation: u32,
        number: u32,
        answered: u32,
        buffer: *mut u8,
        capacity: u32,
        length: u32,
        status: i32,
    }
    let mailbox = *((crate::addresses::CONTROL_BASE as usize + control::MAILBOX) as *const usize);
    let mail = &mut *((mailbox + 0xfc50) as *mut Mail);
    let mut buffer = vec![0; 0x1910];
    let mut ask = |operation, length| {
        mail.operation = operation;
        (mail.buffer, mail.capacity, mail.length) = (buffer.as_mut_ptr(), buffer.len() as u32, length);
        if operation == 18 {
            buffer[..10].copy_from_slice(b"LAG1FAV1\0\0");
        } else {
            buffer[4..].fill(0);
        }
        let number = (&raw const mail.number).read_volatile() + 2;
        (&raw mut mail.number).write_volatile(number);
        let start = Instant::now();
        while (&raw const mail.answered).read_volatile() != number {
            assert!(start.elapsed() < Duration::from_secs(5), "no answer");
            std::thread::sleep(Duration::from_millis(1));
        }
        (mail.status, mail.length, buffer[4..8].to_vec())
    };
    assert_eq!(ask(18, 16), (0, 16, b"FAV1".to_vec()));
    assert_eq!(ask(17, 0), (0, 16, b"FAV1".to_vec()));
    assert_eq!(ask(18, 17).0, -22);
}
