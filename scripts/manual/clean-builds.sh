#!/usr/bin/env bash
# Spec: PKG-18. clean-builds.sh in a fake repo: the dry run lists and removes nothing, --yes removes
# only what was listed, the newest images and the current version's `result` stay, a rooted store
# path stays, a dead Jellybean one goes (CLEAN_MIN_AGE=0 so a path made a second ago counts as old).
cd "$(dirname "$0")/../.." || exit 1
FAILS=0
check() { if [ "$2" = "$3" ]; then echo "PASS  $1"; else echo "FAIL  $1 (expected '$2', got '$3')"; FAILS=$((FAILS + 1)); fi; }

T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
mkdir -p "$T/repo/scripts" "$T/repo/dist" "$T/jellybean-wt"
cp scripts/clean-builds.sh "$T/repo/scripts/"
printf '[package]\nname = "jellybean"\nversion = "0.4.0"\n' >"$T/repo/Cargo.toml"
for v in 0.1.0 0.2.0 0.3.0 0.4.0; do
  echo x >"$T/repo/dist/Jellybean-$v-x86_64.AppImage"; mkdir "$T/repo/dist/v$v"; echo x >"$T/repo/dist/v$v/SHA256SUMS"
done
echo x >"$T/repo/dist/Jellybean-GL-0.0.9-x86_64.AppImage"
echo x >"$T/repo/dist/notes.txt"

mk() { d=$(mktemp -d); echo "$1 $RANDOM$RANDOM" >"$d/$1"; nix-store --add "$d/$1"; }
DEAD=$(mk jellybean-clean-test-dead)
KEPT=$(mk jellybean-clean-test-kept); nix-store --realise --add-root "$T/gcroot" "$KEPT" >/dev/null
CUR=$(mk jellybean-0.4.0); OLD=$(mk jellybean-0.3.0)
ln -s "$CUR" "$T/repo/result"; ln -s "$OLD" "$T/jellybean-wt/result"; ln -s /etc "$T/jellybean-wt/result-other"

cd "$T/repo" || exit 1
export CLEAN_MIN_AGE=0
out=$(scripts/clean-builds.sh --keep 2)
check "the dry run lists the old images" yes "$(echo "$out" | grep -q 'would remove dist/Jellybean-GL-0.0.9' && echo "$out" | grep -q 'would remove dist/Jellybean-0.1.0' && echo yes)"
check "the dry run removes nothing from dist" 10 "$(ls dist | wc -l)"
check "the dry run keeps the links" yes "$([ -L "$T/jellybean-wt/result" ] && echo yes)"
check "the dry run keeps the dead path" yes "$([ -e "$DEAD" ] && echo yes)"
check "the dry run says it removed nothing" yes "$(echo "$out" | grep -q 'a dry run' && echo yes)"

scripts/clean-builds.sh --keep 2 --yes >/dev/null
check "the newest two images stay" "Jellybean-0.3.0-x86_64.AppImage Jellybean-0.4.0-x86_64.AppImage notes.txt v0.3.0 v0.4.0" "$(ls dist | tr '\n' ' ' | sed 's/ $//')"
check "the old version folders went with their images" no "$([ -e dist/v0.1.0 ] && echo yes || echo no)"
check "the repo result of the current version stays" yes "$([ -L result ] && echo yes)"
check "a sibling worktree's old result link went" no "$([ -L "$T/jellybean-wt/result" ] && echo yes || echo no)"
check "a link that is not to a Jellybean build stays" yes "$([ -L "$T/jellybean-wt/result-other" ] && echo yes)"
check "the dead Jellybean path went" no "$([ -e "$DEAD" ] && echo yes || echo no)"
check "the rooted Jellybean path stays" yes "$([ -e "$KEPT" ] && echo yes)"
rm -f "$T/gcroot"; nix-store --delete "$KEPT" "$CUR" "$OLD" >/dev/null 2>&1
exit $FAILS
