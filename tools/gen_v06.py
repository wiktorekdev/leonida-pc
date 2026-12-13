#!/usr/bin/env python3
"""LeonidaPC v0.6: turns the PS5 menu (from LeonidaLoader_v0.6.elf) into patch data for the Win64 loader.

    uv run --with capstone --with keystone-engine python -I gen_v06.py LeonidaLoader_v0.6.elf OUTDIR

Writes OUTDIR/menu.so, anims.bin, data.bin, spawn.bin, lhm.bin (the loader's embedded files) and
OUTDIR/patch.bin (format: see pc/v06.c). Every PS5 game address the menu's code uses is rewritten:
  native handler (vaddr, the menu's invoker adds 0x400000)  -> SysV->Win64 thunk to the Xbox handler
  game function (runtime address)                           -> thunk to the Xbox function, or a stub returning 0
  game data                                                 -> Xbox address (64-bit, through a code cave),
                                                               or a zeroed low area when not ported yet
Mappings live in data/map_v06.tsv (PS5 runtime -> Xbox RVA). Thunks, stubs and the zero area sit in one
"low" block below 4 GiB, so their addresses fit the 32-bit `mov r32, imm32` the menu calls through; all data
references (also the zero area and the low block's variables) go through caves with 64-bit addresses.
"""
import collections, gzip, hashlib, json, os, struct, sys
from capstone import Cs, CS_ARCH_X86, CS_MODE_64, x86
from keystone import Ks, KS_ARCH_X86, KS_MODE_64

HERE = os.path.dirname(os.path.abspath(__file__))
MENU_BASE = 0x9200400000
CAVE_BASE = 0x9200600000  # menu span is 0x192000; caves follow
TEXT_SIZE = 0xbcce7
PS5_CODE = (0x400000, 0x93692dc)
PS5_DATA = (0x936c000, 0xebc54f0)

# low block layout
LOW_ONE, LOW_FAKESLOT, LOW_MISSBITS, LOW_THUNKS = 0x0, 0x100, 0x200, 0x1000
LOW_WORLDS = 0xa00
LOW_TRACE = 0x30000  # two bytes per function, entry and return
LOW_POOLS = 0x120  # pc/v06.c refresh_pools: ped, vehicle
ZERO_SIZE = 0x1000000  # separate zeroed area for game data not ported yet

ks = Ks(KS_ARCH_X86, KS_MODE_64)
md = Cs(CS_ARCH_X86, CS_MODE_64)
md.detail = True


def fam(r):
    """64-bit register a sub-register belongs to."""
    legacy = {'al': 'rax', 'ax': 'rax', 'eax': 'rax', 'cl': 'rcx', 'cx': 'rcx', 'ecx': 'rcx', 'dl': 'rdx', 'dx': 'rdx',
              'edx': 'rdx', 'bl': 'rbx', 'bx': 'rbx', 'ebx': 'rbx', 'sil': 'rsi', 'si': 'rsi', 'esi': 'rsi', 'dil': 'rdi',
              'di': 'rdi', 'edi': 'rdi', 'bpl': 'rbp', 'bp': 'rbp', 'ebp': 'rbp', 'spl': 'rsp', 'sp': 'rsp', 'esp': 'rsp'}
    if r in legacy:
        return legacy[r]
    return r.rstrip('dwb') if r.startswith('r') and r[1:2].isdigit() else r


def asm(text, addr):
    enc, _ = ks.asm(text, addr)
    return bytes(enc)


# ---- loader parts (Kyty modMenu.cpp ExtractLoaderImpl) ------------------------------------------------
def extract(f):
    u32 = lambda o: struct.unpack_from('<I', f, o)[0]
    for o in range(16, len(f) - 64):
        if f[o:o + 7] != b'\x7fELF\x02\x01\x01':
            continue
        typ, mach = struct.unpack_from('<HH', f, o + 16)
        shoff, = struct.unpack_from('<Q', f, o + 40)
        phent, phnum, shent, shnum = struct.unpack_from('<HHHH', f, o + 54)
        if typ != 3 or mach != 62 or phent != 56 or not 0 < phnum <= 16 or shent != 64 or not shnum or shoff < 64:
            continue
        n = shoff + shent * shnum
        if o + n <= len(f) and n >= 0x10000:
            menu = f[o:o + n]
            break
    else:
        sys.exit('no embedded menu ELF')
    anims = (o + n + 15) & ~15
    assert f[anims:anims + 4] == b'LAN1'
    data = next(p for p in range(anims + 16, len(f) - 16, 16)
                if f[p:p + 4] == b'LDT1' and u32(p + 12) == 0x200 and u32(p + 4) >= 0x1000)
    alen = u32(anims + 0x1c)
    if (alen + 15) & ~15 != data - anims:
        raise ValueError("unexpected LAN1 size")
    files = {'anims.bin': f[anims:anims + alen], 'data.bin': f[data:data + u32(data + 4)]}
    pos = (data + u32(data + 4) + 15) & ~15
    for magic, name in ((b'LSP1', 'spawn.bin'), (b'LHM1', 'lhm.bin')):
        if f[pos:pos + 4] != magic:
            break
        files[name] = f[pos:pos + u32(pos + 8)]
        pos = (pos + u32(pos + 8) + 15) & ~15
    return menu, files


# ---- layout (Kyty modMenu.cpp DetectLayoutImpl) -------------------------------------------------------
def layout(T):
    find = lambda h, lo=0, hi=len(T): T.find(bytes.fromhex(h), lo, hi)
    tgt = lambda p, opoff, ilen: p + ilen + struct.unpack_from('<i', T, p + opoff)[0]
    L = {}
    g = find('4883bb80feffff000f95c0')
    e = g
    while T[e:e + 4] != b'\x55\x48\x89\xe5':
        e -= 1
    L['guard'], L['entry'] = g, e
    L['flag'] = tgt(find('48833d', e + 0x40, e + 0x140), 3, 8)
    t = find('4c8935', e, e + 0x200)
    L['tramp'] = tgt(t, 3, 7)
    L['open'] = tgt(find('833d', t, t + 0x80), 2, 7)
    for i, (a, n) in enumerate((('488bb080a73e0a488b0d', 7), ('488b3425a0f57d0a488b0d', 8), ('488b3425f0af6c0a488b0d', 8))):
        p = find(a)
        mc = p + n
        L[f'chain{i}'] = tgt(mc, 3, 7)
        end = find('31c0e8', mc, mc + 0x40)
        lo = max([q + 4 for q in range(p - 0x30, p) if T[q:q + 3] == b'\x31\xc0\xe8'] or [p - 0x10])
        picks = [q for q in range(lo, end) if T[q:q + 3] == b'\x48\x8d\x15' and tgt(q, 3, 7) < len(T)]
        L[f'ours{i}'] = tgt(picks[-1] if i == 0 else picks[0], 3, 7)
    for i in range(len(T) - 30):
        if (T[i:i + 3] == b'\x48\x8d\x05' and T[i + 7:i + 9] == b'\x49\xbe' and T[i + 17:i + 23] == bytes.fromhex('488b30488d05')
                and T[i + 27:i + 30] == b'\x48\x8b\x10'):
            L['impA'], L['impB'] = tgt(i, 3, 7), tgt(i + 20, 3, 7)
            break
    L['impTable'] = L['impA'] + 0x18
    return L


# ---- address knowledge --------------------------------------------------------------------------------
def load_tables():
    natives = {}
    for l in open(os.path.join(HERE, 'data/natives_v06.tsv')):
        if not l.startswith('#'):
            h, p, x = l.split()
            natives[int(p, 16)] = int(x, 16)
    fnstarts = {int(l, 16) for l in open(os.path.join(HERE, 'data/ps5_fnstarts.txt')) if not l.startswith('#')}
    xmap = {}  # ps5 runtime -> (kind, xbox rva, sig)
    for l in open(os.path.join(HERE, 'data/map_v06.tsv')):
        l = l.split('#')[0].split()
        if l:
            xmap[int(l[0], 16)] = (l[1], int(l[2], 16), l[3] if len(l) > 3 else '')
    for v, (kind, rva, _) in xmap.items():
        if kind == 'pool' and rva not in (0, 1):
            raise ValueError(f'unknown pool index {rva}')
        if kind == 'native':
            natives[v] = rva  # apply overrides to tables as well as instruction operands
    return natives, fnstarts, xmap


class Low:
    """The block below 2 GiB: thunks, stubs, special variables. Offsets are relative to its runtime base."""

    def __init__(self):
        self.code = bytearray(LOW_THUNKS)
        self.code[LOW_ONE] = 1
        self.relocs = []  # (offset, type, value)
        self.thunks = {}
        self.missing = {}

    def _add(self, b):
        off = len(self.code)
        self.code += b
        self.code += b'\xcc' * (-len(self.code) % 16)
        return off

    def thunk(self, xrva, sig, target='xbox64', source=None):
        """SysV -> Win64 call of title+xrva. sig: one char per parameter, i (integer) or f (float/double)."""
        key = (xrva, sig, target, source)
        if key in self.thunks:
            return self.thunks[key]
        sig = sig or 'i' * 10  # unknown: 6 register + 4 stack integers
        F = 0xd8  # shadow 0x20 | win stack args 0x20..0x5f | int spill 0x60 | xmm spill 0x90 ; entry rsp%16 == 8
        lines = [f'sub rsp, {F:#x}']
        ints = ['rdi', 'rsi', 'rdx', 'rcx', 'r8', 'r9']
        lines += [f'mov [rsp+{0x60 + 8 * i:#x}], {r}' for i, r in enumerate(ints)]
        lines += [f'movq [rsp+{0x90 + 8 * i:#x}], xmm{i}' for i in range(8)]
        ni = nf = ns = 0
        for k, c in enumerate(sig):
            if c == 'f' and nf < 8:
                src, nf = f'[rsp+{0x90 + 8 * nf:#x}]', nf + 1
            elif c != 'f' and ni < 6:
                src, ni = f'[rsp+{0x60 + 8 * ni:#x}]', ni + 1
            else:
                src, ns = f'[rsp+{F + 8 + 8 * ns:#x}]', ns + 1
            if k < 4:
                lines.append(f'movq xmm{k}, {src}' if c == 'f' else f'mov {["rcx", "rdx", "r8", "r9"][k]}, {src}')
            else:
                lines += [f'mov rax, {src}', f'mov [rsp+{0x20 + 8 * (k - 4):#x}], rax']
        assert len(sig) <= 12
        descriptor = target == 'adapter64' and xrva == 4
        if descriptor:
            lines += ['mov r8d, edx', 'mov rdx, rcx', 'lea rcx, [rsp+0x40]']
        lines += ['movabs rax, 0x1122334455667788', 'call rax']
        if descriptor:
            lines += ['mov rax, [rsp+0x40]', 'mov edx, [rsp+0x48]']
        lines += [f'add rsp, {F:#x}', 'ret']
        b = asm('; '.join(lines), 0)
        i = b.index(struct.pack('<Q', 0x1122334455667788))
        # Two RIP-relative byte stores preserve flags and all return registers.
        idx = len(self.thunks)
        assert idx < 1024
        def mark(at, slot):
            return b'\xc6\x05' + struct.pack('<iB', LOW_TRACE + 2 * idx + slot - (at + 7), 1)
        off = len(self.code)
        tail = i + 10  # after the 8-byte address and call rax
        assert b[tail-2:tail] == b'\xff\xd0'
        b = mark(off, 0) + b[:tail] + mark(off + 7 + tail, 1) + b[tail:]
        i += 7
        self._add(b)
        self.relocs.append((off + i, target, xrva))
        self.thunks[key] = off
        return off

    def stub(self, ps5):
        """A game function not ported yet: records that it was called (bit in LOW_MISSBITS) and returns 0."""
        if ps5 not in self.missing:
            idx = len(self.missing)
            assert idx < 0x800 * 8 // 8 * 8  # bitmap 0x200..0xa00
            off = len(self.code)
            b = asm(f'mov eax, {idx}; lock bts dword ptr [rip + {LOW_MISSBITS - (off + 5 + 8):#x}], eax; '
                    'xor eax, eax; xor edx, edx; vxorps xmm0, xmm0, xmm0; ret', off)
            self._add(b)
            self.missing[ps5] = (off, idx)
        return self.missing[ps5][0]


def main():
    loader, out = sys.argv[1], sys.argv[2]
    os.makedirs(out, exist_ok=True)
    menu, files = extract(open(loader, 'rb').read())
    if hashlib.sha256(menu).hexdigest() != '3c08933dc6c2945386f8c0bc01f639c0fb9bea43d670e6ebad1486fc06fb1e76':
        raise ValueError("instruction offsets require Leonida v0.6")
    open(os.path.join(out, 'menu.so'), 'wb').write(menu)
    for k, v in files.items():
        open(os.path.join(out, k), 'wb').write(v)
    T = menu[0x1000:0x1000 + TEXT_SIZE]
    L = layout(T)
    natives, fnstarts, xmap = load_tables()
    low = Low()
    calls = {}
    def binding(v, kind, rva, sig):
        if not rva:
            off = low.stub(v)
        elif kind == 'native' and v == 0x6bbfef0:
            assert rva == 0x3e881f0
            off = low.thunk(3, 'i', 'adapter64', v)
        else:
            off = low.thunk(rva, sig, 'adapter64' if kind == 'adapter' else 'xbox64', v)
        row = calls.setdefault(hex(v), dict(kind=kind, target=rva, offset=off, sites=0))
        assert row['offset'] == off
        row['sites'] += 1
        return off

    menu_patches = []  # (menu offset, bytes)
    menu_relocs = []   # (menu offset, type, value)
    cave = bytearray()
    cave_relocs = []
    stats = collections.Counter()
    todo = collections.Counter()

    def cave_add(text, back):
        nonlocal cave
        addr = CAVE_BASE + len(cave)
        b = asm(text + f'; jmp {MENU_BASE + back:#x}', addr)
        off = len(cave)
        cave += b + b'\xcc' * (-len(b) % 8)
        return off, b

    def jmp_to_cave(site, size, cave_off):
        b = asm(f'jmp {CAVE_BASE + cave_off:#x}', MENU_BASE + site)
        menu_patches.append((site, b + b'\x90' * (size - len(b))))

    # After constructing a ped the menu releases an optional title object.
    # This particular call site has aligned RSP, and the next instruction
    # discards RAX. Win64 passes this in RCX and needs 32 bytes of shadow space.
    if T[0x5d26a:0x5d270] != bytes.fromhex('488b07ff5010'):
        raise ValueError('unexpected ped cleanup')
    cleanup, _ = cave_add('mov rax, [rdi]; mov rcx, rdi; sub rsp, 32; call [rax+16]; add rsp, 32', 0x5d270)
    jmp_to_cave(0x5d26a, 6, cleanup)

    heads = json.load(gzip.open(os.path.join(HERE, 'data/heads.json.gz')))
    insns = []
    for h in heads:
        ins = next(md.disasm(T[h:h + 16], h), None)
        if ins:
            insns.append(ins)
    used_by_call = set()  # 'mov reg, imm' whose register is called within the next few instructions
    for i, ins in enumerate(insns):
        if ins.mnemonic == 'mov' and len(ins.operands) == 2 and ins.operands[1].type == x86.X86_OP_IMM \
                and ins.operands[0].type == x86.X86_OP_REG:
            r = fam(ins.reg_name(ins.operands[0].reg))
            for nx in insns[i + 1:i + 8]:
                if nx.mnemonic in ('call', 'jmp') and nx.operands and nx.operands[0].type == x86.X86_OP_REG \
                        and fam(nx.reg_name(nx.operands[0].reg)) == r:
                    used_by_call.add(ins.address)
                    break

    def classify(v, ins):
        if v in xmap:
            return 'map'
        if v in natives and ins.address not in used_by_call:
            return 'native'
        if v in fnstarts:
            return 'fn'
        if PS5_DATA[0] <= v < PS5_DATA[1]:
            return 'data'
        if PS5_CODE[0] <= v < PS5_CODE[1]:
            unknown[v] += 1
        return None

    def scratch(ins, n):
        used = set()
        for r in list(ins.regs_access()[0]) + list(ins.regs_access()[1]):
            used.add(ins.reg_name(r))
        pool = ['r11', 'r10', 'r9', 'r8', 'rax', 'rcx', 'rdx', 'rbx', 'rsi', 'rdi']
        busy = {fam(r) for r in used}
        return [r for r in pool if r not in busy][:n]

    handled = {}
    zeros = collections.Counter()
    unknown = collections.Counter()
    for ins in insns:
        for op in ins.operands:
            if op.type == x86.X86_OP_IMM:
                v = op.imm & 0xffffffffffffffff
            elif op.type == x86.X86_OP_MEM and op.mem.base != x86.X86_REG_RIP:
                v = op.mem.disp & 0xffffffffffffffff
            else:
                continue
            if not PS5_CODE[0] <= v < PS5_DATA[1]:
                continue
            kind = classify(v, ins)
            if kind is None:
                continue
            form = 'imm' if op.type == x86.X86_OP_IMM else ('abs' if op.mem.base == 0 and op.mem.index == 0 else 'idx')
            movimm = ins.mnemonic == 'mov' and form == 'imm' and ins.operands[0].type == x86.X86_OP_REG and ins.size in (5, 6)
            # target
            if kind == 'map':
                mk, rva, sig = xmap[v]
            elif kind == 'native':
                mk, rva, sig = 'native', natives[v], 'i'
            elif kind == 'fn':
                mk, rva, sig = 'stub', 0, ''
            else:
                mk, rva, sig = 'zero', 0, ''
                zeros[v] += 1
            stats[(kind, mk, form, movimm)] += 1
            if mk in ('fn', 'native', 'stub', 'adapter'):
                if not movimm:
                    todo[f'{ins.address:#x} {ins.mnemonic} {ins.op_str} ({mk})'] += 1
                    continue
                if mk == 'native':  # handler value: the invoker adds 0x400000; rva 0 = not ported yet
                    menu_relocs.append((ins.address + ins.imm_offset, 'low32n', binding(v, mk, rva, sig or 'i')))
                elif mk in ('fn', 'adapter'):
                    menu_relocs.append((ins.address + ins.imm_offset, 'low32', binding(v, mk, rva, sig)))
                else:
                    menu_relocs.append((ins.address + ins.imm_offset, 'low32', binding(v, mk, 0, '')))
            else:  # data: a 64-bit address, always through a cave (nothing below 2 GiB is free in larp's process)
                if handled.get(ins.address):
                    todo[f'{ins.address:#x} {ins.mnemonic} {ins.op_str} (second operand)'] += 1
                    continue
                rtype, rval = {'data': ('xbox64', rva), 'zero': ('zero64', (v - PS5_DATA[0]) % ZERO_SIZE),
                               'pool': ('low64', LOW_POOLS + 8 * rva),
                               'worlds': ('low64', LOW_WORLDS),
                               'one': ('low64', LOW_ONE), 'fakeslot': ('low64', LOW_FAKESLOT + rva)}[mk]
                if movimm:
                    r64 = fam(ins.reg_name(ins.operands[0].reg))
                    off, b = cave_add(f'movabs {r64}, 0x1122334455667788', ins.address + ins.size)
                else:
                    s1, s2 = scratch(ins, 2)
                    push = ['lea rsp, [rsp-0x80]', f'push {s1}', f'push {s2}', f'movabs {s1}, 0x1122334455667788']
                    pop = [f'pop {s2}', f'pop {s1}', 'lea rsp, [rsp+0x80]']
                    ops = ins.op_str
                    if form in ('abs', 'idx'):
                        memtxt = ops[ops.index('['):ops.index(']') + 1]
                        parts = [ins.reg_name(op.mem.base)] if op.mem.base else []
                        if op.mem.index:
                            parts.append(f'{ins.reg_name(op.mem.index)}*{op.mem.scale}')
                        assert 'rsp' not in parts and 'rip' not in parts, ins
                        if parts:
                            push += [f'lea {s2}, [{" + ".join(parts)}]', f'lea {s1}, [{s1} + {s2}]']
                        body = push + [ins.mnemonic + ' ' + ops.replace(memtxt, f'[{s1}]')] + pop
                    elif ins.mnemonic in ('add', 'sub') and ins.operands[0].type == x86.X86_OP_REG and \
                            ins.reg_name(ins.operands[0].reg).startswith('r'):
                        body = push + [f'{ins.mnemonic} {ins.reg_name(ins.operands[0].reg)}, {s1}'] + pop
                    elif ins.mnemonic == 'mov' and ins.operands[0].type == x86.X86_OP_MEM and ops.startswith('qword ptr'):
                        dst = ops[:ops.index(']') + 1]
                        if ins.operands[0].mem.base == x86.X86_REG_RSP:  # the pushes moved rsp
                            m0 = ins.operands[0].mem
                            dst = f'qword ptr [rsp + {m0.disp + 0x90:#x}]' if not m0.index else None
                        if dst is None:
                            todo[f'{ins.address:#x} {ins.mnemonic} {ins.op_str} ({mk})'] += 1
                            continue
                        body = push + [f'mov {dst}, {s1}'] + pop
                    else:  # compares against game vtables and the like: left as they are
                        todo[f'{ins.address:#x} {ins.mnemonic} {ins.op_str} ({mk})'] += 1
                        continue
                    off, b = cave_add('; '.join(body), ins.address + ins.size)
                cave_relocs.append((off + b.index(struct.pack('<Q', 0x1122334455667788)), rtype, rval))
                jmp_to_cave(ins.address, ins.size, off)
                handled[ins.address] = True

    # thunks the runtime calls through the menu's chain slots
    extra = {'acq_orig': low.thunk(0x4E735D0, 'i')}  # Xbox OnAcquire (this)

    # native handler tables in the menu's data (qwords the menu hands to its invoker)
    data_relocs = []
    for o in range(0xbdcf0, 0xbdcf0 + 0x5ab38 - 7, 8):
        v = int.from_bytes(menu[o:o + 8], 'little')
        if v in natives:
            data_relocs.append((o - 0x1000, 'low64n', binding(v, 'native', natives[v], 'i')))

    for k, n in sorted(stats.items(), key=lambda kv: -kv[1]):
        print(f'{n:5} {k}')
    print('not rewritten:', sum(todo.values()))
    for k in list(todo)[:60]:
        print('   ', k)
    print('thunks', len(low.thunks), 'stubs', len(low.missing), 'cave', hex(len(cave)), 'low', hex(len(low.code)),
          'menu patches', len(menu_patches), 'relocs', len(menu_relocs), 'data relocs', len(data_relocs))
    if len(low.code) > LOW_TRACE:
        raise ValueError("low block overlaps coverage")
    for idx, ((rva, sig, target, source), off) in enumerate(low.thunks.items()):
        if source is not None:
            calls[hex(source)].update(trace=idx, reloc=target, value=rva)
    report = {'layout': L, 'missing': {hex(k): v[1] for k, v in low.missing.items()},
              'zero': {hex(k): n for k, n in zeros.most_common()}, 'unhandled': list(todo),
              'unknown': {hex(k): n for k, n in unknown.most_common()}, 'calls': calls}
    tag = int(hashlib.sha256(json.dumps(report, sort_keys=True).encode()).hexdigest()[:8], 16)
    report['tag'] = '%08x' % tag

    # patch.bin
    T_ = {'low32': 0, 'low32n': 1, 'xbox64': 2, 'low64': 3, 'low64n': 4, 'zero64': 5, 'adapter64': 6}
    W = {'menu': 0, 'cave': 1, 'low': 2}
    relocs = [(W['menu'], o, T_[t], v) for o, t, v in menu_relocs + data_relocs] + \
             [(W['cave'], o, T_[t], v) for o, t, v in cave_relocs] + [(W['low'], o, T_[t], v) for o, t, v in low.relocs]
    keys = ['entry', 'guard', 'flag', 'tramp', 'open', 'chain0', 'chain1', 'chain2', 'ours0', 'ours1', 'ours2', 'impA', 'impB',
            'impTable']
    b = bytearray(b'LPC7')
    b += struct.pack('<16Q', *[L[k] for k in keys], extra['acq_orig'], tag << 32 | len(low.thunks))
    b += struct.pack('<IIII', len(menu_patches), len(cave), len(low.code), len(relocs))
    for o, p in menu_patches:
        b += struct.pack('<IH', o, len(p)) + p
    b += cave + bytes(low.code)
    for w, o, t, v in relocs:
        b += struct.pack('<BBxxIQ', w, t, o, v)
    report['sha256'] = hashlib.sha256(b).hexdigest()
    with open(os.path.join(out, 'patch.json'), 'w') as f:
        json.dump(report, f, indent=1)
    open(os.path.join(out, 'patch.bin'), 'wb').write(b)


if __name__ == '__main__':
    main()
