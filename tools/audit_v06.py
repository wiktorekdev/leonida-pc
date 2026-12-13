#!/usr/bin/env python3
"""Check v0.6 call sites, loader relocations and observed calls from a matching game session."""
import argparse
import collections
import hashlib
import json
from pathlib import Path
import re
import struct
import sys

ROOT = Path(__file__).resolve().parents[1]
# Confirmed on both builds outside the named DB. The three cutscene handlers
# use 32-bit registration keys and a one-cell input with a nested pointer.
EXTRA = {
    0x6d95430: (0x4a93300, 'handler literal 0x562E51A9867EED7D'),
    0x6b08150: (0x4c017a0, 'registration 0x0B1756C0 signature 0x31'),
    0x6b08330: (0x4c01860, 'registration 0xB88C8B66 signature 0x31'),
    0x6b07eb0: (0x4c016e0, 'registration 0x7F293527 signature 0x30'),
}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def verify(directory, manifest):
    patch = (directory / 'patch.bin').read_bytes()
    require(hashlib.sha256(patch).hexdigest() == manifest['sha256'], 'patch and manifest mismatch')
    require(patch[:4] == b'LPC7', 'patch version')
    count, tag, np, nc, nl, nr = struct.unpack_from('<6I', patch, 124)
    require(f'{tag:08x}' == manifest['tag'] and count <= 1024, 'coverage header')
    pos = 148
    for _ in range(np):
        site, length = struct.unpack_from('<IH', patch, pos)
        require(length >= 5 and site + length <= 0xbcce7, 'text patch outside menu')
        pos += 6 + length
    pos += nc
    low = patch[pos:pos + nl]
    pos += nl
    require(nl <= 0x30000 and low[0] == 1 and len(patch) == pos + 16 * nr, 'bad block size or HUD flag')
    sites = collections.Counter()
    targets = {}
    for w, t, off, value in struct.iter_unpack('<BBxxIQ', patch[pos:]):
        require(w <= 2 and t <= 6 and off + (4 if t <= 1 else 8) <= (0x192000, nc, nl)[w], 'bad relocation')
        if w == 0:
            require(t in (0, 1, 4) and value < nl, 'bad menu target')
            sites[value, t != 0] += 1
        if w == 2:
            require(t == 2 or (t == 6 and value in range(1, 7)), 'invalid thunk target')
            targets[off] = (t, value)
    for ps, row in manifest['calls'].items():
        off = row['offset']
        require(sites.pop((off, row['kind'] == 'native'), 0) == row['sites'], f'{ps} site count')
        if not row['target']:
            require(ps in manifest['missing'], f'{ps} unreported stub')
            continue
        idx = row['trace']
        require(idx < count, f'{ps} trace index')
        call = low.find(b'\x48\xb8' + bytes.fromhex('8877665544332211ffd0'), off, off + 320)
        require(call >= 0 and targets.get(call+2) == (6 if row['reloc'] == 'adapter64' else 2, row['value']),
                f'{ps} target mismatch')
        for side, addr in enumerate((off, call + 12)):
            disp, flag = struct.unpack_from('<iB', low, addr + 2)
            require(low[addr:addr+2] == b'\xc6\x05' and flag == 1 and
                    addr + 7 + disp == 0x30000 + 2*idx + side, f'{ps} trace write')
    require(not sites, 'unlisted call site')
    for file, field in [('anims.bin', 28), ('spawn.bin', 8), ('data.bin', 4), ('lhm.bin', 8)]:
        path = directory / file
        with path.open('rb') as src:
            size, = struct.unpack_from('<I', src.read(32), field)
        require(path.stat().st_size == size, f'{file} size mismatch')


def analyze(manifest, text, db):
    states, missing = {}, set()
    if text:
        session = text.rsplit('LeonidaPC v0.6 loaded', 1)[-1]
        tag = re.search(r'coverage ([0-9a-f]{8}) count', session)
        require(tag and tag[1] == manifest['tag'], 'log from another build or session not ready')
        for idx, state in re.findall(r'coverage call (\d+) state (\d+)', session):
            states[int(idx)] = int(state)
        missing = {int(i) for i in re.findall(r'missing game function called: stub (\d+)', session)}
    hashes = {0x6bc4550: 0xeb31c3c7a18dfdd6}
    for line in (ROOT / 'tools/data/natives_v06.tsv').read_text().splitlines():
        if line.startswith('#') or not line.strip():
            continue
        h, ps, _ = map(lambda x: int(x, 16), line.split())
        hashes[ps] = h
    names = {}
    if db:
        records = json.loads(db.read_text())
        require(records['build']['pe_timestamp'] == 1794606036, 'native DB build mismatch')
        names = {int(v['id'], 16): (k, int(v['rva'], 16)) for k, v in records['natives'].items()}
    output = {}
    for ps, row in manifest['calls'].items():
        state = states.get(row.get('trace'), 0)
        status = 'returned' if state & 2 else 'entered' if state else 'unseen'
        if not row['target']:
            status = 'stub_hit' if manifest['missing'][ps] in missing else 'stub'
        meta = dict(row, status=status)
        if row['kind'] == 'native':
            h = hashes.get(int(ps, 16))
            if h:
                meta['hash'] = f'0x{h:016X}'
            if int(ps, 16) in EXTRA:
                expected, meta['evidence'] = EXTRA[int(ps, 16)]
                require(row['target'] == expected, f'{ps} manual mapping changed')
            if h in names:
                meta['name'], expected = names[h]
                require(expected == row['target'], f'{ps} native RVA differs from DB')
            elif db and 'evidence' not in meta and row['target']:
                raise ValueError(f'{ps} missing native evidence')
        output[ps] = meta
    return output


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--build', type=Path, default=ROOT / 'build/v06')
    parser.add_argument('--log', type=Path)
    parser.add_argument('--db', type=Path)
    parser.add_argument('--out', type=Path)
    parser.add_argument('--strict', action='store_true', help='fail on incomplete mappings or missing returns')
    args = parser.parse_args()
    manifest = json.loads((args.build / 'patch.json').read_text())
    verify(args.build, manifest)
    text = args.log.read_text(errors='replace') if args.log else ''
    require(not args.log or text, 'empty log')
    rows = analyze(manifest, text, args.db)
    counts = collections.Counter(('native' if r['kind']=='native' else 'function', r['status']) for r in rows.values())
    print('patch', manifest['tag'], 'verified.', sum(r['sites'] for r in rows.values()), 'call sites')
    for k in ('native','function'):
        print(k, ' '.join(f'{st}={counts[k,st]}' for st in ('returned','entered','unseen','stub_hit','stub')))
    print('unresolved data', len(manifest['zero']), 'unhandled operands', len(manifest['unhandled']))
    if args.db:
        print('native RVAs matched by hash', sum('name' in r for r in rows.values()))
        print('additional native mappings checked against manual records', sum('evidence' in r and 'name' not in r for r in rows.values()))
    print('called stubs', ', '.join(k for k, r in rows.items() if r['status']=='stub_hit') or '-')
    if args.out:
        args.out.write_text(json.dumps(dict(tag=manifest['tag'], calls=rows, zero=manifest['zero'],
                                             unhandled=manifest['unhandled'], unknown=manifest['unknown']), indent=2))
    if args.strict and (any(r['status'] != 'returned' for r in rows.values()) or
                        manifest['zero'] or manifest['unhandled']):
        return 2
    return 0


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (ValueError, KeyError, OSError, struct.error, IndexError) as err:
        sys.exit(f'audit error: {err}')
