#! /usr/bin/env bash
# Runs `cargo test` with the GTK tests that need a display and open windows. Run it
# through scripts/manual/headless.sh so the windows open in a headless sway, never on
# the user's desktop: scripts/manual/headless.sh scripts/manual/unit.sh
cd "$(dirname "$0")/../.." || exit 1
[ -n "${HEADLESS_BUS:-}" ] || { echo "run this through scripts/manual/headless.sh" >&2; exit 2; }
for _ in 1 2 3 4 5; do [ -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" ] && break; sleep 1; done
JELLYBEAN_UI_TESTS=1 nix develop -c cargo test "$@"
