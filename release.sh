#!/usr/bin/env bash
# Package only our offline installer and instructions. Run after building the port.
set -euo pipefail
export TMPDIR=/var/tmp
cd "$(dirname "$0")"
tests/check.sh
mkdir -p dist
export CGO_ENABLED=0 GOARCH=amd64
for target in linux windows; do
    exe=Install-Leonida
    if [[ $target == windows ]]; then exe+=.exe; fi
    GOOS=$target go build -trimpath -buildvcs=false -ldflags="-s -w" -o "dist/$exe" install.go
done
tests/install.sh
python3 - <<'PY'
from pathlib import Path
from zipfile import ZipFile, ZipInfo, ZIP_DEFLATED
import hashlib
out = Path('dist')
checksums = []
for target, exe in [('linux', 'Install-Leonida'), ('windows', 'Install-Leonida.exe')]:
    path = out / f'leonida-pc-{target}-x64.zip'
    with ZipFile(path, 'w') as archive:
        for src in [out / exe, Path('README.md'), Path('README.pl.md')]:
            info = ZipInfo(src.name)
            info.create_system = 3
            info.external_attr = (0o100755 if src.name == exe else 0o100644) << 16
            archive.writestr(info, src.read_bytes(), compress_type=ZIP_DEFLATED)
    checksums.append(f'{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.name}\n')
(out / 'SHA256SUMS.txt').write_text(''.join(checksums))
PY
(cd dist && sha256sum -c SHA256SUMS.txt)
