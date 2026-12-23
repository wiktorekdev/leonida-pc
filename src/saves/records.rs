//! Shared files other than locations: outfits, garage cars, favourite lists, Spooner maps and vehicle builds.

use super::scene::Scene;
use super::xml::{self, Element};
use super::{Error, MAGIC, Name, Result, Store, UNKNOWN, fnv1a, numbered_name};
use bytemuck::{Pod, Zeroable, allocation::pod_collect_to_vec, bytes_of, cast_slice, pod_read_unaligned};
use std::fmt::Write;

const LIST: usize = 200;
/// The menu's block: `{magic, count, bad files, total}`, a record, its items, the list, and for Spooner files a
/// scene.
const RECORD_AT: usize = 16;
const ITEMS_AT: usize = RECORD_AT + size_of::<Record>();
const LIST_AT: usize = 2152;
const SCENE_AT: usize = LIST_AT + LIST * size_of::<Record>();
const AUTHOR_IN_RECORD: usize = 32;
const KIND_IN_RECORD: usize = 0x53;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Outfit = 1,
    Car = 2,
    Favorites = 3,
    Map = 4,
    Build = 5,
}

impl Kind {
    fn from_byte(byte: u8) -> Option<Self> {
        [Self::Outfit, Self::Car, Self::Favorites, Self::Map, Self::Build].into_iter().find(|&k| k as u8 == byte)
    }

    fn folder(self) -> &'static str {
        match self {
            Self::Outfit => "xml/outfits",
            Self::Car => "xml/garage",
            Self::Favorites => "xml/favorites",
            Self::Map => "xml/spooner/maps",
            Self::Build => "xml/spooner/vehicles",
        }
    }

    pub fn root(self) -> &'static str {
        match self {
            Self::Outfit => "Outfit",
            Self::Car | Self::Build => "Vehicle",
            Self::Favorites => "Favorites",
            Self::Map => "SpoonerPlacements",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Outfit => "Outfit",
            Self::Car => "Car",
            Self::Favorites => "Favorites",
            Self::Map => "Map",
            Self::Build => "Build",
        }
    }

    fn is_scene(self) -> bool {
        matches!(self, Self::Map | Self::Build)
    }

    /// How many entries a file may hold.
    fn limit(self) -> usize {
        match self {
            Self::Car => 250,
            Self::Outfit | Self::Favorites => 255,
            Self::Map | Self::Build => Scene::ENTRIES,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct Record {
    pub name: Name,
    pub author: Name,
    pub model: u64,
    /// The ready outfit that an outfit builds on.
    base: u32,
    /// Hash of the content.
    checksum: u32,
    pub count: u16,
    neon: u8,
    kind: u8,
    zero: u32,
}

/// An item's hash and variant, or the halves of a 64-bit model.
type Item = [u32; 2];

#[derive(Clone, PartialEq)]
enum Content {
    Items(Vec<Item>),
    Scene(Box<Scene>),
}

impl Content {
    fn checksum(&self) -> u32 {
        match self {
            Self::Items(items) => fnv1a(cast_slice(items)),
            Self::Scene(scene) => scene.checksum(),
        }
    }
}

struct Found {
    path: String,
    record: Record,
    content: Content,
    /// What was wrong with entries that were left out.
    left_out: Option<String>,
}

fn read(kind: Kind, text: &str) -> std::result::Result<(Record, Content, Option<String>), String> {
    let elements = xml::parse(text)?;
    let root = elements.iter().find(|e| e.name == kind.root()).ok_or_else(|| format!("no <{}>", kind.root()))?;
    let name = |attribute| Name::from_bytes(root.attribute(attribute).unwrap_or_default().as_bytes());
    let mut record = Record { name: name("name"), author: name("author"), kind: kind as u8, ..Zeroable::zeroed() };
    let mut left_out = None;
    let content = if kind.is_scene() {
        let (scene, problem) = Scene::from_element(kind, root)?;
        left_out = problem;
        record.count = scene.count as u16;
        if kind == Kind::Build {
            record.model = scene.entries[0].model;
        }
        Content::Scene(scene)
    } else {
        let number = |attribute, max| match root.attribute(attribute) {
            Some(text) => xml::integer(text, max).ok_or_else(|| format!("bad {attribute}")),
            None => Ok(0),
        };
        match kind {
            Kind::Outfit => record.base = number("base", u32::MAX as u64)? as u32,
            Kind::Car => record.neon = number("neon", u8::MAX as u64)? as u8,
            _ => {}
        }
        if kind != Kind::Favorites {
            record.model = number("model", u64::MAX)?;
            if record.model == 0 {
                return Err("no model".into());
            }
        }
        let items = read_items(kind, root)?;
        record.count = items.len() as u16;
        Content::Items(items)
    };
    record.checksum = content.checksum();
    Ok((record, content, left_out))
}

fn read_items(kind: Kind, root: &Element) -> std::result::Result<Vec<Item>, &'static str> {
    let (name, max) = match kind {
        Kind::Outfit => ("Item", u32::MAX as u64),
        Kind::Car => ("Part", u32::MAX as u64),
        _ => ("Model", u64::MAX),
    };
    let mut items = Vec::new();
    for element in root.named(name) {
        let hash = element.attribute("hash").and_then(|text| xml::integer(text, max)).filter(|&hash| hash != 0);
        let hash = hash.ok_or("an entry has no valid hash")?;
        let second = match (kind, element.attribute("variant")) {
            (Kind::Outfit, Some(text)) => xml::integer(text, max).ok_or("bad variant")? as u32,
            _ => (hash >> 32) as u32,
        };
        items.push([hash as u32, second]);
    }
    if items.len() > kind.limit() { Err("too many entries") } else { Ok(items) }
}

fn write(record: &Record, content: &Content) -> String {
    let kind = Kind::from_byte(record.kind).unwrap();
    let (name, author) = (xml::escape(record.name.as_str()), xml::escape(record.author.as_str()));
    let mut text = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- Leonida {}. To share it, copy this file into {} -->\n\
         <{} version=\"1\" name=\"{name}\" author=\"{author}\"",
        kind.label().to_lowercase(),
        kind.folder(),
        kind.root(),
    );
    match content {
        Content::Items(items) => {
            if kind != Kind::Favorites {
                let _ = write!(text, " model=\"0x{:016X}\"", record.model);
            }
            if record.base != 0 {
                let _ = write!(text, " base=\"0x{:08X}\"", record.base);
            }
            if record.neon != 0 {
                let _ = write!(text, " neon=\"{}\"", record.neon);
            }
            text.push_str(">\n");
            for [low, high] in items {
                let _ = match kind {
                    Kind::Outfit => writeln!(text, "  <Item hash=\"0x{low:08X}\" variant=\"0x{high:08X}\"/>"),
                    Kind::Car => writeln!(text, "  <Part hash=\"0x{low:08X}\"/>"),
                    _ => writeln!(text, "  <Model hash=\"0x{high:08X}{low:08X}\"/>"),
                };
            }
        }
        Content::Scene(scene) => {
            text.push_str(">\n");
            scene.write(kind, &mut text);
        }
    }
    let _ = writeln!(text, "</{}>", kind.root());
    text
}

fn load(store: &Store, kind: Kind, name: &str) -> std::result::Result<Found, String> {
    let limit = if kind.is_scene() { 0x6_0000 } else { 0x1_0000 };
    let path = format!("{}/{name}", kind.folder());
    let bytes = store.load(&path, limit).map_err(|error| match error {
        Error::TOO_BIG => format!("over {} KB", limit >> 10),
        _ => "not readable".into(),
    })?;
    let (mut record, content, left_out) = read(kind, &String::from_utf8_lossy(&bytes))?;
    record.name = record.name.or(&name.as_bytes()[..name.len() - 4]);
    Ok(Found { path, record, content, left_out })
}

#[derive(Default)]
struct Listing {
    records: Vec<Record>,
    bad_files: usize,
    first_bad: String,
}

fn list(store: &Store, kind: Kind) -> Result<Listing> {
    let mut listing = Listing::default();
    for name in store.xml_files(kind.folder())? {
        match load(store, kind, &name) {
            Ok(found) => listing.records.push(found.record),
            Err(problem) => {
                if listing.bad_files == 0 {
                    listing.first_bad = format!("{name}: {problem}");
                }
                listing.bad_files += 1;
            }
        }
    }
    listing.records.sort_by_cached_key(|r| (r.name.sort_key(), r.author.sort_key()));
    Ok(listing)
}

fn find(store: &Store, kind: Kind, wanted: &Record) -> Result<Found> {
    let key = |r: &Record| (r.name, r.author, r.model, r.count, r.checksum);
    store
        .xml_files(kind.folder())?
        .filter_map(|name| load(store, kind, &name).ok())
        .find(|found| key(&found.record) == key(wanted))
        .ok_or(Error::GONE)
}

/// Writes a new file, unless the same thing is there already.
fn add(store: &Store, kind: Kind, mut record: Record, content: &Content) -> Result<(Option<String>, Record)> {
    record.name = record.name.clean();
    record.author = record.author.clean().or(UNKNOWN);
    record.checksum = content.checksum();
    record.zero = 0;
    if kind != Kind::Outfit {
        record.base = 0;
    }
    if kind != Kind::Car {
        record.neon = 0;
    }
    if matches!(kind, Kind::Favorites | Kind::Map) {
        record.model = 0;
    }
    if record.name.is_empty() {
        let known = list(store, kind)?.records;
        record.name = numbered_name(kind.label(), |name| known.iter().any(|r| r.name == *name));
    } else if let Ok(found) = find(store, kind, &record)
        && found.record == record
        && found.content == *content
    {
        return Ok((None, record));
    }
    let (name, author) = (record.name.for_file(kind.label()), record.author.for_file("unknown"));
    let path = store.free_name(kind.folder(), &name, &author)?;
    store.save(&path, write(&record, content).as_bytes())?;
    Ok((Some(path), record))
}

/// What the menu wants saved, checked.
fn content(kind: Kind, record: &Record, block: &[u8]) -> Result<Content> {
    let count = record.count as usize;
    if count > kind.limit() || record.model == 0 && matches!(kind, Kind::Outfit | Kind::Car | Kind::Build) {
        return Err(Error::INVALID);
    }
    if kind.is_scene() {
        let mut scene: Box<Scene> = bytemuck::allocation::zeroed_box();
        bytemuck::bytes_of_mut(&mut *scene).copy_from_slice(&block[SCENE_AT..]);
        let same = scene.count as usize == count && (kind == Kind::Map || scene.entries[0].model == record.model);
        return if same && scene.repair(kind) { Ok(Content::Scene(scene)) } else { Err(Error::INVALID) };
    }
    let items: Vec<Item> = pod_collect_to_vec(&block[ITEMS_AT..][..count * size_of::<Item>()]);
    let valid = |[low, high]: &Item| *low != 0 || kind == Kind::Favorites && *high != 0;
    if items.iter().all(valid) { Ok(Content::Items(items)) } else { Err(Error::INVALID) }
}

/// Operations 13 list, 14 read one, 15 save, 16 delete. All but 14 answer with the new list.
pub fn handle(store: &Store, op: u32, block: &mut [u8], log: fn(&str)) -> Result<usize> {
    let record = block.get(RECORD_AT..ITEMS_AT).ok_or(Error::INVALID)?;
    let record: Record = pod_read_unaligned(record);
    let kind = Kind::from_byte(record.kind).ok_or(Error::INVALID)?;
    if block.len() != SCENE_AT + if kind.is_scene() { size_of::<Scene>() } else { 0 } {
        return Err(Error::INVALID);
    }
    match op {
        14 => {
            let found = find(store, kind, &record)?;
            log(&format!("files: read {}", found.path));
            if let Some(problem) = found.left_out {
                log(&format!("files: {}: {problem}", found.path));
            }
            block[RECORD_AT..ITEMS_AT].copy_from_slice(bytes_of(&found.record));
            return Ok(match found.content {
                Content::Items(items) => {
                    let items: &[u8] = cast_slice(&items);
                    block[ITEMS_AT..][..items.len()].copy_from_slice(items);
                    ITEMS_AT + items.len()
                }
                Content::Scene(scene) => {
                    block[SCENE_AT..].copy_from_slice(bytes_of(&*scene));
                    block.len()
                }
            });
        }
        15 => {
            let content = content(kind, &record, block)?;
            let (path, saved) = add(store, kind, record, &content)?;
            store.remember_author(&saved.author);
            match path {
                Some(path) => log(&format!("files: wrote {path}")),
                None => log(&format!("files: {} is saved already", saved.name.as_str())),
            }
        }
        16 => {
            let found = find(store, kind, &record)?;
            store.remove(&found.path)?;
            log(&format!("files: deleted {}", found.path));
        }
        _ => {}
    }
    let mut listing = list(store, kind)?;
    if listing.bad_files > 0 {
        log(&format!("files: {} skipped in {}, the first is {}", listing.bad_files, kind.folder(), listing.first_bad));
    }
    let total = listing.records.len();
    listing.records.truncate(LIST);
    let count = listing.records.len();
    block[..16].copy_from_slice(bytes_of(&[MAGIC, count as u32, listing.bad_files as u32, total as u32]));
    block[RECORD_AT..ITEMS_AT].fill(0);
    block[RECORD_AT + KIND_IN_RECORD] = kind as u8;
    block[RECORD_AT + AUTHOR_IN_RECORD..][..32].copy_from_slice(bytes_of(&store.author()));
    let list: &[u8] = cast_slice(&listing.records);
    block[LIST_AT..][..list.len()].copy_from_slice(list);
    Ok(LIST_AT + list.len())
}

const _: () = assert!(size_of::<Record>() == 88 && size_of::<Scene>() == 15136);
