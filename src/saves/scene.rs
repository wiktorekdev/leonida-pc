//! What the Object Spooner saves: maps, and builds of things attached to a vehicle.

use super::records::Kind;
use super::xml::{self, Element};
use bytemuck::{Pod, Zeroable, bytes_of};
use std::fmt::Write;

#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct Entry {
    pub model: u64,
    /// X, Y, Z, pitch, roll, yaw.
    position: [f32; 6],
    /// The same from its parent.
    offset: [f32; 6],
    /// In percent.
    scale: u16,
    first_part: u16,
    part_count: u16,
    kind: u8,
    flags: u8,
    bone: u8,
    neon: u8,
    /// The entry it is attached to, or one of the constants below.
    parent: u8,
    pad: [u8; 5],
    name: [u8; 24],
}

const PED: u8 = 1;
const VEHICLE: u8 = 2;
const OBJECT: u8 = 3;

const FROZEN: u8 = 1;
const COLLISION_PROOF: u8 = 2;
const HIDDEN: u8 = 4;
const INVINCIBLE: u8 = 8;
const COLLIDES_ATTACHED: u8 = 16;

const NO_PARENT: u8 = 0xff;
const PLAYER: u8 = 0xfe;
const PLAYER_VEHICLE: u8 = 0xfd;

const AXES: [&str; 6] = ["X", "Y", "Z", "Pitch", "Roll", "Yaw"];
const BONES: [&str; 6] = ["root", "skel_head", "skel_spine3", "skel_l_hand", "skel_r_hand", "skel_pelvis"];
const PARTS: usize = 2048;
const PARTS_PER_VEHICLE: usize = 250;

#[derive(Clone, PartialEq, Pod, Zeroable, Copy)]
#[repr(C)]
pub struct Scene {
    pub count: u32,
    /// 1: a build that hides the player.
    flags: u32,
    pad: u32,
    /// The player's opacity in percent.
    alpha: u32,
    reference: [f32; 3],
    pad2: u32,
    pub entries: [Entry; Scene::ENTRIES],
    parts: [u32; PARTS],
}

/// Who a placement hangs on, as the file says it.
#[derive(Clone, Copy, PartialEq)]
enum Parent {
    None,
    Player,
    Vehicle,
    Handle(u32),
}

struct Draft {
    entry: Entry,
    parts: Vec<u32>,
    handle: u32,
    parent: Parent,
    problem: Option<&'static str>,
}

impl Draft {
    fn fail(&mut self, problem: &'static str) {
        self.problem.get_or_insert(problem);
    }

    fn flag(&mut self, element: &Element, bit: u8, inverted: bool, problem: &'static str) {
        match xml::switch(&element.text) {
            Some(on) if on != inverted => self.entry.flags |= bit,
            Some(_) => self.entry.flags &= !bit,
            None => self.fail(problem),
        }
    }

    fn read(element: &Element, kind: u8) -> Self {
        let entry = Entry { scale: 100, parent: NO_PARENT, kind, ..Zeroable::zeroed() };
        let mut draft = Self { entry, parts: Vec::new(), handle: 0, parent: Parent::None, problem: None };
        for child in &element.children {
            let text = &child.text;
            match child.name {
                "ModelHash" => match xml::integer(text, u64::MAX) {
                    Some(model) if model != 0 => draft.entry.model = model,
                    _ => draft.fail("bad ModelHash"),
                },
                "Type" => match xml::integer(text, OBJECT as u64) {
                    Some(kind) if kind != 0 => draft.entry.kind = kind as u8,
                    _ => draft.fail("bad Type (1 ped, 2 vehicle, 3 object)"),
                },
                "HashName" => draft.entry.name = short_name(text.as_bytes()),
                "InitialHandle" => match xml::integer(text, u32::MAX as u64) {
                    Some(handle) => draft.handle = handle as u32,
                    None => draft.fail("bad InitialHandle"),
                },
                "FrozenPos" => draft.flag(child, FROZEN, false, "bad FrozenPos"),
                "IsVisible" => draft.flag(child, HIDDEN, true, "bad IsVisible"),
                "IsInvincible" => draft.flag(child, INVINCIBLE, false, "bad IsInvincible"),
                "IsCollisionProof" => draft.flag(child, COLLISION_PROOF, false, "bad IsCollisionProof"),
                "Scale" => match xml::float(text) {
                    Some(scale) if (0.1..=10.0).contains(&scale) => draft.entry.scale = (scale * 100.0).round() as u16,
                    _ => draft.fail("Scale is not 0.1 - 10"),
                },
                "PositionRotation" => {
                    if !read_axes(child, &mut draft.entry.position) {
                        draft.fail("a coordinate is not a number");
                    }
                }
                "Attachment" => draft.read_attachment(child),
                "VehicleProperties" => draft.read_vehicle(child),
                _ => {}
            }
        }
        draft
    }

    fn read_attachment(&mut self, element: &Element) {
        if !read_axes(element, &mut self.entry.offset) {
            self.fail("a coordinate is not a number");
        }
        let mut parent = Parent::None;
        for child in &element.children {
            match child.name {
                "AttachedTo" => {
                    parent = match xml::integer(&child.text, u32::MAX as u64) {
                        Some(handle) => Parent::Handle(handle as u32),
                        None if child.text.eq_ignore_ascii_case("PLAYER") => Parent::Player,
                        None if child.text.eq_ignore_ascii_case("VEHICLE") => Parent::Vehicle,
                        None => {
                            self.fail("AttachedTo is not PLAYER, VEHICLE or an InitialHandle");
                            Parent::None
                        }
                    }
                }
                "Bone" => match BONES.iter().position(|bone| child.text.eq_ignore_ascii_case(bone)) {
                    Some(bone) => self.entry.bone = bone as u8,
                    None => self.fail("unknown Bone"),
                },
                "CollisionWhileAttached" => {
                    self.flag(child, COLLIDES_ATTACHED, false, "bad CollisionWhileAttached");
                }
                _ => {}
            }
        }
        if element.attribute("isAttached").and_then(xml::switch) == Some(true) {
            self.parent = parent;
        }
    }

    fn read_vehicle(&mut self, element: &Element) {
        match element.attribute("neon").map(|text| xml::integer(text, 10)) {
            Some(Some(neon)) => self.entry.neon = neon as u8,
            Some(None) => self.fail("bad neon"),
            None => {}
        }
        self.parts.clear();
        for part in element.named("Part") {
            match part.attribute("hash").and_then(|text| xml::integer(text, u32::MAX as u64)) {
                Some(hash) if hash != 0 => self.parts.push(hash as u32),
                _ => self.fail("a Part has no valid hash"),
            }
        }
        if self.parts.len() > PARTS_PER_VEHICLE {
            self.fail("too many Parts (250 per vehicle)");
        }
    }
}

/// Reads X, Y, Z, Pitch, Roll and Yaw. False when one is not a number.
fn read_axes(element: &Element, values: &mut [f32]) -> bool {
    let mut valid = true;
    for (axis, value) in AXES.iter().zip(values) {
        for child in element.named(axis) {
            match xml::float(&child.text) {
                Some(number) => *value = number,
                None => valid = false,
            }
        }
    }
    valid
}

fn short_name(text: &[u8]) -> [u8; 24] {
    let mut name = [0; 24];
    for (to, &from) in name[..23].iter_mut().zip(text.iter().take_while(|&&b| b != 0)) {
        *to = if from.is_ascii_alphanumeric() || b"_.-".contains(&from) { from } else { b'_' };
    }
    name
}

fn within(values: &[f32], limit: f32) -> bool {
    values.iter().all(|value| value.abs() <= limit)
}

impl Scene {
    pub const ENTRIES: usize = 72;

    /// Reads a map or a build. Entries that make no sense are left out, and the second value says why.
    pub fn from_element(kind: Kind, root: &Element) -> Result<(Box<Self>, Option<String>), String> {
        let build = kind == Kind::Build;
        let mut scene: Box<Self> = bytemuck::allocation::zeroed_box();
        let mut drafts = Vec::new();
        if build {
            drafts.push(Draft::read(root, VEHICLE));
            for group in root.named("SpoonerAttachments") {
                drafts.extend(group.named("Attachment").map(|element| Draft::read(element, 0)));
            }
            let last = |name| root.named(name).last().map(|element| element.text.as_str());
            scene.flags = last("PlayerInvisible").and_then(xml::switch).unwrap_or(false) as u32;
            scene.alpha = last("PlayerAlpha").and_then(|text| xml::integer(text, u32::MAX as u64)).unwrap_or(0) as u32;
        } else {
            drafts.extend(root.named("Placement").map(|element| Draft::read(element, 0)));
            for reference in root.named("ReferenceCoords") {
                read_axes(reference, &mut scene.reference);
            }
        }
        let extra = drafts.len().saturating_sub(Self::ENTRIES);
        drafts.truncate(Self::ENTRIES);
        check(&mut drafts, build);
        if let (true, Some(problem)) = (build, drafts[0].problem) {
            return Err(problem.into());
        }

        // Entries that are left out change the numbers of the ones after them.
        let mut numbers = vec![NO_PARENT; drafts.len()];
        let kept = numbers.iter_mut().zip(&drafts).filter(|(_, draft)| draft.problem.is_none());
        kept.enumerate().for_each(|(next, (number, _))| *number = next as u8);
        let mut parts = 0;
        for draft in drafts.iter().filter(|draft| draft.problem.is_none()) {
            let mut entry = draft.entry;
            entry.first_part = parts as u16;
            entry.part_count = draft.parts.len() as u16;
            if entry.parent < PLAYER_VEHICLE {
                entry.parent = numbers[entry.parent as usize];
            }
            scene.parts[parts..parts + draft.parts.len()].copy_from_slice(&draft.parts);
            parts += draft.parts.len();
            scene.entries[scene.count as usize] = entry;
            scene.count += 1;
        }
        if scene.count == 0 {
            return Err("no valid entry".into());
        }
        let left_out = drafts.len() - scene.count as usize + extra;
        let first = drafts.iter().enumerate().find_map(|(index, draft)| {
            draft.problem.map(|problem| format!("entry {} ({}): {problem}", index + 1, draft.entry.name()))
        });
        let first = first.unwrap_or_else(|| format!("more than {} entries", Self::ENTRIES));
        Ok((scene, (left_out > 0).then(|| format!("{left_out} entries left out, the first: {first}"))))
    }

    fn used(&self) -> &[Entry] {
        &self.entries[..(self.count as usize).min(Self::ENTRIES)]
    }

    fn parts_of(&self, entry: &Entry) -> &[u32] {
        let first = entry.first_part as usize;
        self.parts.get(first..first + entry.part_count as usize).unwrap_or_default()
    }

    pub fn checksum(&self) -> u32 {
        let parts =
            self.used().iter().map(|e| (e.first_part + e.part_count) as usize).filter(|&end| end <= PARTS).max();
        let header = std::mem::offset_of!(Self, entries);
        let mut content = bytes_of(self)[..header + size_of_val(self.used())].to_vec();
        content.extend_from_slice(bytemuck::cast_slice(&self.parts[..parts.unwrap_or(0)]));
        super::fnv1a(&content)
    }

    /// Cleans up a scene the menu sent. False when it cannot be saved.
    pub fn repair(&mut self, kind: Kind) -> bool {
        let count = self.count as usize;
        if count == 0 || count > Self::ENTRIES || kind == Kind::Build && self.entries[0].kind != VEHICLE {
            return false;
        }
        for index in 0..count {
            let entry = &mut self.entries[index];
            entry.name = short_name(&entry.name);
            entry.pad = [0; 5];
            if !(PED..=OBJECT).contains(&entry.kind) || entry.model == 0 {
                return false;
            }
            let parts = entry.first_part as usize..entry.first_part as usize + entry.part_count as usize;
            if entry.kind != VEHICLE || parts.len() > PARTS_PER_VEHICLE || parts.end > PARTS {
                entry.part_count = 0;
            } else if self.parts[parts].contains(&0) {
                return false;
            }
            let root = kind == Kind::Build && index == 0;
            let parent = entry.parent as usize;
            if root || parent == index || parent >= count && entry.parent < PLAYER_VEHICLE {
                entry.parent = NO_PARENT;
            }
            if entry.bone as usize >= BONES.len() {
                entry.bone = 0;
            }
            if !(10..=1000).contains(&entry.scale) {
                entry.scale = 100;
            }
        }
        self.alpha = self.alpha.min(100);
        true
    }

    /// The content of the root element.
    pub fn write(&self, kind: Kind, out: &mut String) {
        if kind == Kind::Map {
            let [x, y, z] = self.reference;
            let _ = writeln!(out, "  <ReferenceCoords><X>{x:.4}</X><Y>{y:.4}</Y><Z>{z:.4}</Z></ReferenceCoords>");
            for index in 0..self.used().len() {
                out.push_str("  <Placement>\n");
                self.write_entry(kind, index, "    ", out);
                out.push_str("  </Placement>\n");
            }
        } else {
            self.write_entry(kind, 0, "  ", out);
            out.push_str("  <SpoonerAttachments>\n");
            for index in 1..self.used().len() {
                out.push_str("    <Attachment>\n");
                self.write_entry(kind, index, "      ", out);
                out.push_str("    </Attachment>\n");
            }
            out.push_str("  </SpoonerAttachments>\n");
        }
    }

    fn write_entry(&self, kind: Kind, index: usize, indent: &str, out: &mut String) {
        let entry = &self.entries[index];
        let root = kind == Kind::Build && index == 0;
        let mut line = |name: &str, value: &dyn std::fmt::Display| {
            let _ = writeln!(out, "{indent}<{name}>{value}</{name}>");
        };
        line("ModelHash", &format_args!("0x{:016X}", entry.model));
        line("Type", &entry.kind);
        if entry.name[0] != 0 {
            line("HashName", &entry.name());
        }
        line("InitialHandle", &(index + 1));
        line("FrozenPos", &(entry.flags & FROZEN != 0));
        line("IsVisible", &(entry.flags & HIDDEN == 0));
        line("IsInvincible", &(entry.flags & INVINCIBLE != 0));
        line("IsCollisionProof", &(entry.flags & COLLISION_PROOF != 0));
        if entry.kind == OBJECT {
            line("Scale", &format_args!("{:.2}", entry.scale as f64 / 100.0));
        }
        if root {
            line("PlayerInvisible", &(self.flags & 1 != 0));
            line("PlayerAlpha", &self.alpha.min(100));
        }
        if entry.kind == VEHICLE {
            let _ = writeln!(out, "{indent}<VehicleProperties neon=\"{}\">", entry.neon);
            for part in self.parts_of(entry) {
                let _ = writeln!(out, "{indent}  <Part hash=\"0x{part:08X}\"/>");
            }
            let _ = writeln!(out, "{indent}</VehicleProperties>");
        }
        if root {
            return;
        }
        let axes = |values: &[f32; 6]| -> String {
            AXES.iter().zip(values).map(|(axis, value)| format!("<{axis}>{value:.4}</{axis}>")).collect()
        };
        let _ = writeln!(out, "{indent}<PositionRotation>{}</PositionRotation>", axes(&entry.position));
        let parent = match entry.parent {
            NO_PARENT => {
                let _ = writeln!(out, "{indent}<Attachment isAttached=\"false\"/>");
                return;
            }
            PLAYER => "PLAYER".to_owned(),
            PLAYER_VEHICLE => "VEHICLE".to_owned(),
            0 if kind == Kind::Build => "VEHICLE".to_owned(),
            parent => (parent as usize + 1).to_string(),
        };
        let _ = writeln!(out, "{indent}<Attachment isAttached=\"true\">\n{indent}  <AttachedTo>{parent}</AttachedTo>");
        if entry.parent == PLAYER {
            let _ = writeln!(out, "{indent}  <Bone>{}</Bone>", BONES[entry.bone as usize % BONES.len()]);
        }
        let collides = entry.flags & COLLIDES_ATTACHED != 0;
        let _ = writeln!(
            out,
            "{indent}  <CollisionWhileAttached>{collides}</CollisionWhileAttached>\n{indent}  {}\n{indent}</Attachment>",
            axes(&entry.offset)
        );
    }
}

impl Entry {
    fn name(&self) -> &str {
        let end = self.name.iter().position(|&b| b == 0).unwrap_or(self.name.len());
        match std::str::from_utf8(&self.name[..end]) {
            Ok("") | Err(_) => "no HashName",
            Ok(name) => name,
        }
    }
}

/// Finds what the game could not place, and turns parents into entry numbers.
fn check(drafts: &mut [Draft], build: bool) {
    let handles: Vec<u32> = drafts.iter().map(|draft| draft.handle).collect();
    let mut seen = [0; 4];
    let mut parts = 0;
    for (index, draft) in drafts.iter_mut().enumerate() {
        let root = build && index == 0;
        if draft.entry.model == 0 {
            draft.fail("no ModelHash");
        }
        if draft.entry.kind == 0 {
            draft.fail("no Type");
        }
        if root && draft.entry.kind != VEHICLE {
            draft.fail("the build's car is not a vehicle");
        }
        if draft.entry.kind != OBJECT {
            draft.entry.scale = 100;
        }
        if draft.entry.kind != VEHICLE {
            draft.parts.clear();
            draft.entry.neon = 0;
        }
        parts += draft.parts.len();
        if parts > PARTS {
            draft.fail("too many Parts in the file (2048)");
        }
        if !within(&draft.entry.position[3..], 360.0) {
            draft.fail("a rotation is not -360 - 360");
        }
        if root {
            draft.parent = Parent::None;
        } else if build && draft.parent == Parent::None {
            draft.fail("not attached (a vehicle build holds attachments only)");
        }
        if draft.parent != Parent::Player {
            draft.entry.bone = 0;
        }
        draft.entry.parent = match draft.parent {
            Parent::None => NO_PARENT,
            Parent::Player => PLAYER,
            Parent::Vehicle if build => 0,
            Parent::Vehicle => PLAYER_VEHICLE,
            Parent::Handle(wanted) => {
                match handles.iter().enumerate().position(|(i, &handle)| i != index && handle != 0 && handle == wanted)
                {
                    Some(parent) => parent as u8,
                    None => {
                        draft.fail("AttachedTo: no entry has that InitialHandle");
                        NO_PARENT
                    }
                }
            }
        };
        if draft.parent == Parent::None {
            draft.entry.flags &= !COLLIDES_ATTACHED;
            let [x, y, z, ..] = draft.entry.position;
            if !root && !(within(&[x, y], 12_000.0) && (-200.0..=3000.0).contains(&z)) {
                draft.fail("the position is outside the map");
            }
        } else if !within(&draft.entry.offset[..3], 500.0) {
            draft.fail("an attachment offset is over 500 m");
        } else if !within(&draft.entry.offset[3..], 360.0) {
            draft.fail("an attachment rotation is not -360 - 360");
        }
        if draft.problem.is_none() {
            let (limit, problem) = match draft.entry.kind {
                PED => (32, "too many peds (32)"),
                VEHICLE => (8, "too many vehicles (8)"),
                _ => (32, "too many objects (32)"),
            };
            let count = &mut seen[draft.entry.kind as usize];
            *count += 1;
            if *count > limit {
                draft.fail(problem);
            }
        }
    }
    // Whatever hangs on an entry that was left out goes too, and so do circles.
    let parents: Vec<_> =
        drafts.iter().map(|d| (d.entry.parent < PLAYER_VEHICLE).then_some(d.entry.parent as usize)).collect();
    for index in 0..drafts.len() {
        let mut at = index;
        for step in 0.. {
            let Some(parent) = parents[at] else { break };
            if step > drafts.len() {
                drafts[index].fail("attachments make a loop");
                break;
            }
            if drafts[parent].problem.is_some() {
                drafts[index].fail("attached to an entry that was left out");
                break;
            }
            at = parent;
        }
    }
}
