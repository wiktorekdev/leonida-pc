//! The menu's files: settings, language, garages, outfits, favourites, locations and Spooner scenes.
//!
//! On the console a helper process next to the menu keeps them, and the menu asks for them through a mailbox. This
//! is that helper. Formats and limits are the console's, so files can be shared between the two.

mod locations;
mod records;
mod scene;
mod settings;
mod xml;

use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// What the menu gets back: a negative errno, or one of the helper's own codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error(pub i32);

impl Error {
    pub const NOT_FOUND: Self = Self(-2);
    /// The entry the menu asked for is no longer in the folder.
    pub const GONE: Self = Self(-3);
    pub const IO: Self = Self(-5);
    pub const TOO_MANY: Self = Self(-17);
    pub const INVALID: Self = Self(-22);
    pub const TOO_BIG: Self = Self(-27);
    pub const OUTSIDE: Self = Self(-33);
    pub const CRASHED: Self = Self(-37);
    pub const BAD_JSON: Self = Self(-86);
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        if error.kind() == ErrorKind::NotFound { Self::NOT_FOUND } else { Self::IO }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// First word of the menu's request blocks.
const MAGIC: u32 = u32::from_le_bytes(*b"LAG1");
const GARAGE_SIZE: usize = 0x4000;
const FAVORITES_SIZE: usize = 0x1910;
const AUTHOR: &str = "config/teleport_author.txt";
const FOLDERS: [&str; 13] = [
    "config",
    "lang",
    "logs",
    "data",
    "music",
    "player",
    "xml/teleports",
    "xml/outfits",
    "xml/garage",
    "xml/favorites",
    "xml/spooner/maps",
    "xml/spooner/vehicles",
    "tv/m3u",
];

/// The console's `/data/leonida` folder.
#[derive(Clone)]
pub struct Store {
    root: PathBuf,
}

impl Store {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let store = Self { root: root.into() };
        store.create_folders();
        store
    }

    /// The folder on PC behind a console path. The menu only uses `/data/leonida`.
    pub fn console_path(&self, path: &str) -> PathBuf {
        let inside = path.strip_prefix("/data/leonida").or(path.strip_prefix("/data")).unwrap_or(path);
        self.path(inside.trim_start_matches('/'))
    }

    pub fn path(&self, name: &str) -> PathBuf {
        // The names come from the menu or from this module, never from a shared file. Still, stay inside the root.
        let inside = Path::new(name).components().filter(|c| matches!(c, std::path::Component::Normal(_)));
        self.root.join(inside.collect::<PathBuf>())
    }

    fn create_folders(&self) {
        for folder in FOLDERS {
            let _ = fs::create_dir_all(self.path(folder));
        }
    }

    /// Writes through a temporary file, so a crash cannot leave half a file.
    fn save(&self, name: &str, data: &[u8]) -> Result<()> {
        let path = self.path(name);
        let mut temporary = path.clone().into_os_string();
        temporary.push(".tmp");
        if fs::write(&temporary, data).is_err() {
            self.create_folders();
            fs::write(&temporary, data)?;
        }
        Ok(fs::rename(&temporary, &path)?)
    }

    /// Reads a file of at most `limit` bytes.
    fn load(&self, name: &str, limit: usize) -> Result<Vec<u8>> {
        let mut data = Vec::new();
        fs::File::open(self.path(name))?.take(limit as u64 + 1).read_to_end(&mut data)?;
        if data.len() > limit { Err(Error::TOO_BIG) } else { Ok(data) }
    }

    fn remove(&self, name: &str) -> Result<()> {
        Ok(fs::remove_file(self.path(name))?)
    }

    fn exists(&self, name: &str) -> bool {
        self.path(name).exists()
    }

    /// The names of the XML files in a folder.
    fn xml_files(&self, folder: &str) -> Result<impl Iterator<Item = String>> {
        Ok(fs::read_dir(self.path(folder))?.take(2000).flatten().filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let xml = name.len() > 4 && !name.starts_with('.') && name.to_ascii_lowercase().ends_with(".xml");
            xml.then_some(name)
        }))
    }

    /// A file name `NAME_by_AUTHOR.xml` that is not taken.
    fn free_name(&self, folder: &str, name: &str, author: &str) -> Result<String> {
        let base = format!("{folder}/{name}_by_{author}");
        std::iter::once(format!("{base}.xml"))
            .chain((2..100).map(|n| format!("{base} ({n}).xml")))
            .find(|path| !self.exists(path))
            .ok_or(Error::TOO_MANY)
    }

    /// The name the player last signed a shared file with.
    fn author(&self) -> Name {
        self.load(AUTHOR, 64).map(|text| Name::from_bytes(&text)).unwrap_or_default()
    }

    fn remember_author(&self, author: &Name) {
        if author.as_bytes() != UNKNOWN {
            let _ = self.save(AUTHOR, author.as_bytes());
        }
    }
}

const UNKNOWN: &[u8] = b"unknown";

/// A name as the menu holds it: UTF-8, up to 31 bytes and zeros.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(transparent)]
struct Name([u8; 32]);

impl Name {
    /// Keeps whole characters, with control characters as spaces.
    fn from_bytes(text: &[u8]) -> Self {
        let mut name = Self::default();
        let mut length = 0;
        let text = &text[..text.iter().position(|&b| b == 0).unwrap_or(text.len())];
        for c in String::from_utf8_lossy(text).chars() {
            let c = match c {
                char::REPLACEMENT_CHARACTER => '?',
                c if c < '!' || c == '\x7f' => ' ',
                c => c,
            };
            if length + c.len_utf8() > 31 {
                break;
            }
            length += c.encode_utf8(&mut name.0[length..]).len();
        }
        name
    }

    /// The same name with anything the menu left in it cleaned up.
    fn clean(&self) -> Self {
        Self::from_bytes(&self.0)
    }

    fn or(self, fallback: &[u8]) -> Self {
        if self.is_empty() { Self::from_bytes(fallback) } else { self }
    }

    fn as_bytes(&self) -> &[u8] {
        &self.0[..self.0.iter().position(|&b| b == 0).unwrap_or(32)]
    }

    fn as_str(&self) -> &str {
        std::str::from_utf8(self.as_bytes()).unwrap_or("?")
    }

    fn is_empty(&self) -> bool {
        self.0[0] == 0
    }

    fn sort_key(&self) -> Vec<u8> {
        self.as_bytes().to_ascii_lowercase()
    }

    /// The name as part of a file name.
    fn for_file(&self, fallback: &str) -> String {
        let mut part = String::new();
        for c in self.as_str().chars() {
            match c {
                c if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') => part.push(c),
                ' ' if part.is_empty() || part.ends_with(' ') => {}
                ' ' => part.push(' '),
                _ if part.ends_with('_') => {}
                _ => part.push('_'),
            }
        }
        let part = part.trim_end();
        if part.is_empty() { fallback.to_owned() } else { part.to_owned() }
    }
}

/// `label 1`, `label 2` and so on, whichever is free.
fn numbered_name(label: &str, taken: impl Fn(&Name) -> bool) -> Name {
    (1..).map(|n| Name::from_bytes(format!("{label} {n}").as_bytes())).find(|name| !taken(name)).unwrap()
}

fn fnv1a(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5, |hash, &byte| (hash ^ byte as u32).wrapping_mul(0x0100_0193))
}

/// Answers the menu's requests. `log` gets what the player should be able to find in `leonida.log`.
pub struct Service {
    store: Store,
    log: fn(&str),
    /// Since when saved settings have been applied without the game going down.
    applied: Option<Instant>,
}

/// How long the game has to run before saved settings count as safe.
const SETTLED: Duration = Duration::from_secs(60);

impl Service {
    pub fn new(store: Store, log: fn(&str)) -> Self {
        Self { store, log, applied: None }
    }

    /// Handles operation `op` on the menu's buffer, of which it filled `length` bytes. Returns how many bytes of the
    /// buffer hold the answer.
    pub fn handle(&mut self, op: u32, buffer: &mut [u8], length: usize) -> Result<usize> {
        if length > buffer.len() {
            return Err(Error::INVALID);
        }
        // Odd operations read, even ones write. These two kinds are files the menu reads and writes as they are.
        let file = match op {
            1 | 2 => Some("config/outfits.cfg".to_owned()),
            3 | 4 => Some("config/garage.cfg".to_owned()),
            35..=52 => Some(format!("config/garage_{}.cfg", (op - 35) / 2 + 2)),
            _ => None,
        };
        if let Some(file) = file {
            if buffer.len() > GARAGE_SIZE {
                return Err(Error::INVALID);
            }
            return self.whole_file(&file, op % 2 == 1, buffer, length);
        }
        if buffer.len() < 16 || buffer[..4] != MAGIC.to_le_bytes() {
            return Err(Error::INVALID);
        }
        match op {
            5 => settings::language(&self.store, buffer, self.log),
            6..=9 => self.settings(op, buffer, length),
            10..=12 => locations::handle(&self.store, op, buffer, self.log),
            13..=16 => records::handle(&self.store, op, buffer, self.log),
            17 | 18 => {
                let rows = u16::from_le_bytes([buffer[8], buffer[9]]) as usize;
                let valid = op == 17 || &buffer[4..8] == b"FAV1" && length == 16 + 32 * rows;
                if buffer.len() != FAVORITES_SIZE || !valid {
                    return Err(Error::INVALID);
                }
                self.whole_file("config/favorites.cfg", op == 17, buffer, length)
            }
            _ => {
                (self.log)(&format!("files: operation {op} is not known"));
                Err(Error::INVALID)
            }
        }
    }

    fn whole_file(&self, name: &str, read: bool, buffer: &mut [u8], length: usize) -> Result<usize> {
        if !read {
            self.store.save(name, &buffer[..length])?;
            return Ok(length);
        }
        let data = self.store.load(name, buffer.len())?;
        buffer[..data.len()].copy_from_slice(&data);
        Ok(data.len())
    }

    /// Settings are applied when the game starts. A marker file exists while that has not proved safe: if it is still
    /// there next time, the game went down with these settings, and they stay off.
    fn settings(&mut self, op: u32, buffer: &mut [u8], length: usize) -> Result<usize> {
        match op {
            7 if length <= buffer.len() - 4 => settings::merge(&self.store, &buffer[4..4 + length]).map(|()| 0),
            7 => Err(Error::IO),
            8 => self.store.save(settings::FILE, b"{}\n").map(|()| 0),
            9 if self.store.exists(settings::APPLYING) => {
                let _ = self.store.remove(settings::APPLYING);
                let _ = settings::merge(&self.store, b"loadOnStart=false");
                (self.log)("settings: the game closed right after they were applied last time, so they are off now");
                Err(Error::CRASHED)
            }
            _ => {
                let found = settings::read(&self.store, buffer, self.log)?;
                if op == 9 && found.load_on_start && self.store.save(settings::APPLYING, b"").is_ok() {
                    self.applied = Some(Instant::now());
                }
                Ok(found.length)
            }
        }
    }

    /// To be called now and then.
    pub fn tick(&mut self) {
        if self.applied.is_some_and(|since| since.elapsed() > SETTLED) {
            self.applied = None;
            let _ = self.store.remove(settings::APPLYING);
        }
    }
}
