# Build and test on Linux

The prebuilt installers in Releases include the compatibility DLL and its matching patch. The source checkout needs your own Leonida loader to regenerate the patch. Keep the loader outside the repository.

Tested with Zig 0.17.1, Python 3, uv, GCC and Go 1.27 on x86-64 Linux. The build pins Capstone 5.0.9 and Keystone Engine 0.9.2. uv fetches them during the first build. Use a writable `/var/tmp`.

```sh
export TMPDIR=/var/tmp
export LEONIDA_ELF="$HOME/Downloads/LeonidaLoader_v0.6.elf"
export LARP_EXE="$HOME/Larp/bin/larp.exe"
./build.sh
tests/check.sh
./release.sh
```

The two ZIPs and SHA-256 checksums appear in `dist/`. The installer test uses a temporary copy of the supplied LarpCity executable. It checks installation, a repeat run, conflicts and wrong inputs. The packaging script adds only the installer and `INSTALL.txt` to each ZIP. Never upload `build/` or an installed mod directory.

## Checks

- `tests/check.sh` exercises the compatibility layer and all 118834 clip index entries and validates patch structure. Pass `--db path/to/1794606036.json` for the extra native metadata check.
- `tests/check.sh --log /path/to/mods/leonida-v06.log --out build/report.json` records observed entry and return flags in a matching session. Add `--strict` to fail on any missing coverage or mappings. This is expected to fail on the current preview.
- Optional live test on Linux with XWayland, xdotool and ImageMagick. Use a disposable LarpCity copy and a separate Proton prefix, data folder and saves under a directory created by `mktemp -d /var/tmp/leonida-test.XXXXXX`. Its binary must be at `larp/bin/larp.exe` under that directory. Launch it, wait until story mode loads, then run `python3 tests/replay.py "$lab"` with the lab directory in `$lab` and the game window focused. The test changes the wanted level and player model, creates an object and an NPC, and plays an animation. Input timing depends on the frame rate.
- `tests/check-wanted.sh "$lab/replay"` checks the status on screenshots at the default 1440p HUD layout using ImageMagick and Tesseract. Check the screenshots manually if OCR fails.

Zig/LLD can generate a different PE timestamp and PDB identifier when the checkout path changes. The two test builds matched byte for byte outside those 20 bytes. Use the published archive checksums for downloaded releases. The installer deliberately treats a different DLL as a conflict, including a local rebuild.

## Credits

Leonida Menu by AlexZero. The port draws on Kyty’s menu loader, the GTAVI native database and Revenge’s build-specific native metadata.
