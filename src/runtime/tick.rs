//! One frame of the menu. The title's scripts give the beat.

use super::views::Views;
use super::{call_native, entry, game, keyboard, menu_fn, menu_variable, pads, report};
use crate::addresses::{menu, title};
use crate::input::Pad;
use crate::input::keys::{self, Combo};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Time for the game between two frames of the menu. Counted from the end of one, or a slow frame would be followed
/// by the next at once, and the scripts would never catch up.
const PAUSE: Duration = Duration::from_millis(14);
/// The first opening loads the blurred screen. While the world still appears, that can hang the graphics card.
const WORLD_SETTLES: Duration = Duration::from_secs(5);
/// After a gap this long the scripts were paused, not slow, and keys pressed in it were not for the menu.
const PAUSED: Duration = Duration::from_secs(1);

struct Tick {
    views: Views,
    /// Where the menu's entry is called from. It finds its loader's page through the return address.
    call_entry: unsafe extern "sysv64" fn(),
    ended: Option<Instant>,
    /// Whether the keys that ended a text entry may still be down.
    quiet: bool,
    muted_frame: u32,
    opened: bool,
    live_since: Option<Instant>,
}

static TICK: Mutex<Option<Tick>> = Mutex::new(None);
/// What the menu reads as the pad in this frame.
static PAD: Mutex<Option<Pad>> = Mutex::new(None);
static KEYBOARD: AtomicBool = AtomicBool::new(true);

/// Whether the game shows keys, not pad buttons.
pub fn keyboard_in_use() -> bool {
    KEYBOARD.load(Ordering::Relaxed)
}

pub fn start(call_entry: unsafe extern "sysv64" fn()) {
    KEYBOARD.store(pads::read().is_none(), Ordering::Relaxed);
    *TICK.lock().unwrap() = Some(Tick {
        views: Views::default(),
        call_entry,
        ended: None,
        quiet: false,
        muted_frame: 0,
        opened: false,
        live_since: None,
    });
}

/// Called many times a frame. The menu's own calls of natives lead here too, and then the lock is taken.
pub unsafe extern "system" fn on_script() {
    if let Ok(mut tick) = TICK.try_lock()
        && let Some(tick) = tick.as_mut()
    {
        tick.run();
    }
}

#[cfg(test)]
pub fn is_ready() -> bool {
    TICK.lock().unwrap().is_some()
}

/// The next frame, without the pause.
#[cfg(test)]
pub unsafe fn run_now() {
    TICK.lock().unwrap().as_mut().unwrap().ended = None;
    on_script();
}

impl Tick {
    unsafe fn run(&mut self) {
        self.mute_controls();
        if self.ended.is_some_and(|ended| ended.elapsed() < PAUSE) {
            return;
        }
        if self.ended.is_some_and(|ended| ended.elapsed() > PAUSED) {
            keyboard::forget();
        }
        self.views.refresh(game());
        KEYBOARD.store(call_native(title::IS_USING_KEYBOARD_AND_MOUSE, &mut [0]) as u32 != 0, Ordering::Relaxed);
        let pad = self.read_input();
        *PAD.lock().unwrap() = Some(pad);
        let _inside = report::enter_menu();
        menu_fn!(menu::PAD_HOOK, fn(i32, *mut PadData) -> i32)(1, &mut PadData([0; 0x80]));
        (self.call_entry)();
        report::FRAMES.fetch_add(1, Ordering::Relaxed);
        self.ended = Some(Instant::now());
    }

    /// The title reads the keyboard and pad by itself, so typing would also drive and shoot. Disabling a control
    /// lasts one frame of the game.
    unsafe fn mute_controls(&mut self) {
        const ROW: usize = 0x160;
        const NAME: usize = 0x128;
        if !self.quiet && !entry::is_open() {
            return;
        }
        let frame = call_native(title::GET_FRAME_COUNT, &mut []) as u32;
        if frame == self.muted_frame {
            return;
        }
        self.muted_frame = frame;
        let count: u32 = game().title_value(title::CONTROLS);
        let rows: usize = game().title_value(title::CONTROLS + 4);
        if rows != 0 {
            for i in 0..count as usize {
                let control = *((rows + ROW * i + NAME) as *const u32);
                call_native(title::DISABLE_CONTROL_ACTION, &mut [0, control.into(), 0]);
            }
        }
    }

    /// The pad and the keyboard as the pad the menu knows.
    unsafe fn read_input(&mut self) -> Pad {
        let found = pads::read();
        let focused = keyboard::listen();
        if entry::is_open() {
            self.quiet = true;
            entry::update(found);
            return Pad::default();
        }
        let pressed = |key| focused && keyboard::pressed(key);
        let navigation =
            keys::NAVIGATION.iter().filter(|(key, _)| pressed(*key)).fold(0, |all, (_, button)| all | button);
        let toggle = pressed(keys::TOGGLE) && !keyboard::is_down(keys::ALT);

        let mut pad = found.map(|(pad, _)| pad).unwrap_or_default();
        if self.quiet {
            const SPACE: i32 = 0x20;
            const ESCAPE: i32 = 0x1b;
            self.quiet = navigation != 0 || pad.buttons != 0 || pressed(SPACE) || pressed(ESCAPE);
            return Pad::default();
        }
        let open = *menu_variable::<u32>(menu::OPEN) != 0;
        let combo = combo();
        pad.buttons = keys::merge(pad.buttons, navigation, open, toggle, combo);
        if !self.may_open(open) && pad.buttons & combo.current == combo.current {
            pad.buttons &= !combo.current;
        }
        pad
    }

    unsafe fn may_open(&mut self, open: bool) -> bool {
        self.opened |= open;
        if self.opened {
            return true;
        }
        if *menu_variable::<u32>(menu::NOT_LIVE) != 0 {
            self.live_since = None;
            return false;
        }
        self.live_since.get_or_insert_with(Instant::now).elapsed() >= WORLD_SETTLES
    }
}

unsafe fn combo() -> Combo {
    let part = menu_fn!(menu::COMBO_BUTTON, fn(i32) -> u32);
    let current = part(0) | part(1);
    let masks = &*menu_variable::<[u16; 12]>(menu::COMBO_MASKS);
    let [first, second] = *menu_variable::<[u32; 2]>(menu::COMBO_SAVED);
    let saved = match (first, second) {
        (0..7, 0..5) => u32::from(masks[5 + first as usize] | masks[second as usize]),
        _ => current,
    };
    Combo { current, saved }
}

/// The console's description of a pad.
#[repr(C, align(16))]
struct PadData([u8; 0x80]);

/// Stands in for the console's function that reads the pad.
pub unsafe extern "sysv64" fn read_pad(_handle: i32, out: *mut u8) -> i32 {
    const SIZE: usize = 0x60;
    const CONNECTED: usize = 0x4c;
    let pad = PAD.lock().unwrap().unwrap_or_default();
    let mut data = [0; SIZE];
    data[..4].copy_from_slice(&pad.buttons.to_le_bytes());
    data[4..6].copy_from_slice(&pad.left);
    data[6..8].copy_from_slice(&pad.right);
    data[8..10].copy_from_slice(&pad.triggers);
    data[CONNECTED] = 1;
    (out as *mut [u8; SIZE]).write(data);
    0
}
