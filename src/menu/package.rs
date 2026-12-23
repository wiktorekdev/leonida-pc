//! The files packed inside `LeonidaLoader_v0.7.1.elf`.

use sha2::{Digest, Sha256};
use std::ops::Range;

pub const FILE_NAME: &str = "LeonidaLoader_v0.7.1.elf";
pub const SIZE: u64 = 35_256_624;
const SHA256: &str = "c9742632003c7fa05a2c5fd17c2bd7265b35b3653144b91c15c639babd41abbc";

const MENU: Range<usize> = part(10_924_384, 1_671_624);
/// In the order the menu numbers them.
const DATA: [Range<usize>; 4] = [
    part(12_596_016, 6_688_629), // animation names
    part(19_284_656, 2_276_864), // tables
    part(21_561_520, 647_136),   // spawn lists
    part(22_208_656, 131_280),   // models
];

const fn part(offset: usize, size: usize) -> Range<usize> {
    offset..offset + size
}

pub struct Package {
    bytes: Vec<u8>,
}

impl Package {
    /// Takes the loader's file. `None` when it is not the original v0.7.1.
    pub fn new(bytes: Vec<u8>) -> Option<Self> {
        let same = bytes.len() as u64 == SIZE && hex(&Sha256::digest(&bytes)) == SHA256;
        same.then_some(Self { bytes })
    }

    pub fn menu(&self) -> &[u8] {
        &self.bytes[MENU]
    }

    pub fn data(&self) -> [&[u8]; 4] {
        DATA.map(|range| &self.bytes[range])
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
