#!/usr/bin/env bash
# Copy the built packages into dist/ as sb_viewer_<version>_<arch>.<ext>.
#
#   scripts/collect-artifacts.sh [--target <triple>] [--portable]
#
# --portable also collects the app executable as the portable build (only
# meaningful after `tauri build --no-bundle --features embed-server`).
set -euo pipefail
HERE="$(cd "$(dirname "$0")/.." && pwd)"
TRIPLE="$(rustc -vV | sed -n 's/^host: //p')"
PORTABLE=0
while [ $# -gt 0 ]; do
  case "$1" in
    --target) TRIPLE="$2"; shift ;;
    --portable) PORTABLE=1 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done

# (sed, not node: on Windows, Git Bash paths like /d/a/... don't resolve in node)
VERSION="$(sed -n 's/^  "version": *"\([^"]*\)".*/\1/p' "$HERE/src-tauri/tauri.conf.json" | head -1)"
[ -n "$VERSION" ] || { echo "no version in tauri.conf.json" >&2; exit 1; }
case "$TRIPLE" in
  x86_64-*) ARCH=x86_64 ;;
  aarch64-*) ARCH=aarch64 ;;
  *) echo "unknown architecture in $TRIPLE" >&2; exit 1 ;;
esac
BASE="sb_viewer_${VERSION}_${ARCH}"

# `tauri build --target X` builds into target/X/release, plain builds into target/release.
REL="$HERE/src-tauri/target/$TRIPLE/release"
[ -d "$REL/bundle" ] || [ -f "$REL/sb-viewer.exe" ] || REL="$HERE/src-tauri/target/release"
B="$REL/bundle"

mkdir -p "$HERE/dist"
n=0
take() { # take <glob-result> <destination name>
  if [ -f "$1" ]; then
    cp "$1" "$HERE/dist/$2"
    echo "dist/$2"
    n=$((n + 1))
  fi
}
shopt -s nullglob
for f in "$B"/msi/*.msi; do take "$f" "$BASE.msi"; done
for f in "$B"/nsis/*-setup.exe; do take "$f" "${BASE}_setup.exe"; done
for f in "$B"/deb/*.deb; do take "$f" "$BASE.deb"; done
for f in "$B"/appimage/*.AppImage; do take "$f" "$BASE.AppImage"; done
for f in "$B"/dmg/*.dmg; do take "$f" "$BASE.dmg"; done
if [ "$PORTABLE" = 1 ]; then
  EXT=""; [[ "$TRIPLE" == *windows* ]] && EXT=".exe"
  take "$REL/sb-viewer$EXT" "$BASE$EXT"
fi
[ "$n" -gt 0 ] || { echo "no packages found under $B" >&2; exit 1; }
