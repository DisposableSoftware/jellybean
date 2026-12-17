#!/usr/bin/env bash
# Builds dist/Jellybean-<version>-x86_64.AppImage with `nix build .#appimage` (PKG-3).
# Usage: scripts/build-appimage.sh   (prints the path of the AppImage)
set -euo pipefail
cd "$(dirname "$0")/.."

out=$(nix build .#appimage --no-link --print-out-paths)
mkdir -p dist
install -m755 "$out" "dist/$(basename "$out" | sed 's/^[^-]*-//')"
f=dist/$(basename "$out" | sed 's/^[^-]*-//')
echo "$f"
echo "size: $(du -h "$f" | cut -f1)" >&2
