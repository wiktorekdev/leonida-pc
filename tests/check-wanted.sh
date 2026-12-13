#!/usr/bin/env bash
# Check the actual status rows in replay screenshots for the default 1440p HUD.
set -euo pipefail
export TMPDIR=/var/tmp
shots=${1:?pass the replay directory}
languages=$(tesseract --list-langs)
if grep -qx eng <<<"$languages"; then lang=eng; else lang=afr; fi
for state in wanted clear; do
    result=$(magick "$shots/$state.jpg" -crop 60x35+929+185 -resize 550% -colorspace gray -negate png:- |
        tesseract stdin stdout -l "$lang" --psm 6)
    printf '%s\n' "$result"
    if [[ $state == wanted ]]; then
        [[ $result =~ ^3[[:space:]]*of && $result == *Searching* ]]
    else
        [[ $result =~ ^0[[:space:]]*of && $result == *Clean* ]]
    fi
done
