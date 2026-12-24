#!/usr/bin/env bash
# Removes old Jellybean builds (PKG-18). A dry run unless --yes is given.
# Usage: scripts/clean-builds.sh [--yes] [--keep N] [--cargo] [--store-only]
#   --keep N      keep the newest N AppImages in dist/ (default 2)
#   --cargo       also `cargo clean` the repo and the sibling jellybean-* worktrees
#   --store-only  only step 3 (the Nix store); build-appimage.sh uses this
# It never runs a store-wide garbage collection: only Jellybean paths are deleted.
set -euo pipefail
cd "$(dirname "$0")/.."

yes=0 keep=2 cargo=0 store_only=0 quiet=0
while [ $# -gt 0 ]; do
  case $1 in
    --yes) yes=1 ;;
    --keep) keep=${2:?--keep needs a number}; shift ;;
    --cargo) cargo=1 ;;
    --store-only) store_only=1 ;;
    --quiet) quiet=1 ;;
    *) echo "usage: $0 [--yes] [--keep N] [--cargo] [--store-only]" >&2; exit 2 ;;
  esac
  shift
done
case $keep in ''|*[!0-9]*) echo "--keep needs a number" >&2; exit 2 ;; esac

say() { [ "$quiet" = 1 ] || echo "$@"; }
mode=$([ "$yes" = 1 ] && echo "removing" || echo "would remove")
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
freed=0
add_kb() { freed=$((freed + $1)); }
kb() { du -sk --apparent-size "$@" 2>/dev/null | awk '{s+=$1} END {print s+0}'; }

if [ "$store_only" = 0 ]; then
  say "== dist/: keep the newest $keep AppImages"
  if [ -d dist ]; then
    mapfile -t images < <(ls dist 2>/dev/null | grep -E '^Jellybean(-GTK|-GL)?-[0-9]+\.[0-9]+\.[0-9]+-x86_64\.AppImage$' | sed -E 's/^Jellybean(-GTK|-GL)?-([0-9.]+)-.*/\2 &/' | sort -V | awk '{print $2}')
    total=${#images[@]}
    if [ "$total" -gt "$keep" ]; then
      for f in "${images[@]:0:$((total - keep))}"; do
        v=$(echo "$f" | sed -E 's/^Jellybean(-GTK|-GL)?-([0-9.]+)-.*/\2/')
        paths=("dist/$f")
        [ -d "dist/v$v" ] && paths+=("dist/v$v")
        s=$(kb "${paths[@]}"); add_kb "$s"
        say "$mode ${paths[*]} ($((s / 1024)) MiB)"
        [ "$yes" = 1 ] && rm -rf -- "${paths[@]}"
      done
    else
      say "nothing to remove ($total image(s))"
    fi
  fi

  say "== result links to Jellybean builds"
  roots=(.)
  for w in ../jellybean-*; do [ -d "$w" ] && roots+=("$w"); done
  for r in "${roots[@]}"; do
    for l in "$r"/result*; do
      [ -L "$l" ] || continue
      t=$(readlink "$l")
      case $t in /nix/store/*-[Jj]ellybean*) ;; *) continue ;; esac
      if [ "$r" = . ] && [ "$(basename "$l")" = result ] && [[ $t == *"-jellybean-$version" ]]; then
        say "keep $l (the current version $version)"; continue
      fi
      say "$mode $l -> ${t##*/nix/store/}"
      [ "$yes" = 1 ] && rm -f -- "$l"
    done
  done
fi

say "== Nix store: Jellybean paths that nothing roots and are older than 60 minutes"
mapfile -t dead < <(nix-store --gc --print-dead 2>/dev/null | grep -E '/[a-z0-9]{32}-[Jj]ellybean' || true)
old=()
for p in "${dead[@]}"; do
  [ -e "$p" ] || continue
  # Store files all have mtime 1, so the age is the time the path was registered.
  reg=$(nix path-info --json --json-format 1 "$p" 2>/dev/null | grep -o '"registrationTime":[0-9]*' | cut -d: -f2 || true)
  [ -n "$reg" ] && [ $(( $(date +%s) - reg )) -lt "${CLEAN_MIN_AGE:-3600}" ] && continue
  old+=("$p")
done
if [ "${#old[@]}" -gt 0 ]; then
  s=$(kb "${old[@]}"); add_kb "$s"
  say "$mode ${#old[@]} store path(s), $((s / 1024)) MiB"
  for p in "${old[@]}"; do say "  ${p#/nix/store/}"; done
  if [ "$yes" = 1 ]; then
    nix-store --delete "${old[@]}" >/dev/null 2>&1 || {
      for p in "${old[@]}"; do nix-store --delete "$p" >/dev/null 2>&1 || say "kept (in use): ${p#/nix/store/}"; done
    }
  fi
else
  say "nothing to remove"
fi

if [ "$cargo" = 1 ] && [ "$store_only" = 0 ]; then
  say "== cargo target folders"
  for r in . ../jellybean-*; do
    [ -d "$r/target" ] || continue
    s=$(kb "$r/target"); add_kb "$s"
    say "$mode $r/target ($((s / 1024)) MiB)"
    [ "$yes" = 1 ] && rm -rf -- "$r/target"
  done
fi

say "== $([ "$yes" = 1 ] && echo freed || echo "would free") about $((freed / 1024)) MiB"
[ "$yes" = 1 ] || say "(a dry run: nothing was removed; run with --yes)"
