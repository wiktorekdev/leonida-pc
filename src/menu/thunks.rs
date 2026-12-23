//! The low block: thunks that take a System V call from the menu and make the Win64 call the title expects.

use super::map::{Adapter, Target};
use super::port::{Fixup, Place, Value};
use crate::addresses::{low, title};
use iced_x86::IcedError;
use iced_x86::code_asm::*;
use std::collections::HashMap;

/// Stands for a 64-bit address that is only known at run time.
pub const MARKER: u64 = 0x1122_3344_5566_7788;

pub fn marker_at(code: &[u8]) -> usize {
    code.windows(8).position(|w| w == MARKER.to_le_bytes()).expect("no address to fill in")
}

pub struct Thunks {
    pub code: Vec<u8>,
    pub fixups: Vec<Fixup>,
    /// PS5 addresses of the functions without an Xbox counterpart, by bit in the low block.
    pub missing: Vec<u64>,
    known: HashMap<Target, u32>,
    stubs: HashMap<u64, u32>,
}

impl Thunks {
    pub fn new() -> Self {
        let mut code = vec![0; low::THUNKS as usize];
        code[low::ONE as usize] = 1;
        Self { code, fixups: Vec::new(), missing: Vec::new(), known: HashMap::new(), stubs: HashMap::new() }
    }

    /// Offset of the code the menu calls for `target`, which stands at `ps5` on the console.
    pub fn callable(&mut self, ps5: u64, target: Target) -> Result<u32, IcedError> {
        let (address, code) = match target {
            Target::Function { rva: 0, .. } | Target::Native(0) => return self.stub(ps5),
            Target::Native(title::WANTED_QUERY) => (Value::Adapter(Adapter::Wanted), jump()?),
            Target::Native(rva) => (Value::Title(rva), call("i")?),
            Target::Function { rva, params } => (Value::Title(rva), call(params)?),
            Target::Adapter(adapter) => (Value::Adapter(adapter), jump()?),
            Target::Data(_) | Target::Local(_) | Target::Token => unreachable!("{ps5:#x} is not callable"),
        };
        if let Some(&offset) = self.known.get(&target) {
            return Ok(offset);
        }
        let offset = self.append(&code);
        self.fixups.push(Fixup { place: Place::Low, offset: offset + marker_at(&code) as u32, value: address });
        self.known.insert(target, offset);
        Ok(offset)
    }

    /// Notes that the menu called a function nobody has found on Xbox, and returns 0.
    fn stub(&mut self, ps5: u64) -> Result<u32, IcedError> {
        if let Some(&offset) = self.stubs.get(&ps5) {
            return Ok(offset);
        }
        let bit = self.missing.len() as u32;
        assert!(bit < (low::WORLDS - low::MISSING) * 8);
        let here = self.code.len() as u64;
        let mut a = CodeAssembler::new(64)?;
        a.lock().or(byte_ptr(rip_at(low::MISSING + bit / 8)), 1i32 << (bit % 8))?;
        a.xor(eax, eax)?;
        a.xor(edx, edx)?;
        a.vxorps(xmm0, xmm0, xmm0)?;
        a.ret()?;
        let code = a.assemble(here)?;
        let offset = self.append(&code);
        self.missing.push(ps5);
        self.stubs.insert(ps5, offset);
        Ok(offset)
    }

    fn append(&mut self, code: &[u8]) -> u32 {
        let offset = self.code.len();
        self.code.extend_from_slice(code);
        self.code.resize(self.code.len().next_multiple_of(16), 0xcc);
        offset as u32
    }
}

/// A RIP-relative operand. The block is position independent, so its own offsets serve as addresses.
fn rip_at(offset: u32) -> AsmMemoryOperand {
    ptr(offset as u64)
}

/// The port's own functions take System V arguments, so they only need a full address.
fn jump() -> Result<Vec<u8>, IcedError> {
    let mut a = CodeAssembler::new(64)?;
    a.mov(rax, MARKER)?;
    a.jmp(rax)?;
    a.assemble(0)
}

/// Moves System V arguments to where Win64 wants them. `params` has one letter each, `f` for floats.
fn call(params: &str) -> Result<Vec<u8>, IcedError> {
    // From the bottom: 0x20 bytes for the callee, 8 stack arguments, then the incoming registers.
    const INTEGERS: usize = 0x60;
    const FLOATS: usize = 0x90;
    const FRAME: usize = 0xd8;
    const CALLER: usize = FRAME + 8;
    let incoming = [rdi, rsi, rdx, rcx, r8, r9];
    let incoming_floats = [xmm0, xmm1, xmm2, xmm3, xmm4, xmm5, xmm6, xmm7];
    assert!(params.len() <= 12);

    let mut a = CodeAssembler::new(64)?;
    a.sub(rsp, FRAME as i32)?;
    let (mut integers, mut floats, mut stacked) = (0, 0, 0);
    let mut sources = Vec::new();
    for kind in params.bytes() {
        if kind == b'f' && floats < incoming_floats.len() {
            a.movq(qword_ptr(rsp + FLOATS + 8 * floats), incoming_floats[floats])?;
            sources.push(FLOATS + 8 * floats);
            floats += 1;
        } else if kind != b'f' && integers < incoming.len() {
            a.mov(qword_ptr(rsp + INTEGERS + 8 * integers), incoming[integers])?;
            sources.push(INTEGERS + 8 * integers);
            integers += 1;
        } else {
            sources.push(CALLER + 8 * stacked);
            stacked += 1;
        }
    }
    for (index, (source, kind)) in sources.into_iter().zip(params.bytes()).enumerate() {
        let source = qword_ptr(rsp + source);
        match (index, kind) {
            (0..4, b'f') => a.movq([xmm0, xmm1, xmm2, xmm3][index], source)?,
            (0..4, _) => a.mov([rcx, rdx, r8, r9][index], source)?,
            _ => {
                a.mov(rax, source)?;
                a.mov(qword_ptr(rsp + 0x20 + 8 * (index - 4)), rax)?;
            }
        }
    }
    a.mov(rax, MARKER)?;
    a.call(rax)?;
    a.add(rsp, FRAME as i32)?;
    a.ret()?;
    a.assemble(0)
}
