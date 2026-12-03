#!/usr/bin/env bash
# Put the SilverBullet server where Tauri expects the sidecar:
#   src-tauri/binaries/silverbullet-<target-triple>[.exe]
#
# Default: download the official prebuilt server of a SilverBullet release.
#   scripts/prepare-sidecar.sh [--release 3.0.1] [--target <triple>]
#
# Or build it from a source checkout (cloned if missing):
#   scripts/prepare-sidecar.sh --source [checkout-dir] [--target <triple>]
# Source builds use --no-default-features, which drops the optional
# headless-Chrome runtime that a read-only viewer doesn't need.
#
# The server needs `silverbullet publish`, available since 3.0.1.
set -euo pipefail
HERE="$(cd "$(dirname "$0")/.." && pwd)"
VERSION="3.0.1"
MODE="release"
SB_SRC="$HERE/../upstream"
TRIPLE="$(rustc -vV | sed -n 's/^host: //p')"

while [ $# -gt 0 ]; do
  case "$1" in
    --release) MODE=release; VERSION="$2"; shift ;;
    --source) MODE=source; if [ $# -gt 1 ] && [[ "$2" != --* ]]; then SB_SRC="$2"; shift; fi ;;
    --target) TRIPLE="$2"; shift ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done

EXT=""; [[ "$TRIPLE" == *windows* ]] && EXT=".exe"
OUT="$HERE/src-tauri/binaries/silverbullet-$TRIPLE$EXT"
mkdir -p "$HERE/src-tauri/binaries"

if [ "$MODE" = release ]; then
  case "$TRIPLE" in
    x86_64-unknown-linux-*) ASSET=linux-x86_64 ;;
    aarch64-unknown-linux-*) ASSET=linux-aarch64 ;;
    x86_64-apple-darwin) ASSET=darwin-x86_64 ;;
    aarch64-apple-darwin) ASSET=darwin-aarch64 ;;
    x86_64-pc-windows-*) ASSET=windows-x86_64 ;;
    *) echo "no prebuilt SilverBullet server for $TRIPLE; use --source" >&2; exit 1 ;;
  esac
  URL="https://github.com/silverbulletmd/silverbullet/releases/download/$VERSION/silverbullet-server-$ASSET.zip"
  TMP="$(mktemp -d)"
  trap 'rm -rf "$TMP"' EXIT
  echo "downloading $URL"
  curl -fsSL -o "$TMP/server.zip" "$URL"
  unzip -q -o "$TMP/server.zip" -d "$TMP/x"
  cp "$TMP/x/silverbullet$EXT" "$OUT"
else
  if [ ! -d "$SB_SRC" ]; then
    git clone --depth 1 https://github.com/silverbulletmd/silverbullet.git "$SB_SRC"
  fi
  cd "$SB_SRC"
  if [ ! -f client_bundle/client/.client/index.html ]; then
    npm ci --no-audit --no-fund
    npm run build
  fi
  cargo build --release -p silverbullet --no-default-features --target "$TRIPLE"
  cp "target/$TRIPLE/release/silverbullet$EXT" "$OUT"
fi
chmod +x "$OUT"
echo "sidecar ready: ${OUT#$HERE/} ($("$OUT" version 2>/dev/null || echo "cross-target, not run"))"
