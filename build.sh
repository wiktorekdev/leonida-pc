#!/usr/bin/env bash
# Builds LeonidaPC for LarpCity. Needs zig, and uv (capstone + keystone) for the v0.6 patch generator.
#   build/leonida-v06.dll + build/v06/   the original v0.6 menu (needs LeonidaLoader_v0.6.elf, path in $LEONIDA_ELF)
#   build/leonida-pc.dll                 v0.1 rebuilt from the OpenLeonidaLoader source (menu/)
# Install: place leonida-v06.dll in <larp>/mods/ and build/v06/* in <larp>/mods/leonida-v06/ (or leonida-pc.dll alone for v0.1).
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p build
export TMPDIR=/var/tmp ZIG_LOCAL_CACHE_DIR=/var/tmp/zig-cache
cc=(zig cc -target x86_64-windows-gnu -shared -O2 -std=gnu17 -Wall -Wextra)

if [ -n "${LEONIDA_ELF:-}" ]; then
	uv run -q --with capstone==5.0.9 --with keystone-engine==0.9.2 python -I tools/gen_v06.py "$LEONIDA_ELF" build/v06
	python3 tools/audit_v06.py
else
	echo 'DLL-only rebuild. Set LEONIDA_ELF to regenerate matching menu data.' >&2
fi
"${cc[@]}" -o build/leonida-v06.dll pc/v06.c -lkernel32 -luser32

# The legacy v0.1 reconstruction is optional and kept outside this distribution.
if [[ ! -d menu || ! -f pc/pc.c || ${SKIP_LEGACY:-0} == 1 ]]; then
    exit 0
fi
src=()
for file in menu/*.c menu/tables/*.c; do
	case "$file" in */noclothing.c|*/visual.c) continue ;; esac
	src+=("$file")
done
src+=(pc/pc.c)
"${cc[@]}" -mavx2 -mfma -mbmi -mbmi2 -fno-builtin -Imenu -Wno-unused-function \
	-o build/leonida-pc.dll "${src[@]}" -lkernel32 -luser32
ls build/*.dll
