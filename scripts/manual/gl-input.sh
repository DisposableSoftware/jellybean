#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 imagemagick
# shellcheck shell=bash
# Spec: GL-6. A virtual SDL gamepad (SDL_AttachVirtualJoystick, so the real SDL mapping and
# event path run, with no real device) presses buttons from JELLYBEAN_GL_PAD; the app's own
# focus log says where they led. Not a real pad: only SDL's own mapping of a virtual one.
#   HEADLESS_RES=1280x720 HEADLESS_SCALE=1 nix develop -c scripts/manual/headless.sh scripts/manual/gl-input.sh
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/gl-lib.sh
require_no_instance
gl_setup 250 0 0
export JELLYBEAN_GL_PAD="down,down,down,right,a,down,down,rb,right,b,stickdown"
export JELLYBEAN_GL_PAD_DELAY=2500
LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
for _ in $(seq 60); do [ "$(grep -c ' focus ' "$LOGF")" -ge 10 ] && break; sleep 0.5; done
sleep 1
mapfile -t F < <(awk '$2=="focus"{$1="";$2="";print}' "$LOGF" | sed 's/^ *//')
printf '%s\n' "${F[@]}"
check "the pad was found by SDL (a gamepad mark)" yes "$(grep -q ' gamepad ' "$LOGF" && echo yes)"
check "d-pad down x3 reaches the Libraries row (on Search), right the first library" "home 3 0" "${F[2]:-}"
check "A opens the library" "library card 0 top 0" "${F[4]:-}"
check "down, down moves two rows" "library card 14 top 1" "${F[6]:-}"
check "the right shoulder jumps a screen of rows" "library card 28 top 3" "${F[7]:-}"
check "d-pad right moves one card" "library card 29 top 3" "${F[8]:-}"
check "B goes back to home" "home 3 1" "${F[9]:-}"
check "the left stick held down repeats Down (GL-6)" yes "$([ "${#F[@]}" -ge 12 ] && echo yes)"
cp "$LOGF" "${KEEP:-$OUT}/gl-input.log"
shot "$OUT/gl-input.png"
cp "$OUT"/gl-input.png "${KEEP:-/tmp/claude-1000/s/498972062314/scratchpad}/" 2>/dev/null
exit $FAILS
