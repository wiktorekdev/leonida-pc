# Building

Needs Rust 1.88 or newer. On Windows:

```sh
cargo build --release        # target/release/leonida.dll
```

On Linux, with [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild) and Zig:

```sh
rustup target add x86_64-pc-windows-gnu
cargo zigbuild --release --target x86_64-pc-windows-gnu
```

A release is only the DLL. The menu's file belongs to AlexZero and is never part of it. Set `RUSTFLAGS="--remap-path-prefix=$HOME=~"` for it, or the DLL names your home folder.

## Tests

```sh
cargo test
LEONIDA_ELF=~/Downloads/LeonidaLoader_v0.7.1.elf cargo test -- --include-ignored
```

The second line also translates the real menu. On Windows or Wine it runs the menu against an empty game and opens every page.

## How it works

The DLL finds the game in the emulator's memory, takes the menu out of the original file, and rewrites its machine code for the Xbox build before it starts it. Nothing is prepared ahead of time, and no file of the game or the emulator is changed.

- `src/menu/` rewrites the menu, `data/` maps PS5 addresses to Xbox ones
- `src/runtime/` runs it inside the game: hooks, input, drawing, crash log
- `src/saves/` reads and writes the menu's files
- `src/input/`, `src/entry.rs` pads, keyboard and the text entry page
- `src/addresses.rs` every other fixed address
