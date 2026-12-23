//! `config.json` and `language.json`.

use super::{Error, Result, Store, fnv1a};
use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde_json::value::RawValue;
use std::collections::BTreeMap;

pub const FILE: &str = "config/config.json";
pub const APPLYING: &str = "config/config.applying";
const LANGUAGE: &str = "lang/language.json";
const LIMIT: usize = 0x10_0000;
/// A translation may not drop these.
const NAMES: [&str; 4] = ["Leonida", "LEONIDA", "AlexZero", "goodfeelings"];

type Values = BTreeMap<String, Box<RawValue>>;

fn parse<'a, T: Deserialize<'a>>(name: &str, text: &'a [u8], log: fn(&str)) -> Result<T> {
    serde_json::from_slice(text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(text)).map_err(|error| {
        log(&format!("{name}: not valid JSON at line {}, column {}", error.line(), error.column()));
        Error::BAD_JSON
    })
}

fn load(store: &Store, log: fn(&str)) -> Result<Values> {
    let text = match store.load(FILE, LIMIT) {
        Err(Error::NOT_FOUND) => return Ok(Values::new()),
        text => text?,
    };
    if text.trim_ascii().is_empty() { Ok(Values::new()) } else { parse(FILE, &text, log) }
}

/// Puts `key=value` lines into the settings. The values are JSON already.
pub fn merge(store: &Store, lines: &[u8]) -> Result<()> {
    let mut values = load(store, |_| ())?;
    for line in String::from_utf8_lossy(lines).lines() {
        if let Some((key, value)) = line.split_once('=')
            && !key.is_empty()
            && let Ok(value) = RawValue::from_string(value.trim_end_matches('\0').to_owned())
        {
            values.insert(key.to_owned(), value);
        }
    }
    let mut text = serde_json::to_vec_pretty(&values).map_err(|_| Error::IO)?;
    text.push(b'\n');
    store.save(FILE, &text)
}

pub struct Found {
    pub length: usize,
    pub load_on_start: bool,
}

/// Writes `{count, 0}` and a `{hash of the key, value}` for each switch and number, sorted by hash.
pub fn read(store: &Store, buffer: &mut [u8], log: fn(&str)) -> Result<Found> {
    let mut pairs = Vec::new();
    let mut load_on_start = false;
    for (key, value) in load(store, log)? {
        let value = match value.get() {
            "true" => 1,
            "false" => 0,
            number => match number.parse::<f64>() {
                Ok(number) => number as i32,
                Err(_) => continue,
            },
        };
        load_on_start |= key == "loadOnStart" && value != 0;
        pairs.push((fnv1a(key.as_bytes()), value));
    }
    pairs.sort_unstable();
    let length = 8 + 8 * pairs.len();
    if length > buffer.len() {
        return Err(Error::TOO_BIG);
    }
    buffer[..8].copy_from_slice(&(pairs.len() as u64).to_le_bytes());
    for (slot, (hash, value)) in buffer[8..].as_chunks_mut::<8>().0.iter_mut().zip(pairs) {
        slot[..4].copy_from_slice(&hash.to_le_bytes());
        slot[4..].copy_from_slice(&value.to_le_bytes());
    }
    Ok(Found { length, load_on_start })
}

/// A JSON object of strings in file order, with repeated keys.
struct Strings(Vec<(String, String)>);

impl<'de> Deserialize<'de> for Strings {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct Entries;
        impl<'de> Visitor<'de> for Entries {
            type Value = Strings;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object of strings")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<Strings, A::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    entries.push(entry);
                }
                Ok(Strings(entries))
            }
        }
        deserializer.deserialize_map(Entries)
    }
}

/// Writes `{count, length}`, a `{hash of the English text, offset}` for each translation sorted by hash, then the
/// translations.
pub fn language(store: &Store, buffer: &mut [u8], log: fn(&str)) -> Result<usize> {
    let text = store.load(LANGUAGE, LIMIT)?;
    let Strings(entries) = parse(LANGUAGE, &text, log)?;
    let mut translations = BTreeMap::new();
    let mut dropped = 0;
    for (english, mut translation) in entries {
        if NAMES.iter().any(|name| english.contains(name) && !translation.contains(name)) {
            dropped += usize::from(!translation.is_empty());
            translation.clear();
        }
        if english.starts_with('_') {
            translation.clear();
        }
        // The menu takes the text as HTML.
        translations.entry(fnv1a(english.as_bytes())).or_insert(translation.replace('<', "(").replace('>', ")"));
    }
    translations.retain(|_, translation| !translation.is_empty());
    if dropped > 0 {
        log(&format!("{LANGUAGE}: {dropped} translations left out, they drop the menu's name"));
    }
    let mut index = Vec::new();
    let mut strings = Vec::new();
    for (hash, translation) in &translations {
        let offset = 8 + 8 * translations.len() + strings.len();
        index.extend(hash.to_le_bytes());
        index.extend((offset as u32).to_le_bytes());
        strings.extend(translation.as_bytes());
        strings.push(0);
    }
    let length = 8 + index.len() + strings.len();
    if length > buffer.len() {
        return Err(Error::TOO_BIG);
    }
    buffer[..4].copy_from_slice(&(translations.len() as u32).to_le_bytes());
    buffer[4..8].copy_from_slice(&(length as u32).to_le_bytes());
    buffer[8..8 + index.len()].copy_from_slice(&index);
    buffer[8 + index.len()..length].copy_from_slice(&strings);
    Ok(length)
}
