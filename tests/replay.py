#!/usr/bin/env python3
"""Replay v0.6 smoke checks in a fresh, focused lab copy with its own prefix and saves."""
import argparse
from pathlib import Path
import subprocess as sp
import time

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('lab', type=Path)
args = parser.parse_args()
lab = args.lab.resolve()
if lab.parent != Path('/var/tmp') or not lab.name.startswith('leonida-test.'):
    parser.error('expected a separate /var/tmp/leonida-test.* lab')
mods = lab / 'larp/mods'
log = mods / 'leonida-v06/data/leonida/logs/menu.log'
evidence = lab / 'replay'
evidence.mkdir(exist_ok=True)


def x(*args):
    return sp.check_output(['xdotool', *args], text=True).strip()


win = x('getwindowfocus')
pid = x('getwindowpid', win)
exe = ('Z:' + str(lab / 'larp/bin/larp.exe')).replace('/', chr(92))
if exe.encode() not in Path(f'/proc/{pid}/cmdline').read_bytes().split(b'\0'):
    raise SystemExit('Focus the test copy of LarpCity before replay')
if 'P menu open' in log.read_text(errors='replace').rsplit('==== Leonida', 1)[-1]:
    raise SystemExit('Replay requires a fresh session on the default page')


def step(keys, expect, shot=None, timeout=6):
    start = log.stat().st_size
    for key in keys.split():
        if x('getwindowfocus') != win or x('getwindowpid', win) != pid:
            raise SystemExit('Lost focus, stopping replay')
        x('keydown', key, 'sleep', '.09', 'keyup', key, 'sleep', '.24')
    until = time.monotonic() + timeout
    while expect not in log.read_bytes()[start:].decode(errors='replace'):
        if time.monotonic() >= until:
            raise SystemExit(f'No confirmation for {expect!r}')
        time.sleep(.1)
    print(expect, flush=True)
    if shot:
        time.sleep(1)
        sp.run(['import', '-window', win, '-resize', '1050x', str(evidence / (shot + '.jpg'))], check=True)


step('F4', 'P menu open')
step('Down Down Down Return', "page 51 'Wanted Level Menu'")
step('Right Right Right', "'Set wanted stars' 3 3")
step('Return', "'Set wanted stars' a1 v3", 'wanted')
step('Down Return', "'Clear wanted level' a2", 'clear')
step('BackSpace Up Up Return', "page 19 'Player Model Menu'")
step('Return', "page 17 'Model Changer'")
step('Down Down Down Return', "page 18 'Animals: Dogs")
step('Return', "'American Foxhound' -> dog", 'dog', 12)
step('BackSpace Down Down Down Down Return', "page 18 'Animals: Reptiles")
step('Return', "'American Alligator' -> alligator", 'alligator', 12)
step('BackSpace Down Down Down Down Down Down Down Down Down Return', "page 18 'Pedestrians: Men")
step('Return', 'model req 2 idx 1412', 'ped')
time.sleep(4)
start = log.stat().st_size
try:
    step('BackSpace BackSpace BackSpace Down Down Down Down Down Down Down Down Return', "page 64 'Object Spooner", timeout=2)
except SystemExit as error:
    # A camera transition may repeat a down press. Only correct a known top-level page.
    pages = [line for line in log.read_bytes()[start:].decode(errors='replace').splitlines() if ' P page ' in line]
    if 'No confirmation' not in str(error) or not pages or "page 63 'Animations Menu'" not in pages[-1]:
        raise
    step('BackSpace Up Up Return', "page 64 'Object Spooner")
step('Return', "page 91 'Spawn Entity")
step('Down Return', 'spf header 0x3150534c cats 103 props 13412', 'categories')
step('Down Return', "page 73 'Aircon (68)'", 'items')
step('Return', 'spo got ', 'object', 25)
step('BackSpace BackSpace Down Down Return', "page 74 'Peds")
step('Return', "page 75 'Main Characters")
step('Down Return', 'spp made ', 'npc', 12)
step('BackSpace BackSpace BackSpace BackSpace Down Down Return', "page 63 'Animations Menu'")
step('Up '*13 + 'Return', "page 70 'Dances (1362)'")
step('Return '*6, "page 70 'feettogether@generic (2)'")
step('Return', 'anims: dict 0x13cf5914 loaded after', 'clips', 12)
clip_result = log.read_text(errors='replace').rsplit('anims: dict 0x13cf5914 loaded after', 1)[-1].splitlines()[0]
if 'table 0x0,' in clip_result or ', 0 clips' in clip_result:
    raise SystemExit('Animation dictionary has no clips')

start = log.stat().st_size
step('Down Return', 'anim play 0x13cf5914/', 'playing')
time.sleep(2)
outcome = log.read_bytes()[start:].decode(errors='replace')
if not any('anim playing after ' in line and 'frames: 1 ' in line for line in outcome.splitlines()):
    raise SystemExit('Animation playback not confirmed by the game')
print('Animation playback confirmed')
