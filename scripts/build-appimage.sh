#!/usr/bin/env bash
# Builds dist/Jellybean-<version>-x86_64.AppImage with `nix build .#appimage` (PKG-3, PKG-17):
# the SDL3 and OpenGL build, the file a release attaches. With --gtk it builds the GTK image
# as dist/Jellybean-GTK-<version>-x86_64.AppImage with `nix build .#appimage-gtk`; that one is
# never attached to a release.
# Usage: scripts/build-appimage.sh [--gtk]   (prints the path of the AppImage)
set -euo pipefail
cd "$(dirname "$0")/.."

attr=appimage
case ${1:-} in
  "") ;;
  --gtk) attr=appimage-gtk ;;
  *) echo "usage: $0 [--gtk]" >&2; exit 2 ;;
esac
out=$(nix build ".#$attr" --no-link --print-out-paths)
mkdir -p dist
f=dist/$(basename "$out" | sed 's/^[^-]*-//')
rm -f -- "$f"
install -m755 "$out" "$f"
echo "$f"
echo "size: $(du -h "$f" | cut -f1)" >&2
# Old builds left in the store by earlier runs (nothing roots them, `--no-link`) are removed (PKG-18).
scripts/clean-builds.sh --store-only --quiet --yes || true
