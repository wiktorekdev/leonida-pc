//! Finds the game in the process, whichever emulator put it there.

use super::log::tell_player;
use super::memory;
use crate::addresses::title;
use crate::menu::image::u32_at;
use std::time::{Duration, Instant};

const HEADER: usize = 0x400;

/// Offset in a PE file's header of the build time and of the size when loaded.
fn build(header: &[u8; HEADER]) -> Option<(u32, u32)> {
    let pe = u32_at(header, 60) as usize;
    let known = header.starts_with(b"MZ") && pe < HEADER - 84 && &header[pe..pe + 4] == b"PE\0\0";
    known.then(|| (u32_at(header, pe + 8), u32_at(header, pe + 80)))
}

/// Whether the `call` the port hooks is where it should be. The game's file mapped as data has the same header, but
/// its code lies elsewhere.
fn is_loaded(base: usize) -> bool {
    let mut call = [0; 5];
    memory::copy(base + title::TICK_CALL as usize, &mut call)
        && call[0] == 0xe8
        && title::TICK_CALL.wrapping_add(5).wrapping_add(u32_at(&call, 1)) == title::LOCK
}

/// Waits for the game and returns its base address.
pub fn wait() -> usize {
    /// An emulator needs a moment between mapping an image and filling it.
    const PATIENCE: Duration = Duration::from_secs(20);
    let mut other: Option<(usize, u32, Instant)> = None;
    let mut told = false;
    loop {
        for base in memory::allocations() {
            let mut header = [0; HEADER];
            if !memory::copy(base, &mut header) {
                continue;
            }
            match build(&header) {
                Some((title::TIMESTAMP, _)) if is_loaded(base) => return base,
                Some((time, title::MIN_IMAGE_SIZE..)) => match other {
                    Some((known, _, since)) if known == base => {
                        if since.elapsed() > PATIENCE && !told {
                            told = true;
                            unsupported(time);
                        }
                    }
                    _ => other = Some((base, time, Instant::now())),
                },
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn unsupported(time: u32) {
    let reason = if time == title::TIMESTAMP { "its code was changed" } else { "it is another version" };
    super::log::log!("the game's build time is {time}, expected {}", title::TIMESTAMP);
    tell_player(&format!(
        "This version of Leonida PC only works with GTA VI 1.0.2.1 for Xbox. Your game does not match: {reason}.\n\n\
         The game will run without the menu."
    ));
}
