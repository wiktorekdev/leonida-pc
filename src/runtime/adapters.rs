//! Game functions whose parameters or structures differ between the two builds. The menu calls these as it calls the
//! console's version.

use super::log::log;
use super::memory::{pointer, readable};
use super::{NativeCall, entry, game, title_fn};
use crate::addresses::{CAVE_BASE, CAVE_LIMIT, CONTROL_BASE, low, ps5, title};
use crate::menu::Adapter;
use std::ffi::{c_char, c_void};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;

pub fn address(adapter: Adapter) -> usize {
    macro_rules! functions {
        ($($name:ident => $function:path),* $(,)?) => {
            match adapter { $(Adapter::$name => $function as *const () as usize),* }
        };
    }
    functions! {
        ApplyItem => apply_item,
        AudioReference => audio_reference,
        Banner => banner,
        BuildImage => build_image,
        Category => category,
        Central => central,
        CreateVehicle => create_vehicle,
        DeleteTransaction => delete_transaction,
        Draw => draw,
        Enter => enter,
        Filter => filter,
        FirstComponent => first_component,
        GrantItem => grant_item,
        Help => help,
        InventoryRequest => inventory_request,
        ItemCount => item_count,
        Label => label,
        Leave => leave,
        LookupTable => lookup_table,
        Model => model,
        Pair => pair,
        Payment => payment,
        Property => property,
        RefreshFocus => refresh_focus,
        Release => release,
        RequestModel => request_model,
        RequestSlot => request_slot,
        SafeGroup => safe_group,
        SetState => set_state,
        SubmitObject => submit_object,
        TextEntry => entry::open,
        Ticker => ticker,
        Transaction => transaction,
        UseAction => use_action,
        Wanted => wanted,
    }
}

/// Storage for structures the title reads with aligned instructions.
#[repr(align(32))]
struct Aligned<const N: usize>([u8; N]);

impl<const N: usize> Aligned<N> {
    const EMPTY: Self = Self([0; N]);

    /// Copies `size` bytes from offset `from` of the console's structure to offset `to` of this one.
    unsafe fn take(&mut self, to: usize, source: *const u8, from: usize, size: usize) {
        self.0[to..to + size].copy_from_slice(std::slice::from_raw_parts(source.add(from), size));
    }
}

/// An empty callback. The title moves it out of its argument, so each needs its own. The menu never passes others.
type Callback = Aligned<32>;

// ---- Locks ----

/// A lock in the zeroed area. Any thread may take it, and take it again.
static MIRRORED: (AtomicU32, AtomicU32) = (AtomicU32::new(0), AtomicU32::new(0));

/// The title's lock functions only get the title's own locks.
fn is_title_lock(lock: usize) -> bool {
    const REQUESTS: u32 = 0xa02_d008; // its request list has a lock at +40
    const SCRIPTS: usize = 0xaad_44e0;
    const PACKAGES: usize = 0xab4_44b8;
    const WANTED_HISTORY: usize = 0x7c3_32a0;
    let game = game();
    let requests: usize = unsafe { game.title_value(REQUESTS) };
    [SCRIPTS, PACKAGES, WANTED_HISTORY].iter().any(|rva| lock == game.title + rva)
        || requests != 0 && lock == requests + 0x40
}

fn is_mirrored_lock(lock: usize) -> bool {
    lock == game().unmapped + ps5::unmapped_offset(ps5::MIRRORED_LOCK) as usize
}

unsafe extern "sysv64" fn enter(lock: usize) {
    if is_title_lock(lock) {
        return title_fn!(title::LOCK, fn(usize))(lock);
    }
    if !is_mirrored_lock(lock) {
        return log!("unknown lock {lock:#x}");
    }
    let (owner, depth) = (&MIRRORED.0, &MIRRORED.1);
    let thread = GetCurrentThreadId();
    while owner.compare_exchange(0, thread, Ordering::Acquire, Ordering::Relaxed).is_err_and(|owner| owner != thread) {
        std::thread::yield_now();
    }
    depth.fetch_add(1, Ordering::Relaxed);
}

unsafe extern "sysv64" fn leave(lock: usize) {
    if is_title_lock(lock) {
        return title_fn!(title::UNLOCK, fn(usize))(lock);
    }
    let (owner, depth) = (&MIRRORED.0, &MIRRORED.1);
    let held = is_mirrored_lock(lock) && owner.load(Ordering::Relaxed) == GetCurrentThreadId();
    if held && depth.fetch_sub(1, Ordering::Relaxed) == 1 {
        owner.store(0, Ordering::Release);
    }
}

/// Frees memory the title allocated.
unsafe extern "sysv64" fn release(memory: usize) {
    if memory == 0 {
        return;
    }
    let game = game();
    let ours = [
        game.low..game.low + low::SIZE,
        game.unmapped..game.unmapped + ps5::UNMAPPED_SIZE,
        CONTROL_BASE as usize..CAVE_BASE as usize + CAVE_LIMIT,
    ];
    if ours.iter().any(|area| area.contains(&memory)) || !readable(memory, 1) {
        return log!("{memory:#x} is not the game's memory and stays");
    }
    title_fn!(0x4d9_c150, fn(usize))(memory);
}

// ---- Tables ----

/// The menu names a table by the console's address of it, 48 bytes apart.
unsafe extern "sysv64" fn lookup_table(token: usize, hash: u32) -> usize {
    let offset = token.wrapping_sub(ps5::TABLES as usize);
    let count: u32 = game().title_value(title::TABLE_COUNT);
    let tables: usize = game().title_value(title::TABLES);
    if tables == 0 || !offset.is_multiple_of(48) || offset / 48 >= count.min(3) as usize {
        return 0;
    }
    title_fn!(title::FIND_IN_TABLE, fn(usize, u32) -> usize)(tables + offset, hash)
}

/// Xbox has a third argument for what the console always does: an empty text when there is none.
unsafe extern "sysv64" fn label(context: usize, hash: u32) -> *const c_char {
    title_fn!(0xb8_5cf0, fn(usize, u32, i32) -> *const c_char)(context, hash, 1)
}

/// The Xbox method takes the number out of an object. The menu passes the number, so the check is done here.
unsafe extern "sysv64" fn category(_context: usize, id: u32) -> i32 {
    (id >> 24 != 0xc0 || matches!(id, 0xc000_0001 | 0xc000_0006..=0xc000_0008)).into()
}

/// Xbox gets a state by the hash of its name, which comes first.
unsafe extern "sysv64" fn set_state(capacity: u32, buckets: usize, state: *mut u8) -> usize {
    title_fn!(0xa0_0fb0, fn(u32, usize, u32, *mut u8) -> usize)(capacity, buckets, 0x4dce_2f16, state)
}

unsafe extern "sysv64" fn filter(inventory: usize, key: *const u32, first: u32, second: u32) -> usize {
    type Find = unsafe extern "system" fn(usize, *const u32, *const u32, *const u32) -> usize;
    let find: Find = title_fn!(0x1ae_eb20, fn(usize, *const u32, *const u32, *const u32) -> usize);
    find(inventory, key, &first, &second)
}

unsafe extern "sysv64" fn audio_reference(key: u32) -> u32 {
    let mut reference = u32::MAX;
    title_fn!(0x4dd_3330, fn(u32, *mut u32))(key, &mut reference);
    reference
}

/// The console's helper gets the table of safe groups. The Xbox one finds it itself.
unsafe extern "sysv64" fn safe_group(count: u32, rows: usize, key: *const u32) -> u32 {
    let mut group = 0;
    let table = pointer(game().title + 0xab7_6a80);
    if (1..=4096).contains(&count) && rows != 0 && rows == table && readable(key as usize, 4) {
        title_fn!(0x1d2_a530, fn(*mut u32, *const u32))(&mut group, key);
    }
    group
}

/// The first component of an entity: a slot number at +38 of its world, a table of rows by entity, a table of
/// component arrays.
unsafe extern "sysv64" fn first_component(entity: u32) -> usize {
    let world = game().title + 0xabb_f3b0 + 568 * (entity >> 17 & 31) as usize;
    let slots = *((world + 20) as *const u32) as usize;
    let slot = *((world + 56) as *const u8) as usize;
    if slot >= slots || slot == 255 {
        return 0;
    }
    let (indexes, arrays) = (pointer(world + 32), pointer(world + 48));
    let index = indexes + 2 * (slot + slots * (entity & 0x1_ffff) as usize);
    if indexes == 0 || arrays == 0 || !readable(index, 2) {
        return 0;
    }
    let (row, array) = (*(index as *const u16), arrays + 16 * slot);
    match (row, pointer(array)) {
        (u16::MAX, _) | (_, 0) => 0,
        (row, start) => start + row as usize * pointer(array + 8),
    }
}

// ---- Vehicles, models and objects ----

/// The two requests agree up to +57. After that Xbox has 8 bytes more, and 16 more before the last vector.
unsafe extern "sysv64" fn create_vehicle(request: *const u8, callbacks: *const [u8; 0x60], status: *mut i32) -> i32 {
    // Callbacks would be the menu's own functions, which the title cannot call.
    if *callbacks != [0; 0x60] {
        log!("a vehicle request with callbacks was refused");
        *status = 4;
        return -1;
    }
    let mut converted = Aligned::<0xc0>::EMPTY;
    converted.take(0, request, 0, 0x58);
    converted.take(0x64, request, 0x5c, 12);
    converted.take(0xa0, request, 0x90, 0x20);
    let create = title_fn!(0x4ab_e250, fn(*const u8, *const [u8; 0x60], *mut i32) -> i32);
    create(converted.0.as_ptr(), callbacks, status)
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ModelKey {
    key: u32,
    group: u32,
    flags: u32,
}

/// Without a variation the console takes the model's first one.
unsafe extern "sysv64" fn model(model: usize, variation: u32) -> ModelKey {
    #[repr(C)]
    struct Variations {
        reserved: u32,
        count: u32,
        keys: *const u32,
    }
    let mut variation = variation;
    if variation == 0 {
        let known = title_fn!(0xfb_4c70, fn(usize) -> *const Variations)(model);
        if let Some(known) = known.as_ref()
            && known.count != 0
            && !known.keys.is_null()
        {
            variation = *known.keys;
        }
    }
    let mut key = ModelKey { key: 0, group: 0, flags: 0xff03_0025 };
    if variation != 0 {
        title_fn!(0x279_46f0, fn(*mut ModelKey, usize, u32))(&mut key, model, variation);
    }
    key
}

unsafe extern "sysv64" fn request_model(key: *mut ModelKey, mode: u32, request: usize) -> usize {
    let mut callbacks = [Callback::EMPTY, Callback::EMPTY];
    let [first, second] = &mut callbacks;
    let submit = title_fn!(0x7a_0f00, fn(*mut ModelKey, u32, usize, *mut Callback, *mut Callback) -> usize);
    submit(key, mode, request, first, second)
}

unsafe extern "sysv64" fn submit_object(queue: usize, request: usize, flags: u16, owner: usize, result: usize) -> i32 {
    let mut callbacks = [Callback::EMPTY, Callback::EMPTY, Callback::EMPTY, Callback::EMPTY];
    let [a, b, c, d] = &mut callbacks;
    let submit = title_fn!(
        0x127_72b0,
        fn(usize, usize, u16, usize, usize, *mut Callback, *mut Callback, *mut Callback, *mut Callback) -> i32
    );
    submit(queue, request, flags, owner, result, a, b, c, d)
}

unsafe extern "sysv64" fn request_slot(handle: u32, mode: u8) -> u8 {
    let mut callbacks = [Callback::EMPTY, Callback::EMPTY];
    let [first, second] = &mut callbacks;
    title_fn!(0x279_93d0, fn(u32, u8, *mut Callback, *mut Callback) -> u8)(handle, mode, first, second)
}

// ---- Inventory ----

/// What the title leaves in place of a transaction it did not make.
unsafe fn no_transaction() -> u32 {
    game().title_value(0xab3_cd80)
}

unsafe extern "sysv64" fn item_count(inventory: usize, hash: u32) -> i32 {
    // Some of the menu's callers add 400 to a missing inventory.
    if inventory < 0x1_0000 { 0 } else { title_fn!(0xd1_5860, fn(usize, u32) -> i32)(inventory, hash) }
}

/// Xbox takes the inventory before the result, and the flags by address.
unsafe extern "sysv64" fn grant_item(out: *mut u32, inventory: usize, hash: u32, amount: i64, reason: u32, flags: u8) {
    if out.is_null() {
        return;
    }
    *out = no_transaction();
    if inventory != 0 && hash != 0 && (1..=i32::MAX as i64).contains(&amount) {
        let mut flags = flags;
        let grant = title_fn!(0x11f_c930, fn(usize, *mut u32, u32, i64, u32, *mut u8));
        grant(inventory, out, hash, amount, reason, &mut flags);
    }
}

unsafe extern "sysv64" fn payment(out: *mut u32, inventory: usize, request: usize, flags: u8) {
    if out.is_null() {
        return;
    }
    *out = no_transaction();
    if inventory != 0 && request != 0 {
        title_fn!(0x1bd_fab0, fn(usize, *mut u32, usize, u8) -> usize)(inventory, out, request, flags);
    }
}

unsafe extern "sysv64" fn inventory_request(out: *mut u32, inventory: usize, request: usize, callback: usize) {
    if out.is_null() {
        return;
    }
    *out = no_transaction();
    if inventory != 0 && request != 0 && callback != 0 {
        title_fn!(0x2ee_4c60, fn(usize, *mut u32, usize, usize))(inventory, out, request, callback);
    }
}

unsafe extern "sysv64" fn transaction(inventory: usize, flags: u32, reason: u32, mode: u8) -> usize {
    title_fn!(0x2ec_2410, fn(usize, u32, u8, u32) -> usize)(inventory, reason, mode, flags)
}

unsafe extern "sysv64" fn delete_transaction(transaction: usize) {
    title_fn!(0xbf_e4e0, fn(usize, i32))(transaction, 1);
}

/// The menu passes a 12-byte item in two registers, Xbox wants its address. This is only used with mode 2.
unsafe extern "sysv64" fn apply_item(actor: usize, low: u64, high: u32, mode: u32, extra: usize, flags: usize) -> i32 {
    if actor == 0 || mode != 2 || extra != 0 || flags != 0 {
        return 0;
    }
    let item = Aligned::<16>(bytemuck::cast([low, high.into()]));
    let mut callbacks = [Callback::EMPTY, Callback::EMPTY];
    let [first, second] = &mut callbacks;
    let apply = title_fn!(0x19e_4e60, fn(usize, *const u8, u8, usize, *mut Callback, *mut Callback) -> u8);
    apply(actor, item.0.as_ptr(), 2, 0, first, second).into()
}

/// Xbox returns the action through its first argument.
unsafe extern "sysv64" fn use_action(ped: usize, hash: u32) -> u32 {
    let mut action = 0;
    if ped != 0 && pointer(game().title + 0x9df_78e0) != 0 {
        title_fn!(0x24b_7410, fn(*mut u32, usize, u32))(&mut action, ped, hash);
    }
    action
}

/// Xbox wants the meter itself, not the entity it belongs to.
unsafe extern "sysv64" fn refresh_focus(entity: u32) {
    let component = title_fn!(0x504_9640, fn(u32) -> usize)(entity);
    let meter = pointer(pointer(component + 32) + 104);
    if meter != 0 {
        title_fn!(0x186_a7b0, fn(usize))(meter);
    }
}

// ---- HUD ----

/// The start that all messages share. Xbox has 8 bytes more after the kind.
unsafe fn message<const N: usize>(source: *const u8) -> Aligned<N> {
    let mut message = Aligned::EMPTY;
    message.take(0x8, source, 0x8, 8);
    message.take(0x20, source, 0x20, 4);
    message.take(0x28, source, 0x24, 1);
    message.take(0x30, source, 0x28, 0x24);
    message
}

/// The constructor of the queue's copy fills in the table of methods, which is missing here.
unsafe fn enqueue(rva: u32, hud: usize, source: *const u8, parts: &[(usize, usize, usize)]) -> usize {
    if hud == 0 || source.is_null() {
        return 0;
    }
    let mut message = message::<0xe0>(source);
    for &(to, from, size) in parts {
        message.take(to, source, from, size);
    }
    title_fn!(rva, fn(usize, *const u8) -> usize)(hud, message.0.as_ptr())
}

unsafe extern "sysv64" fn ticker(hud: usize, source: *const u8) -> usize {
    enqueue(0x225_cfc0, hud, source, &[(88, 80, 46), (136, 128, 60)])
}

unsafe extern "sysv64" fn help(hud: usize, source: *const u8) -> usize {
    enqueue(0x225_cb60, hud, source, &[(88, 76, 4), (96, 80, 8)])
}

unsafe extern "sysv64" fn central(hud: usize, source: *const u8) -> usize {
    enqueue(0x225_c6f0, hud, source, &[(88, 80, 24)])
}

unsafe extern "sysv64" fn banner(hud: usize, source: *const u8) -> usize {
    enqueue(0x225_c8c0, hud, source, &[(88, 76, 4), (96, 80, 25)])
}

/// Two texts next to each other.
unsafe extern "sysv64" fn pair(hud: usize, source: *const u8) -> usize {
    const PAIR: u32 = 0xb603_beda;
    if source.is_null() || (source.add(0x2c) as *const u32).read_unaligned() != PAIR {
        return 0;
    }
    enqueue(0x59a_bc00, hud, source, &[(0x30, 0x28, 0x9c)])
}

/// Two pairs of floats become the address of one rectangle.
unsafe extern "sysv64" fn build_image(
    manager: usize,
    image: usize,
    hash: u32,
    flags: u32,
    mask: u32,
    owner: usize,
    origin: f64,
    size: f64,
) -> *mut c_void {
    let area = Aligned::<16>(bytemuck::cast([origin, size]));
    let build = title_fn!(0x403_6f20, fn(usize, usize, u32, u32, u32, usize, *const u8) -> *mut c_void);
    build(manager, image, hash, flags, mask, owner, area.0.as_ptr())
}

unsafe extern "sysv64" fn property(component: usize, key: u64, owner: u32, flags: u32, value: f64) -> usize {
    let value = Aligned::<16>(bytemuck::cast([value, 0.0]));
    let set = title_fn!(0x529_9a50, fn(usize, u64, *const u8, u32, u32) -> usize);
    set(component, key, value.0.as_ptr(), flags, owner)
}

/// Xbox copies whole vectors, four bytes past the end of the console's structure.
unsafe extern "sysv64" fn draw(request: *const u8) {
    let mut converted = Aligned::<0x70>::EMPTY;
    converted.take(0, request, 0, 108);
    title_fn!(0x39f_f910, fn(*const u8))(converted.0.as_ptr());
}

// ---- Natives ----

/// The game writes vectors to +18, +28 and +38 of the result with aligned instructions, and the menu's buffer is not
/// aligned for those.
unsafe extern "sysv64" fn wanted(call: *mut NativeCall) {
    const SIZE: usize = 110;
    let handler = title_fn!(title::WANTED_QUERY, fn(*mut NativeCall));
    let argument = (*call).arguments.add(1);
    let out = if (*call).count == 3 { *argument as *mut u8 } else { null_mut() };
    if out.is_null() {
        return handler(call);
    }
    let mut storage = Aligned::<160>::EMPTY;
    storage.take(8, out, 0, SIZE);
    *argument = storage.0.as_ptr().add(8) as u64;
    handler(call);
    *argument = out as u64;
    if *(*call).result != 0 {
        out.add(8).copy_from_nonoverlapping(storage.0.as_ptr().add(16), SIZE - 8);
    }
}
