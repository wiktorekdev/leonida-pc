#!/usr/bin/env bash
# Run only against an isolated copy of the official executable and the user's loader.
set -euo pipefail
export TMPDIR=/var/tmp
cd "$(dirname "$0")/.."
work=$(mktemp -d /var/tmp/leonida-installer.XXXXXX)
trap 'rm -rf "$work"' EXIT
root="$work/Larp with spaces"
mkdir -p "$root/bin"
cp dist/Install-Leonida "$root/"
exe="$root/Install-Leonida"
loader="$root/LeonidaLoader_v0.6.elf"
cp "${LEONIDA_ELF:?set LEONIDA_ELF}" "$loader"
cp "${LARP_EXE:?set LARP_EXE}" "$root/bin/larp.exe"
expect_rejection() {
    if "$exe" "$@" > "$work/result" 2>&1; then
        echo 'Unexpected success' >&2
        exit 1
    fi
}
expect_rejection -check
expect_rejection -loader "$root/bin/larp.exe"
expect_rejection -larp "$work"
test ! -e "$root/mods"
"$exe"
"$exe" -check
cmp "$root/mods/leonida-v06.dll" build/leonida-v06.dll
diff -qr "$root/mods/leonida-v06" build/v06
mkdir "$root/mods/leonida-v06/data"
printf 'keep' > "$root/mods/leonida-v06/data/options"
"$exe" -loader "$loader" -larp "$root"
test "$(cat "$root/mods/leonida-v06/data/options")" = keep
mv "$root/mods/leonida-v06/menu.so" "$work/menu.so"
printf 'conflict' > "$root/mods/leonida-v06/patch.bin"
expect_rejection
test ! -e "$root/mods/leonida-v06/menu.so"
test "$(cat "$root/mods/leonida-v06/patch.bin")" = conflict
echo "Installation, verification, repeat install and conflict checks passed."
