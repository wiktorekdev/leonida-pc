//! Loads the menu's ELF the way the console does.

use crate::addresses::{MENU_BASE, menu};
use sha2::{Digest, Sha256};

const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const DT_RELRSZ: u64 = 35;
const DT_RELR: u64 = 36;

pub(crate) fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

pub(crate) fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}

/// The image as mapped, before relocation: file offsets become addresses.
pub fn load(elf: &[u8]) -> Vec<u8> {
    let mut image = Vec::new();
    for (kind, header) in program_headers(elf) {
        if kind != PT_LOAD {
            continue;
        }
        let (offset, address) = (u64_at(header, 8) as usize, u64_at(header, 16) as usize);
        let (in_file, in_memory) = (u64_at(header, 32) as usize, u64_at(header, 40) as usize);
        image.resize(image.len().max(address + in_memory), 0);
        image[address..address + in_file].copy_from_slice(&elf[offset..offset + in_file]);
    }
    image
}

/// Applies the packed relative relocations (RELR) for `MENU_BASE`.
pub fn relocate(elf: &[u8], image: &mut [u8]) {
    let dynamic = program_headers(elf).find(|h| h.0 == PT_DYNAMIC).map(|h| u64_at(h.1, 16) as usize);
    let Some(mut at) = dynamic else { return };
    let (mut table, mut size) = (0, 0);
    while u64_at(image, at) != 0 {
        match u64_at(image, at) {
            DT_RELR => table = u64_at(image, at + 8) as usize,
            DT_RELRSZ => size = u64_at(image, at + 8) as usize,
            _ => {}
        }
        at += 16;
    }
    let mut next = 0;
    for entry in (table..table + size).step_by(8) {
        let entry = u64_at(image, entry);
        if entry & 1 == 0 {
            add_base(image, entry as usize);
            next = entry as usize + 8;
        } else {
            for bit in 0..63 {
                if entry >> (bit + 1) & 1 != 0 {
                    add_base(image, next + bit * 8);
                }
            }
            next += 63 * 8;
        }
    }
}

fn add_base(image: &mut [u8], at: usize) {
    let value = u64_at(image, at) + MENU_BASE;
    image[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

fn program_headers(elf: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    let table = u64_at(elf, 32) as usize;
    let count = u16::from_le_bytes([elf[56], elf[57]]) as usize;
    elf[table..table + 56 * count].as_chunks::<56>().0.iter().map(|h| (u32_at(h, 0), &h[..]))
}

/// The proof the menu wants from its loader that the file was checked: the hash of the read-only data, 16 bytes
/// of the seal and the hash of the code. `None` when the image does not match its seal.
pub fn seal_record(image: &[u8]) -> Option<[u8; 88]> {
    let seal = &image[menu::SEAL..menu::SEAL + 0x1e8];
    let sealed = Sha256::digest(&image[menu::SEALED]);
    let text = Sha256::digest(&image[..menu::TEXT_SIZE]);
    if &seal[..4] != b"SEAL" || seal[8..40] != sealed[..] || seal[0x1c8..] != text[..] {
        return None;
    }
    let mut record = [0; 88];
    record[..4].copy_from_slice(b"TEST");
    record[4] = 7;
    record[8..40].copy_from_slice(&sealed);
    record[40..56].copy_from_slice(&seal[40..56]);
    record[56..].copy_from_slice(&text);
    Some(record)
}
