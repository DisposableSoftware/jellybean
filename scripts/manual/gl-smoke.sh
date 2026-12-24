#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 imagemagick
# shellcheck shell=bash
# Spec: GL-1, GL-2, GL-3, GL-4, GL-8. Opens jellybean-gl on the fake server, looks at home,
# then at the library after a key press, and takes screenshots into $OUT.
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/gl-lib.sh
require_no_instance
gl_setup 250 20 10
T0=$(date +%s%3N)
LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
wait_ev first_frame; wait_ev home_content
echo "first_frame $(($(ev first_frame) - T0)) ms, home_content $(($(ev home_content) - T0)) ms"
sleep 2
shot "$OUT/gl-home.png"
check "one window of the right class (GL-1)" 1 "$(win_count)"
echo "size: $(size)"
gkeys -k Down -k Down -k Down -k Right -k Return
wait_ev library_content; sleep 2
shot "$OUT/gl-library.png"
gkeys -k Down -k Down -k Down; sleep 0.5
shot "$OUT/gl-library-scrolled.png"
echo "shots in $OUT"; cp "$OUT"/*.png "${KEEP:-/tmp/claude-1000/s/498972062314/scratchpad}/" 2>/dev/null
cat "$T/app.log" | head -20
exit $FAILS
