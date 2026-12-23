//! What the menu needs from the game's HUD: the movie it draws in, the blurred picture behind it, and its hook on
//! the movies the game loads.

use super::log::log;
use super::memory::{self, pointer, readable};
use super::{Game, game, menu_fn, menu_variable, report, title_fn};
use crate::addresses::{menu, title};
use std::ffi::{CStr, c_char, c_void};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Offset in the state block of the HUD movie, as the console's loader leaves it.
const HUD_MOVIE: usize = 0x100;
/// Any of these scripts tells the HUD movie apart from others.
const HUD_SCRIPTS: [&[u8]; 3] = [b",1379793,", b",824569,", b",824949,"];
/// Another movie can appear at the address of an old one, so look again after a while.
const LOOK_AGAIN: Duration = Duration::from_millis(1500);
const FORGET: Duration = Duration::from_secs(6);
/// The console's loader takes the movie with the highest of these numbers, from ten up.
const IN_USE: u32 = 10;

struct Sightings {
    recent: [Option<(usize, Instant)>; 1024],
    movies: Vec<(usize, Instant)>,
}

static SIGHTINGS: Mutex<Sightings> = Mutex::new(Sightings { recent: [None; 1024], movies: Vec::new() });

impl Sightings {
    /// The title acquires hundreds of movies a frame. Says whether this one is due for a look.
    fn is_due(&mut self, movie: usize) -> bool {
        let slot = (movie >> 4).wrapping_mul(0x9e37_79b1) >> 7 & 1023;
        let now = Instant::now();
        if self.recent[slot].is_some_and(|(known, at)| known == movie && now - at < LOOK_AGAIN) {
            return false;
        }
        self.recent[slot] = Some((movie, now));
        true
    }
}

fn is_hud(movie: usize) -> bool {
    let info = pointer(pointer(movie + 0xc0) + 0x48);
    let name = pointer(info + 0x68);
    let mut text = [0; 0x80];
    if name == 0 || !memory::copy(name, &mut text) {
        return false;
    }
    let text = text.split(|&b| b == 0).next().unwrap_or_default();
    HUD_SCRIPTS.iter().any(|script| text.windows(script.len()).any(|part| part == *script))
}

fn consider(movie: usize) {
    if SIGHTINGS.lock().unwrap().is_due(movie) && is_hud(movie) {
        let mut sightings = SIGHTINGS.lock().unwrap();
        sightings.movies.retain(|(known, at)| *known != movie && at.elapsed() < FORGET);
        sightings.movies.push((movie, Instant::now()));
    }
}

fn rank(movie: usize) -> u32 {
    let clip = pointer(pointer(pointer(pointer(movie + 0xc0) + 0x58) + 0xd8));
    if clip != 0 && readable(clip + 0xe0, 4) { unsafe { *((clip + 0xe0) as *const u32) } } else { 0 }
}

/// Looks for the HUD among the movies on screen and those acquired lately. To be called now and then.
pub fn find(game: &Game) {
    let list = pointer(game.title + title::HUD_LIST as usize);
    if list != 0 && readable(list + 0x18, 0x10) {
        let (count, entries) = unsafe { (*((list + 0x1c) as *const u32), *((list + 0x20) as *const usize)) };
        for i in 0..count.min(64) as usize {
            let movie = pointer(pointer(entries + 8 * i) + 0x1348);
            if movie != 0 {
                consider(movie);
            }
        }
    }
    let movies = SIGHTINGS.lock().unwrap().movies.clone();
    let fresh = movies.iter().filter(|(_, at)| at.elapsed() < FORGET).map(|&(movie, _)| (rank(movie), movie));
    if let Some((_, movie)) = fresh.max().filter(|(rank, _)| *rank >= IN_USE) {
        unsafe { ((game.block + HUD_MOVIE) as *mut usize).write(movie) };
    }
}

/// The title calls this for every movie it acquires, on several threads.
pub unsafe extern "system" fn acquired(movie: usize) {
    if movie != 0 && *((game().block + HUD_MOVIE) as *const usize) != movie {
        consider(movie);
    }
    // The menu gives up when it sees too many of these between two readings of the pad. Before the first playable
    // frame those can be seconds apart.
    if *menu_variable::<u32>(menu::NOT_LIVE) & 0xc != 0 {
        *menu_variable::<u32>(menu::STALL_COUNT) = 0;
    }
    let _inside = report::enter_menu();
    menu_fn!(menu::ACQUIRE_HOOK, fn(usize))(movie);
}

/// The title's loader for `img://` pictures looks in a texture dictionary. The menu also asks for the blurred screen
/// by name and without a dictionary, which the title has a separate function for.
pub unsafe extern "system" fn load_image(loader: usize, request: usize, url: *const usize) -> *mut c_void {
    let text = CStr::from_ptr(((*url & !3) + 12) as *const c_char);
    if text != c"img://0/-583927178" {
        return title_fn!(title::IMAGE, fn(usize, usize, *const usize) -> *mut c_void)(loader, request, url);
    }
    const BLUR: u32 = 0xdd31_fa76;
    let manager = *((loader + 0x18) as *const usize);
    let [width, height]: [i32; 2] = game().title_value(title::RENDER_SIZE);
    if manager == 0 || !(1..=8192).contains(&width) || !(1..=8192).contains(&height) {
        log!("no blur behind the menu: {width}x{height}, manager {manager:#x}");
        return std::ptr::null_mut();
    }
    let flags = *((request + 0x10) as *const u32);
    #[repr(C, align(16))]
    struct Area {
        origin: [f32; 2],
        size: [f32; 2],
    }
    let area = Area { origin: [0.0; 2], size: [width as f32, height as f32] };
    title_fn!(title::SPECIAL_IMAGE, fn(usize, u32, u32, *const Area) -> *mut c_void)(manager, BLUR, flags, &area)
}

/// The camera director's update, then the menu's changes to its result.
pub unsafe extern "system" fn update_camera(director: usize) {
    title_fn!(title::CAMERA_UPDATE, fn(usize))(director);
    menu_fn!(menu::CAMERA_FILTER, fn(usize))(director);
}
