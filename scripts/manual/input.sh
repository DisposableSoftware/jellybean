#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim
# Spec: KEY-6, KEY-11, WIN-6, LOOK-23.
# Run from the repo root after `nix build`, with no Jellybean windows open (headless:
# scripts/manual/headless.sh scripts/manual/input.sh). Screenshots go to $OUT.
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/lib.sh
require_no_instance

T=$(mktemp -d); trap 'cleanup; rm -rf "$T"' EXIT
OUT=${OUT:-$T/shots}; mkdir -p "$OUT"
export XDG_STATE_HOME=$T/state

LOG=$T/log launch "$T/cfg"
check "one window" 1 "$(win_count)"
shot "$OUT/hint-bar.png"

keys -k Escape
sleep 0.5
check "back opens the quit card in the window (KEY-6, LOOK-23)" 1 "$(win_count)"
shot "$OUT/quit-dialog.png"
keys -k Return
sleep 0.4
check "Stay is focused: accept stays (KEY-6)" 1 "$(win_count)"
keys -k Escape
sleep 0.5
keys -k Escape
sleep 0.5
check "back, then back again, stays (KEY-6)" 1 "$(win_count)"

keys -k Escape
sleep 0.5
keys -k Right
keys -k Return
sleep 0.6
check "right then accept quits (KEY-6)" 0 "$(win_count)"
check "the process exits" no "$(kill -0 "$PID" 2>/dev/null && echo yes || echo no)"

# A remapped key shows in the hint bar (WIN-6).
mkdir -p "$T/cfg2/jellybean"
printf '[keybindings]\naccept = x\n' > "$T/cfg2/jellybean/keybindings.ini"
launch "$T/cfg2"
shot "$OUT/hint-bar-remapped.png"
keys -k Escape; sleep 0.4
keys -k Right; keys -k Return; sleep 0.5

[ -s "$T/log" ] && sed "s/^/app: /" "$T/log" | grep -v "^app: *$" | head
echo "screenshots in $OUT"
[ "$FAILS" = 0 ]
