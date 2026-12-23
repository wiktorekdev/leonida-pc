//! Rewrites the menu's code for the Xbox game.
//!
//! The menu is position dependent code for the PS5 game: it holds game addresses as 32-bit operands. Calls are
//! pointed at thunks in the low block, which is reachable with 32 bits. Data needs a 64-bit address, so an
//! instruction that uses one is moved to a code cave, where there is room for it. Structures that differ between
//! the two builds get their field offsets changed.

use super::map::{Adapter, Map, Target};
use super::pages;
use super::thunks::{MARKER, Thunks, marker_at};
use crate::addresses::{AUTHOR_SLOT, CAMERA_SLOT, CAVE_BASE, MENU_BASE, low, menu, ps5, title};
use iced_x86::code_asm::*;
use iced_x86::{
    Code, Decoder, DecoderOptions, FlowControl, IcedError, Instruction, InstructionInfoFactory, MemoryOperand,
    Mnemonic, OpKind, Register,
};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Bytes to write over the menu image.
#[derive(Clone, Debug)]
pub struct Edit {
    pub offset: u32,
    pub bytes: Vec<u8>,
}

impl Edit {
    pub fn new(offset: usize, bytes: Vec<u8>) -> Self {
        Self { offset: offset as u32, bytes }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Menu,
    Cave,
    Low,
}

/// An address that is only known once the game runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
    /// Offset in the low block, as the 32-bit operand of a call or as a pointer.
    Low32(u32),
    Low(u32),
    /// The same for a native's handler: the menu's invoker adds the console's image base.
    NativeLow32(u32),
    NativeLow(u32),
    Title(u32),
    /// Offset in the zeroed area behind game data without a counterpart.
    Unmapped(u32),
    Adapter(Adapter),
}

#[derive(Clone, Copy, Debug)]
pub struct Fixup {
    pub place: Place,
    pub offset: u32,
    pub value: Value,
}

pub struct Port {
    pub edits: Vec<Edit>,
    pub cave: Vec<u8>,
    pub low: Vec<u8>,
    pub fixups: Vec<Fixup>,
    /// PS5 addresses of game functions without an Xbox counterpart, by bit in the low block.
    pub missing: Vec<u64>,
    /// Offset in the low block of the title's movie acquisition, for the menu's hook chain.
    pub acquire: u32,
    /// Operands that hold a PS5 address and were left alone.
    pub unhandled: Vec<u32>,
}

/// A field or constant that differs in the Xbox build.
struct Change {
    sites: &'static [u32],
    part: Part,
    from: i64,
    to: i64,
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Displacement,
    Immediate,
}

const fn field(sites: &'static [u32], from: i64, to: i64) -> Change {
    Change { sites, part: Part::Displacement, from, to }
}

const fn constant(sites: &'static [u32], from: i64, to: i64) -> Change {
    Change { sites, part: Part::Immediate, from, to }
}

/// How the functions begin that are hooked: push rbp; mov rbp, rsp; push r15, r14.
const PROLOGUE: [u8; 8] = [0x55, 0x48, 0x89, 0xe5, 0x41, 0x57, 0x41, 0x56];

/// Start of the wanted history's entries: 1ACFBC0 returns entry i at +16 + i * 384.
const HISTORY: i64 = 0x5fb0 + 16;

const CHANGES: &[Change] = &[
    // Parameter metadata sits behind a pointer at +70. The menu's walk over 12-byte records stays.
    field(&[0x2c008], 0xf0, 0xe8),
    field(&[0x2c023], 0x20, 0x70),
    // Group virtual methods at +248 read the source ids at +c0 or +c4.
    constant(&[0x9f898], 0xb4, 0xc0),
    constant(&[0x9f8bd], 0xb8, 0xc4),
    // Area rows begin at 1428. 38A190 scans the same priority order and tests the flag at 15AC.
    field(&[0x27f37, 0xcf23d], 0x1408, 0x1428),
    field(&[0xcf22d], 0x158c, 0x15ac),
    field(&[0xcf248], 0x1420, 0x1440),
    // 37D880 and 3D3B2B0 read the array that 35C43B0 uses.
    field(&[0x8af78, 0x8b198, 0x8b361], 0x848, 0x858),
    field(&[0x8b19f, 0x8b35b], 0x844, 0x854),
    // Property list, count, capacity and initialized flag (4DD9C90).
    field(&[0x2cb06], 0x1ee, 0x1f6),
    field(&[0x2cb13], 0x1c0, 0x1c8),
    field(&[0x2cb4e], 0x1c8, 0x1d0),
    field(&[0x2cb74], 0x1ca, 0x1d2),
    // Wanted component. 081740 selects a 480-byte record at 56f0. 1ABE680 initializes its two appearance blocks
    // and the vehicle snapshot.
    field(&[0x165ed, 0xc15f3], 0x56e0, 0x5710),
    field(&[0x16604], 0x5740, 0x5770),
    field(&[0x167f4, 0x16983, 0x169b0, 0xc1641], 0x573e, 0x576e),
    field(&[0x164b3], 0x57a0, 0x57d0),
    field(&[0x166ca, 0x1670a, 0x16830, 0x169d6], 0x57e0, 0x5810),
    field(&[0x15dae, 0x16210, 0x179ad], 0x5894, 0x58c4),
    field(&[0x16547, 0x16621, 0x16721, 0x16846, 0xc16e3], 0x5f81, 0x5fb1),
    constant(&[0x16808, 0x169b9], 0x56e0, 0x5710),
    // Its history is selected by 1ABE5E0. 3013BF0 and 3022D00 identify the fields of an entry.
    constant(&[0x16635], 0x5f98, HISTORY + 16),
    field(&[0x16745], 0x6038, HISTORY + 176),
    field(&[0xc170c], 0x6068, HISTORY + 224),
    field(&[0xc1717], 0x60da, HISTORY + 348),
    field(&[0xc1722], 0x60db, HISTORY + 349),
    field(&[0x16570], 0x5f6b, HISTORY + 349 - 384), // one stride before the first partner byte
    field(&[0x1659f, 0x165af], -0x73, 224 - 349),
    constant(&[0x1657d, 0x16653, 0x16739, 0x1674d, 0xc16f5, 0xc173d], 368, 384),
    constant(&[0x165c6], -368, -384),
    // Mod and colour definitions carry the lookup hash at +20: 4AADAE3 and 4AADBFF compare it in the two
    // registries. Vehicle mod component entries do the same (lookup 30, 3D1E9B0).
    field(
        &[
            0x89e92, 0x2a01a, 0x1c02a, 0x1c1ec, 0x1c5da, 0x58e79, 0x58e90, 0x9d858, 0x9dff5, 0x9e172, 0x9e200, 0x9e2a4,
            0x9e3cd, 0x9e6f2, 0x8ac93, 0xc54ec, 0xc5651, 0xc56f5, 0xc5869, 0x8b325, 0xd222f, 0xea747, 0x9def1, 0x8ada2,
            0xc6dc7,
        ],
        0x1c,
        0x20,
    ),
    field(&[0xc0c37], 0x10, 0),    // item rows are sorted by the primary hash at +0 (B1ED80)
    field(&[0x9d941], 0x10, 0x14), // second reflected field of 84F5099B and C328E66E
    // State table (A00F00).
    field(&[0xd6552, 0xd65ac], 0x6628, 0x67b8),
    field(&[0xd655c], 0x6630, 0x67c0),
    // Focus index, previous values, definition and displayed value.
    field(&[0xbf51d], 0x54, 0x44),
    field(&[0xbf5ef], 0x48, 0x38),
    field(&[0xbf5f4], 0x50, 0x40),
    field(&[0xbf720], 0x70, 0x60),
    field(&[0xbf759], 0x50, 0x40),
    // Capacity query: count and entries.
    field(&[0xc6d6b], 0x110, 0x118),
    field(&[0xc6d79], 0x108, 0x110),
    // The camera director's update slot is one pointer earlier.
    field(&[0x2750c], 0x1a_6d60 - 0x2_7513, 0x1a_6d58 - 0x2_7513),
    // Structures read through an unrelated base plus a large displacement: `SPLIT` puts their real address in the
    // base, so the displacement goes.
    field(&[0x10359], 0x17c_a390, 0),
    field(&[0x64251], 0x238_5970, 0),
    field(&[0xb6d1], 0x217_edb0, 0),
    field(&[0xd890], 0x217_ed40, -0x70),
];

/// Instructions that load a base for `base + large displacement`, with the address meant.
const SPLIT: &[(u32, u64)] =
    &[(0x1033e, 0xafa_b480 + 0x17c_a390), (0x6423b, 0xa3e_fea0 + 0x238_5970), (0xb6b7, 0xafa_b480 + 0x217_edb0)];

/// Hashes and ids that look like PS5 addresses.
const LITERALS: &[(u32, u64)] = &[
    (0x405a7, 0xe83_633c),
    (0x40e8a, 0xe83_633c),
    (0x449d6, 0xe83_633c),
    (0xaa0fc, 0xe83_633c),
    (0xdfc9c, 0x985_827f),
    (0xe074b, 0x985_827f),
    (0xe1047, 0x985_827f),
    (0xe1172, 0x985_827f),
    (0xe1467, 0x985_827f),
    (0xe1849, 0x985_827f),
    (0xc0ba7, 0xc6e_5db4),
    (0xe220b, 0xd10_9c91), // joaat("toggle_character")
    (0xe2337, 0xc8d_8754), // joaat("activity_completed")
    (0x14aa9, 0xa04_3c43), // with the constant before it, the hash 0xc9843c43
    (0x1b0fc, 0xafa_b480), // with the displacement after it, a hash
];

/// Tables of handlers in the sealed read-only data, and the `lea` instructions that refer to them. The menu gets
/// copies whose entries can be called.
const HANDLER_TABLES: &[(usize, usize, &[u32])] = &[
    (0x12_eea0, 4, &[0x67798]),
    (0x16_8cf0, 3, &[0x67945]),
    (0x16_5970, 3, &[0xa5c2, 0xe5fe]),
    (0x15_eff0, 5, &[0xafce4]),
];

/// Virtual calls on objects that may belong to the title.
const VIRTUAL_CALLS: &[u32] = &[
    0x29ab0, 0x2381c, 0x37e9b, 0x6e4ae, 0x6ed7f, 0x6efd5, 0x6f07f, 0x6f213, 0x77e1d, 0x82131, 0xf6ed2, 0xf6eeb,
    0xf7263, 0xf72d3, 0xf7975, 0x9215a, 0x9be75, 0x9d450, 0xb8fdf, 0xc01a9, 0xd7159, 0xd9539, 0xe92d2, 0xef670,
    0x10d5eb,
];

/// A pointer loaded here is called further on, past another load.
const CALLED_LATER: u32 = 0x2be99;

impl Port {
    /// `image` is the menu as loaded, not relocated. It must be v0.7.1: offsets below are only right for that.
    pub fn new(image: &[u8]) -> Result<Self, IcedError> {
        let mut writer = Writer::new(image);
        for change in CHANGES {
            writer.change(change);
        }
        writer.fixed_edits();
        writer.handler_tables()?;
        writer.hooks()?;
        writer.virtual_calls()?;
        writer.addresses()?;
        let acquire = writer.thunks.callable(0, Target::Function { rva: title::ACQUIRE, params: "i" })?;
        writer.edits.extend(pages::edits(image));

        let Writer { edits, cave, mut fixups, thunks, unhandled, .. } = writer;
        fixups.extend(thunks.fixups);
        Ok(Self { edits, cave, low: thunks.code, fixups, missing: thunks.missing, acquire, unhandled })
    }
}

struct Writer<'a> {
    image: &'a [u8],
    code: Vec<Instruction>,
    /// Index in `code` by offset.
    index: HashMap<u32, usize>,
    map: Map,
    edits: Vec<Edit>,
    cave: Vec<u8>,
    fixups: Vec<Fixup>,
    thunks: Thunks,
    unhandled: Vec<u32>,
}

impl<'a> Writer<'a> {
    fn new(image: &'a [u8]) -> Self {
        let code: Vec<_> =
            Decoder::with_ip(64, &image[..menu::TEXT_SIZE], 0, DecoderOptions::NONE).into_iter().collect();
        let index = code.iter().enumerate().map(|(k, i)| (i.ip() as u32, k)).collect();
        Self {
            image,
            code,
            index,
            map: Map::load(),
            edits: Vec::new(),
            cave: Vec::new(),
            fixups: Vec::new(),
            thunks: Thunks::new(),
            unhandled: Vec::new(),
        }
    }

    fn at(&self, offset: u32) -> &Instruction {
        &self.code[self.index[&offset]]
    }

    fn write(&mut self, offset: u32, bytes: impl Into<Vec<u8>>) {
        self.edits.push(Edit { offset, bytes: bytes.into() });
    }

    /// Replaces `expected`, which guards the offsets in this file against typing errors.
    fn replace(&mut self, offset: u32, expected: &[u8], bytes: impl Into<Vec<u8>>) {
        assert!(self.image[offset as usize..].starts_with(expected), "unexpected code at {offset:#x}");
        self.write(offset, bytes);
    }

    fn change(&mut self, change: &Change) {
        for &site in change.sites {
            let mut bytes = self.image[site as usize..][..self.at(site).len()].to_vec();
            let mut decoder = Decoder::with_ip(64, &bytes, site as u64, DecoderOptions::NONE);
            let instruction = decoder.decode();
            let offsets = decoder.get_constant_offsets(&instruction);
            let (at, size) = match change.part {
                Part::Displacement => (offsets.displacement_offset(), offsets.displacement_size()),
                Part::Immediate => (offsets.immediate_offset(), offsets.immediate_size()),
            };
            let old = match size {
                1 => bytes[at] as i8 as i64,
                4 => i32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as i64,
                _ => panic!("operand of {size} bytes at {site:#x}"),
            };
            assert_eq!(old, change.from, "unexpected operand at {site:#x}");
            bytes[at..at + size].copy_from_slice(&change.to.to_le_bytes()[..size]);
            self.write(site, bytes);
        }
    }

    /// Appends code to the cave and returns its offset.
    fn cave(&mut self, a: &mut CodeAssembler) -> Result<u32, IcedError> {
        let offset = self.cave.len();
        let code = a.assemble(CAVE_BASE + offset as u64)?;
        self.cave.extend(code);
        self.cave.resize(self.cave.len().next_multiple_of(8), 0xcc);
        Ok(offset as u32)
    }

    /// The same for code that holds `MARKER` where `value` belongs.
    fn cave_with(&mut self, a: &mut CodeAssembler, value: Value) -> Result<u32, IcedError> {
        let offset = self.cave(a)?;
        let marker = marker_at(&self.cave[offset as usize..]) as u32;
        self.cave[(offset + marker) as usize..][..8].fill(0);
        self.fixups.push(Fixup { place: Place::Cave, offset: offset + marker, value });
        Ok(offset)
    }

    /// Replaces `size` bytes of the menu with a jump to the cave.
    fn detour(&mut self, site: u32, size: usize, cave: u32) {
        assert!(size >= 5, "no room for a jump at {site:#x}");
        let distance = (CAVE_BASE + cave as u64) as i64 - (MENU_BASE + site as u64 + 5) as i64;
        let mut bytes = vec![0x90; size];
        bytes[0] = 0xe9;
        bytes[1..5].copy_from_slice(&(distance as i32).to_le_bytes());
        self.write(site, bytes);
    }

    /// Points a `lea reg, [rip+...]` at the end of the cave, where the caller puts what it should refer to.
    fn redirect_to_cave(&mut self, site: u32, original: usize) {
        let instruction = self.at(site);
        assert!(instruction.mnemonic() == Mnemonic::Lea && instruction.ip_rel_memory_address() == original as u64);
        assert_eq!(instruction.len(), 7);
        let mut bytes = self.image[site as usize..][..3].to_vec();
        let distance = (CAVE_BASE + self.cave.len() as u64) as i64 - (MENU_BASE + site as u64 + 7) as i64;
        bytes.extend((distance as i32).to_le_bytes());
        self.write(site, bytes);
    }

    fn fixed_edits(&mut self) {
        // The Xbox HUD exports its button icons under another class name.
        self.redirect_to_cave(0x10_2aab, 0x14_4dfc);
        self.cave.extend(b"platform_xbsx.input_icons.Main_Button_\0");
        self.cave.resize(self.cave.len().next_multiple_of(8), 0);

        // The menu asks the console's thread block whether it runs on the script thread. The port only calls its
        // entry from there: `mov al, 1`, then over the check.
        let check = menu::THREAD_CHECK;
        let skip = (menu::THREAD_CHECK_END - (check + 4)) as u8;
        self.replace(check, &[0x64, 0x48, 0x8b, 0x1c, 0x25], [0xb0, 0x01, 0xeb, skip]);
        // The other two readers of that block: VI2GETHER, and a request for vehicle detail whose title function has
        // no known counterpart. The game streams those models by itself.
        self.write(0x3a385, [0x31, 0xc0, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90]);
        self.write(0x89a32, [0xc3]);

        self.replace(0xe3d39, &[0x6a, 0x11], [0x6a, 0x0f]); // rows of the main menu without the debug page
        self.replace(0x726b7, &[0x45, 0x84, 0xed], [0x45, 0x31, 0xed]); // the pad chord of VI2GETHER
        self.write(0x19_69ac, [0; 4]); // web and TV tiles on the phone, on by default
        self.write(0x19_6740, [0; 4]);
        self.write(0x1b_1ea1, [1]); // the radio file injector counts as tried

        // The shared release path has a second entry with rdi already loaded. Use the first one, so the call there
        // can be moved.
        self.replace(0x6f056, &[0xe9, 0x24, 0xfd, 0xff, 0xff], [0xe9, 0x21, 0xfd, 0xff, 0xff]);

        // The camera filter is called after the title's own update, not instead of it.
        let slot = (CAMERA_SLOT as i64 - (MENU_BASE + 0x274f7) as i64) as i32;
        let mut load = vec![0x48, 0x8b, 0x05];
        load.extend(slot.to_le_bytes());
        self.replace(0x274f0, &[0x48, 0x8d, 0x05, 0x23, 0x75, 0x0a, 0x00], load);
        self.replace(0xcea2a, &[0xff, 0x15, 0xc8, 0x86, 0x0d, 0x00], [0x90; 6]);
    }

    fn handler_tables(&mut self) -> Result<(), IcedError> {
        for &(table, count, users) in HANDLER_TABLES {
            for &site in users {
                self.redirect_to_cave(site, table);
            }
            for entry in 0..count {
                let address = super::image::u64_at(self.image, table + 8 * entry);
                let value = match (self.map.natives.get(&address), self.map.targets.get(&address)) {
                    (Some(&rva), _) => Value::NativeLow(self.thunks.callable(address, Target::Native(rva))?),
                    (None, Some(&Target::Data(rva))) => Value::Title(rva),
                    (None, Some(&target)) => Value::Low(self.thunks.callable(address, target)?),
                    (None, None) => Value::Low(self.thunks.callable(address, Target::Function { rva: 0, params: "" })?),
                };
                self.fixups.push(Fixup { place: Place::Cave, offset: self.cave.len() as u32, value });
                self.cave.extend([0; 8]);
            }
        }
        Ok(())
    }

    fn hooks(&mut self) -> Result<(), IcedError> {
        // Parameter lookup: find the records through the Xbox pointer, or report nothing.
        let mut a = CodeAssembler::new(64)?;
        let mut invalid = a.create_label();
        let mut scan = a.create_label();
        a.xor(eax, eax)?;
        a.test(esi, esi)?;
        a.jz(invalid)?;
        a.mov(rdx, qword_ptr(rdi + 0x70))?;
        a.cmp(rdx, 0x1_0000)?;
        a.jb(invalid)?;
        a.test(dl, 7)?;
        a.jnz(invalid)?;
        a.mov(ecx, dword_ptr(rdx + 0x30))?;
        a.cmp(ecx, 0x1000)?;
        a.jae(invalid)?;
        a.mov(rdx, qword_ptr(rdx))?;
        a.cmp(rdx, 0x1_0000)?;
        a.jb(invalid)?;
        a.test(dl, 3)?;
        a.jz(scan)?;
        a.set_label(&mut invalid)?;
        a.ret()?;
        a.set_label(&mut scan)?;
        a.jmp(MENU_BASE + 0xbe9e9)?;
        let cave = self.cave(&mut a)?;
        assert_eq!(self.image[0xbe9ce..0xbe9d3], [0x8b, 0x4f, 0x50, 0x85, 0xf6]);
        self.detour(0xbe9ce, 5, cave);

        // The author line goes through the port, which adds itself to it.
        let mut a = CodeAssembler::new(64)?;
        a.mov(rax, AUTHOR_SLOT)?;
        a.jmp(qword_ptr(rax))?;
        let author = self.cave(&mut a)?;
        for site in [0x9906, 0x83e8b, 0x84316, 0x843fc] {
            assert_eq!(self.at(site).near_branch_target(), menu::LABEL as u64);
            self.detour(site, 5, author);
            self.edits.last_mut().unwrap().bytes[0] = 0xe8; // a call, not a jump
        }

        // Hidden pages have no rows, and the theme page has one less.
        let count = 0xe_3783;
        let gone = pages::HIDDEN.iter().map(|&page| (page, 0));
        let mut a = CodeAssembler::new(64)?;
        for (page, rows) in gone.chain([(pages::THEME, pages::THEME_ROWS)]) {
            let mut next = a.create_label();
            a.cmp(edi, page as i32)?;
            a.jne(next)?;
            a.mov(eax, rows)?;
            a.ret()?;
            a.set_label(&mut next)?;
        }
        a.push(rbp)?;
        a.mov(rbp, rsp)?;
        a.push(r15)?;
        a.push(r14)?;
        a.jmp(MENU_BASE + count + 8)?;
        let cave = self.cave(&mut a)?;
        assert_eq!(self.image[count as usize..][..8], PROLOGUE);
        self.detour(count as u32, 8, cave);

        // The rows of the theme page that follow the pictures move up.
        let row = 0xe_5616;
        let mut a = CodeAssembler::new(64)?;
        let mut original = a.create_label();
        a.cmp(edi, pages::THEME as i32)?;
        a.jne(original)?;
        a.cmp(esi, pages::THEME_PICTURES as i32)?;
        a.jb(original)?;
        a.inc(esi)?;
        a.set_label(&mut original)?;
        a.push(rbp)?;
        a.mov(rbp, rsp)?;
        a.push(r15)?;
        a.push(r14)?;
        a.jmp(MENU_BASE + row + 8)?;
        let cave = self.cave(&mut a)?;
        assert_eq!(self.image[row as usize..][..8], PROLOGUE);
        self.detour(row as u32, 8, cave);

        // Gameplay camera: only hook the director and update function that were checked.
        let fail = MENU_BASE + 0x2746f;
        let mut a = CodeAssembler::new(64)?;
        a.mov(rax, MARKER)?;
        a.cmp(rdx, rax)?;
        a.jne(fail)?;
        a.mov(rcx, qword_ptr(rdx + 0x68))?;
        a.mov(rax, !MARKER)?;
        a.cmp(rcx, rax)?;
        a.jne(fail)?;
        a.jmp(MENU_BASE + 0x274c1)?;
        let cave = self.cave_with(&mut a, Value::Title(title::CAMERA_TABLE))?;
        let start = cave as usize;
        let second = start + self.cave[start..].windows(8).position(|w| w == (!MARKER).to_le_bytes()).unwrap();
        self.fixups.push(Fixup {
            place: Place::Cave,
            offset: second as u32,
            value: Value::Title(title::CAMERA_UPDATE),
        });
        self.detour(0x2744d, 0x2746f - 0x2744d, cave);

        // The native invoker only calls handlers that were translated. Any other leaves the zeroed result.
        let mut a = CodeAssembler::new(64)?;
        let mut done = a.create_label();
        a.vzeroupper()?;
        a.mov(r11, MARKER)?;
        a.sub(rax, r11)?;
        a.cmp(rax, low::SIZE as i32)?;
        a.jae(done)?;
        a.add(rax, r11)?;
        a.call(rax)?;
        a.set_label(&mut done)?;
        a.jmp(MENU_BASE + 0x88b41)?;
        let cave = self.cave_with(&mut a, Value::Low(0))?;
        assert_eq!(self.image[0x88b3c..0x88b41], [0xc5, 0xf8, 0x77, 0xff, 0xd0]);
        self.detour(0x88b3c, 5, cave);
        Ok(())
    }

    /// Virtual calls pass System V arguments, but a method of the title wants Win64 ones. The shared piece of code
    /// tells them apart by address: the menu, its caves and the low block are System V.
    fn virtual_calls(&mut self) -> Result<(), IcedError> {
        assert_eq!(MENU_BASE >> 28, (CAVE_BASE + 0xff_ffff) >> 28);
        let mut a = CodeAssembler::new(64)?;
        let mut ours = a.create_label();
        a.mov(r10, r11)?;
        a.shr(r10, 32)?;
        a.jz(ours)?;
        a.mov(r10, r11)?;
        a.shr(r10, 28)?;
        a.cmp(r10, (MENU_BASE >> 28) as i32)?;
        a.je(ours)?;
        a.push(rbp)?;
        a.mov(rbp, rsp)?;
        a.and(rsp, -16)?;
        a.sub(rsp, 48)?;
        a.mov(qword_ptr(rsp + 32), r8)?;
        a.mov(r9, rcx)?;
        a.mov(r8, rdx)?;
        a.mov(rdx, rsi)?;
        a.mov(rcx, rdi)?;
        a.call(r11)?;
        a.mov(rsp, rbp)?;
        a.pop(rbp)?;
        a.ret()?;
        a.set_label(&mut ours)?;
        a.jmp(r11)?;
        let dispatch = CAVE_BASE + self.cave(&mut a)? as u64;

        for &site in VIRTUAL_CALLS {
            let mut first = self.index[&site];
            let call = self.code[first];
            assert!(
                call.mnemonic() == Mnemonic::Call
                    && call.op0_kind() == OpKind::Memory
                    && !call.is_ip_rel_memory_operand()
            );
            let end = call.next_ip() as u32;
            // Take instructions before the call along until there is room for a jump.
            while end - (self.code[first].ip() as u32) < 5 {
                first -= 1;
            }
            let mut a = CodeAssembler::new(64)?;
            for instruction in &self.code[first..self.index[&site]] {
                assert!(instruction.flow_control() == FlowControl::Next && !instruction.is_ip_rel_memory_operand());
                a.add_instruction(*instruction)?;
            }
            a.add_instruction(Instruction::with2(Code::Mov_r64_rm64, Register::R11, memory(&call, 0))?)?;
            a.call(dispatch)?;
            a.jmp(MENU_BASE + end as u64)?;
            let start = self.code[first].ip() as u32;
            let cave = self.cave(&mut a)?;
            self.detour(start, (end - start) as usize, cave);
        }
        Ok(())
    }

    /// Every operand that holds a PS5 game address.
    fn addresses(&mut self) -> Result<(), IcedError> {
        let split: HashMap<_, _> = SPLIT.iter().copied().collect();
        let literals: HashMap<_, _> = LITERALS.iter().copied().collect();
        for index in 0..self.code.len() {
            let instruction = self.code[index];
            let site = instruction.ip() as u32;
            let mut moved = false;
            for operand in 0..instruction.op_count() {
                let kind = instruction.op_kind(operand);
                let address = match kind {
                    OpKind::Memory if instruction.memory_base() != Register::RIP => instruction.memory_displacement64(),
                    OpKind::Immediate32 | OpKind::Immediate32to64 | OpKind::Immediate64 => {
                        instruction.immediate(operand)
                    }
                    _ => continue,
                };
                if !(ps5::CODE.start..ps5::DATA.end).contains(&address) || literals.get(&site) == Some(&address) {
                    continue;
                }
                let address = split.get(&site).copied().unwrap_or(address);
                let Some(target) = self.target(index, address) else { continue };
                let immediate = kind != OpKind::Memory;
                let load = immediate && instruction.code() == Code::Mov_r32_imm32;
                match target {
                    // An inline table address the menu iterates with. Only the port's lookup ever reads it.
                    Meaning::Known(Target::Token) => {}
                    Meaning::Known(target @ (Target::Function { .. } | Target::Native(_) | Target::Adapter(_)))
                        if load =>
                    {
                        let offset = self.thunks.callable(address, target)?;
                        let native = matches!(target, Target::Native(_));
                        let value = if native { Value::NativeLow32(offset) } else { Value::Low32(offset) };
                        let at = site + instruction.len() as u32 - 4;
                        self.fixups.push(Fixup { place: Place::Menu, offset: at, value });
                    }
                    _ if moved => self.unhandled.push(site),
                    Meaning::Known(Target::Data(rva)) => {
                        moved = self.data(&instruction, immediate, Value::Title(rva))?
                    }
                    // A method compared with a game function: it is the title's own address there.
                    Meaning::Known(Target::Function { rva, .. })
                        if rva != 0 && instruction.mnemonic() == Mnemonic::Cmp =>
                    {
                        moved = self.data(&instruction, immediate, Value::Title(rva))?;
                    }
                    Meaning::Known(Target::Local(offset)) => {
                        moved = self.data(&instruction, immediate, Value::Low(offset))?
                    }
                    // Nothing equals an object the port knows nothing about.
                    Meaning::Unmapped if immediate && instruction.mnemonic() == Mnemonic::Cmp => {
                        self.unhandled.push(site)
                    }
                    Meaning::Unmapped => {
                        let value = Value::Unmapped(ps5::unmapped_offset(address));
                        moved = self.data(&instruction, immediate, value)?;
                    }
                    Meaning::Known(_) => self.unhandled.push(site),
                }
            }
        }
        Ok(())
    }

    fn target(&self, index: usize, address: u64) -> Option<Meaning> {
        if let Some(&target) = self.map.targets.get(&address) {
            return Some(Meaning::Known(target));
        }
        let called = self.is_called(index);
        if let Some(&rva) = self.map.natives.get(&address)
            && !called
        {
            return Some(Meaning::Known(Target::Native(rva)));
        }
        if self.map.functions.contains(&address) || called && address < ps5::CODE.end && address.is_multiple_of(16) {
            return Some(Meaning::Known(Target::Function { rva: 0, params: "" }));
        }
        ps5::DATA.contains(&address).then_some(Meaning::Unmapped)
    }

    /// Whether a register loaded by this instruction is called right after.
    fn is_called(&self, index: usize) -> bool {
        let load = &self.code[index];
        if load.mnemonic() != Mnemonic::Mov || load.op0_kind() != OpKind::Register {
            return false;
        }
        let register = load.op0_register().full_register();
        load.ip() as u32 == CALLED_LATER
            || self.code[index + 1..].iter().take(7).any(|next| {
                matches!(next.mnemonic(), Mnemonic::Call | Mnemonic::Jmp)
                    && next.op0_kind() == OpKind::Register
                    && next.op0_register().full_register() == register
            })
    }

    /// Moves an instruction to the cave, with `value` in place of its PS5 address. Returns whether that was possible.
    fn data(&mut self, instruction: &Instruction, immediate: bool, value: Value) -> Result<bool, IcedError> {
        // Room below the stack pointer that the menu may use without reserving it, and the scratch register.
        const RED_ZONE: i32 = 0x80;
        const PUSHED: i64 = RED_ZONE as i64 + 8;
        let site = instruction.ip() as u32;
        let mut a = CodeAssembler::new(64)?;
        if immediate && instruction.code() == Code::Mov_r32_imm32 {
            let register = gpr64::get_gpr64(instruction.op0_register().full_register()).unwrap();
            a.mov(register, MARKER)?;
        } else {
            let scratch = self.scratch(instruction);
            let pointer = gpr64::get_gpr64(scratch).unwrap();
            let changed = if !immediate {
                let mut moved = *instruction;
                moved.set_memory_base(scratch);
                moved.set_memory_displacement64(0);
                moved.set_memory_displ_size(0);
                Some(moved)
            } else {
                with_register(instruction, scratch, PUSHED)?
            };
            let stack = instruction.memory_base() == Register::RSP && !immediate;
            let (Some(changed), false) = (changed, stack || instruction.flow_control() != FlowControl::Next) else {
                self.unhandled.push(site);
                return Ok(false);
            };
            a.lea(rsp, ptr(rsp - RED_ZONE))?;
            a.push(pointer)?;
            a.mov(pointer, MARKER)?;
            if let (false, Some(base)) = (immediate, gpr64::get_gpr64(instruction.memory_base())) {
                a.lea(pointer, ptr(pointer + base))?;
            }
            a.add_instruction(changed)?;
            a.pop(pointer)?;
            a.lea(rsp, ptr(rsp + RED_ZONE))?;
        }
        a.jmp(MENU_BASE + instruction.next_ip())?;
        let cave = self.cave_with(&mut a, value)?;
        self.detour(site, instruction.len(), cave);
        Ok(true)
    }

    /// A register the instruction does not touch.
    fn scratch(&self, instruction: &Instruction) -> Register {
        let mut factory = InstructionInfoFactory::new();
        let used: HashSet<_> =
            factory.info(instruction).used_registers().iter().map(|r| r.register().full_register()).collect();
        [Register::R11, Register::R10, Register::R9, Register::R8, Register::RAX, Register::RCX, Register::RDX]
            .into_iter()
            .find(|register| !used.contains(register))
            .expect("an instruction uses few registers")
    }
}

enum Meaning {
    Known(Target),
    /// Game data nobody has found on Xbox.
    Unmapped,
}

/// The same instruction with its immediate taken from `register`, or `None` for a form the menu does not use. The
/// stack has moved by `pushed` bytes.
fn with_register(instruction: &Instruction, register: Register, pushed: i64) -> Result<Option<Instruction>, IcedError> {
    let (to_register, to_memory) = match instruction.mnemonic() {
        Mnemonic::Add => (Code::Add_rm64_r64, None),
        Mnemonic::Sub => (Code::Sub_rm64_r64, None),
        Mnemonic::Cmp => (Code::Cmp_rm64_r64, Some(Code::Cmp_rm64_r64)),
        Mnemonic::Mov => (Code::INVALID, Some(Code::Mov_rm64_r64)),
        _ => return Ok(None),
    };
    Ok(match (instruction.op0_kind(), to_memory) {
        (OpKind::Register, _) if instruction.op0_register().is_gpr64() && to_register != Code::INVALID => {
            Some(Instruction::with2(to_register, instruction.op0_register(), register)?)
        }
        (OpKind::Memory, Some(code))
            if instruction.memory_size().size() == 8 && !instruction.is_ip_rel_memory_operand() =>
        {
            let moved = if instruction.memory_base() == Register::RSP { pushed } else { 0 };
            Some(Instruction::with2(code, memory(instruction, moved), register)?)
        }
        _ => None,
    })
}

fn memory(instruction: &Instruction, extra: i64) -> MemoryOperand {
    MemoryOperand::new(
        instruction.memory_base(),
        instruction.memory_index(),
        instruction.memory_index_scale(),
        instruction.memory_displacement64() as i64 + extra,
        1,
        false,
        instruction.segment_prefix(),
    )
}

impl Port {
    /// Checks what the menu would only show by crashing: edits cover whole instructions once, no branch lands inside
    /// one, and nothing sealed is written.
    pub fn verify(&self, image: &[u8]) -> Result<(), String> {
        let writer = Writer::new(image);
        let branches: HashSet<u64> = writer
            .code
            .iter()
            .filter(|i| i.op0_kind() == OpKind::NearBranch64)
            .map(|i| i.near_branch_target())
            .collect();
        let mut writes = BTreeMap::new();
        let operands = self.fixups.iter().filter(|f| f.place == Place::Menu).map(|f| (f.offset, 4));
        for (offset, size) in self.edits.iter().map(|e| (e.offset, e.bytes.len() as u32)).chain(operands) {
            if writes.insert(offset, size).is_some() {
                return Err(format!("{offset:#x} is written twice"));
            }
        }
        let mut end = 0;
        for (&offset, &size) in &writes {
            let (start, stop) = (offset as usize, (offset + size) as usize);
            if offset < end {
                return Err(format!("writes overlap at {offset:#x}"));
            }
            end = offset + size;
            if stop > menu::TEXT_SIZE {
                let sealed = start < menu::SEALED.end && stop > menu::SEALED.start;
                if start < menu::RELRO || sealed || stop > menu::IMAGE_END {
                    return Err(format!("{offset:#x} must not be written"));
                }
                continue;
            }
            let whole = writer.index.contains_key(&offset);
            // The one jump that would land inside an edit is redirected in `fixed_edits`.
            let inside = (offset + 1..end).find(|&at| branches.contains(&(at as u64)) && at != 0x6ed7f);
            if let (true, Some(at)) = (whole, inside) {
                return Err(format!("a branch lands on {at:#x}, inside an edit"));
            }
        }
        for (name, bytes, limit) in
            [("cave", &self.cave, crate::addresses::CAVE_LIMIT), ("low block", &self.low, low::SIZE)]
        {
            if bytes.len() > limit {
                return Err(format!("the {name} is too big: {:#x}", bytes.len()));
            }
        }
        Ok(())
    }
}
