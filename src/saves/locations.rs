//! Saved teleport locations, a file each in `xml/teleports`.

use super::xml::{self, Element};
use super::{Error, MAGIC, Name, Result, Store, UNKNOWN, numbered_name};
use bytemuck::{Pod, Zeroable, bytes_of, cast_slice, pod_read_unaligned};
use std::fmt::Write;
use std::ops::Range;

const FOLDER: &str = "xml/teleports";
/// v0.5 kept all of them in one file.
const OLD_FILE: &str = "xml/teleports.xml";
const LIST: usize = 200;
const FILE_LIMIT: usize = 0x1_0000;
/// The menu's block: `{magic, count, bad files, total}`, the request, the player's name, then the list.
const BLOCK: usize = LIST_AT + LIST * size_of::<Location>();
const REQUEST_AT: usize = 16;
const AUTHOR_AT: usize = 64;
const LIST_AT: usize = 96;
/// Stands for "no heading".
const NO_HEADING: f32 = 1e9;

#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
#[repr(C)]
struct Location {
    x: f32,
    y: f32,
    z: f32,
    /// Degrees in files, radians in the menu.
    heading: f32,
    name: Name,
    author: Name,
}

impl Location {
    fn on_map(&self) -> bool {
        self.x.abs() <= 12_000.0 && self.y.abs() <= 12_000.0 && (-200.0..=3000.0).contains(&self.z)
    }

    fn from_element(element: &Element) -> Option<Self> {
        let number = |name| element.attribute(name).and_then(xml::float).filter(|n| n.abs() <= 100_000.0);
        let text = |name| Name::from_bytes(element.attribute(name).unwrap_or_default().as_bytes());
        let heading = if element.attribute("heading").is_some() { number("heading")? } else { NO_HEADING };
        let location = Self {
            x: number("x")?,
            y: number("y")?,
            z: number("z")?,
            heading,
            name: text("name"),
            author: text("author"),
        };
        location.on_map().then_some(location)
    }
}

#[derive(Default)]
struct File {
    locations: Vec<(Location, Range<usize>)>,
    bad: usize,
}

fn read(text: &str) -> std::result::Result<File, &'static str> {
    fn collect(elements: &[Element], file: &mut File) {
        for element in elements {
            if element.name != "Location" {
                collect(&element.children, file);
            } else if let Some(mut location) = Location::from_element(element) {
                if location.name.is_empty() {
                    location.name = Name::from_bytes(format!("Location {}", file.locations.len() + 1).as_bytes());
                }
                file.locations.push((location, element.span.clone()));
            } else {
                file.bad += 1;
            }
        }
    }
    let mut file = File::default();
    collect(&xml::parse(text)?, &mut file);
    Ok(file)
}

fn load(store: &Store, path: &str) -> std::result::Result<(String, File), &'static str> {
    let bytes =
        store.load(path, FILE_LIMIT).map_err(|e| if e == Error::TOO_BIG { "over 64 KB" } else { "not readable" })?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let file = read(&text)?;
    Ok((text, file))
}

#[derive(Default)]
struct Listing {
    locations: Vec<Location>,
    bad_files: usize,
    first_bad: String,
}

fn list(store: &Store) -> Result<Listing> {
    let mut listing = Listing::default();
    for name in store.xml_files(FOLDER)? {
        let problem = match load(store, &format!("{FOLDER}/{name}")) {
            Ok((_, file)) => {
                listing.locations.extend(file.locations.iter().map(|(location, _)| location));
                match (file.locations.is_empty(), file.bad) {
                    (_, 1..) => Some("a <Location> is not understood"),
                    (true, 0) => Some("no <Location>"),
                    (false, 0) => None,
                }
            }
            Err(problem) => Some(problem),
        };
        if let Some(problem) = problem {
            if listing.bad_files == 0 {
                listing.first_bad = format!("{name}: {problem}");
            }
            listing.bad_files += 1;
        }
    }
    listing.locations.sort_by_cached_key(|l| (l.name.sort_key(), l.author.sort_key()));
    Ok(listing)
}

fn add(store: &Store, mut location: Location) -> Result<(String, Location)> {
    if !location.on_map() {
        return Err(Error::OUTSIDE);
    }
    location.name = location.name.clean();
    location.author = location.author.clean().or(UNKNOWN);
    if location.name.is_empty() {
        let known = list(store)?.locations;
        location.name = numbered_name("Location", |name| known.iter().any(|l| l.name == *name));
    }
    let path = store.free_name(FOLDER, &location.name.for_file("Location"), &location.author.for_file("unknown"))?;
    let mut text = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!-- Leonida saved location. To share it, copy this file into xml/teleports -->\n\
         <Teleports version=\"2\">\n  <Location name=\"{}\" author=\"{}\" x=\"{:.2}\" y=\"{:.2}\" z=\"{:.2}\"",
        xml::escape(location.name.as_str()),
        xml::escape(location.author.as_str()),
        location.x,
        location.y,
        location.z,
    );
    if location.heading != NO_HEADING {
        let _ = write!(text, " heading=\"{:.1}\"", location.heading);
    }
    text.push_str("/>\n</Teleports>\n");
    store.save(&path, text.as_bytes())?;
    Ok((path, location))
}

fn delete(store: &Store, wanted: &Location) -> Result<String> {
    for name in store.xml_files(FOLDER)? {
        let path = format!("{FOLDER}/{name}");
        let Ok((mut text, file)) = load(store, &path) else { continue };
        let same = |l: &Location| {
            (l.x, l.y, l.z, l.name, l.author) == (wanted.x, wanted.y, wanted.z, wanted.name, wanted.author)
        };
        let Some((_, span)) = file.locations.iter().find(|(location, _)| same(location)) else { continue };
        if file.locations.len() == 1 {
            store.remove(&path)?;
        } else {
            text.replace_range(whole_lines(&text, span.clone()), "");
            store.save(&path, text.as_bytes())?;
        }
        return Ok(path);
    }
    Err(Error::GONE)
}

/// Widens a range to whole lines when nothing else is on them.
fn whole_lines(text: &str, range: Range<usize>) -> Range<usize> {
    let blank = |c: char| matches!(c, ' ' | '\t' | '\r');
    let start = text[..range.start].trim_end_matches(blank).len();
    let after = text[range.end..].trim_start_matches(blank);
    let end = text.len() - after.len();
    if (start == 0 || text[..start].ends_with('\n')) && (after.is_empty() || after.starts_with('\n')) {
        start..(end + 1).min(text.len())
    } else {
        range
    }
}

/// Moves the locations out of v0.5's single file.
fn migrate(store: &Store, log: fn(&str)) {
    let Ok((_, file)) = load(store, OLD_FILE) else { return };
    let kept = format!("{OLD_FILE}.migrated");
    if std::fs::rename(store.path(OLD_FILE), store.path(&kept)).is_ok() {
        let moved = file.locations.iter().filter(|(location, _)| add(store, *location).is_ok()).count();
        log(&format!("locations: {moved} moved into {FOLDER}, the old file is kept as {kept}"));
    }
}

/// Operations 10 list, 11 add, 12 delete. All answer with the new list.
pub fn handle(store: &Store, op: u32, block: &mut [u8], log: fn(&str)) -> Result<usize> {
    if block.len() != BLOCK {
        return Err(Error::INVALID);
    }
    migrate(store, log);
    let mut request: Location = pod_read_unaligned(&block[REQUEST_AT..][..size_of::<Location>()]);
    if op == 11 {
        // The menu sends radians, and anything outside a turn when there is no heading.
        request.heading =
            if request.heading.abs() <= 7.0 { request.heading.to_degrees().rem_euclid(360.0) } else { NO_HEADING };
        let (path, saved) = add(store, request)?;
        store.remember_author(&saved.author);
        log(&format!("locations: wrote {path}"));
    } else if op == 12 {
        let path = delete(store, &request)?;
        log(&format!("locations: deleted one from {path}"));
    }
    let mut listing = list(store)?;
    if listing.bad_files > 0 {
        log(&format!("locations: {} files with problems, the first is {}", listing.bad_files, listing.first_bad));
    }
    let total = listing.locations.len();
    listing.locations.truncate(LIST);
    for location in listing.locations.iter_mut().filter(|l| l.heading != NO_HEADING) {
        location.heading = location.heading.to_radians();
    }
    let count = listing.locations.len();
    block[..16].copy_from_slice(bytes_of(&[MAGIC, count as u32, listing.bad_files as u32, total as u32]));
    block[REQUEST_AT..LIST_AT].fill(0);
    block[AUTHOR_AT..LIST_AT].copy_from_slice(bytes_of(&store.author()));
    let list: &[u8] = cast_slice(&listing.locations);
    block[LIST_AT..][..list.len()].copy_from_slice(list);
    Ok(LIST_AT + list.len())
}
