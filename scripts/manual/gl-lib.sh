# Helpers for the jellybean-gl checks (spec/renderer.md). Source from a script run in the
# repo root, under headless.sh, inside `nix develop` (SDL3 and libmpv come from the devshell):
#   nix develop -c cargo build --release --features gl --bin jellybean-gl
#   HEADLESS_RES=1280x720 HEADLESS_SCALE=1 nix develop -c scripts/manual/headless.sh scripts/manual/gl-smoke.sh
# Everything lives in a private temp dir: state, config, cache and the fake server.
. scripts/manual/lib.sh
BIN=${GL_BIN:-./target/release/jellybean-gl}
[ -n "${HEADLESS:-}" ] || { echo "run under scripts/manual/headless.sh" >&2; exit 2; }
export SDL_VIDEODRIVER=wayland

gl_setup() { # gl_setup ITEMS LATENCY
  T=$(mktemp -d); FAKE=$T/fake; mkdir -p "$FAKE" "$T/cfg/jellybean" "$T/state/jellybean" "$T/cache"
  export XDG_STATE_HOME=$T/state XDG_CACHE_HOME=$T/cache
  LOGF=$T/perf.log; export JELLYBEAN_PERF=$LOGF; : >"$LOGF"
  : >"$T/cfg/jellybean/config.ini"
  ${FAKE_RUNNER:-} scripts/manual/fake-jellyfin.py "$FAKE" & FPID=$!
  for _ in $(seq 50); do [ -s "$FAKE/port" ] && break; sleep 0.2; done
  PORT=$(cat "$FAKE/port")
  [ "${1:-250}" = none ] || echo "${1:-250}" >"$FAKE/count"; echo "${2:-0}" >"$FAKE/latency"; echo "${3:-0}" >"$FAKE/poster-latency"
  touch "$FAKE/extra-rows" "$FAKE/no-qc" "$FAKE/resume-progress"
  printf '[device]\nid=gldevice\n\n[server s1]\nname=Fake Jelly\naddress=http://127.0.0.1:%s\nuser-name=jellyfan\nuser-id=U1\ntoken=TOK\n' \
    "$PORT" >"$T/state/jellybean/accounts.ini"
  OUT=${OUT:-$T/shots}; mkdir -p "$OUT"
  trap 'gl_cleanup' EXIT
}
gl_cleanup() { cleanup; [ -n "${FPID:-}" ] && kill "$FPID" 2>/dev/null; rm -rf "${T:-/nonexistent}"; }

ev() { awk -v n="$1" -v k="${2:-1}" '$2==n{c++; if(c==k){print $1; exit}}' "$LOGF"; }
wait_ev() { for _ in $(seq 150); do [ -n "$(ev "$1" "${2:-1}")" ] && return 0; sleep 0.2; done; echo "timed out waiting for $1 #${2:-1}" >&2; return 1; }
gkeys() { # gkeys WTYPE-ARGS...: like keys, with less waiting
  if [ "$(active .class)" != "$APP" ]; then echo "$APP lost focus; stopping" >&2; cleanup; exit 3; fi
  wtype -d 40 -k Shift_L "$@"; sleep 0.3
}
# wait_anim: until the last scroll started has ended (an `anim_idle` after it), so an offset read
# after a key is the settled one (GL-80). JELLYBEAN_GL_ANIM=0 makes this return at once.
wait_anim() {
  for _ in $(seq 100); do
    [ "$(awk '$2=="anim_idle"||($2=="scroll_anim"&&$3=="start"){l=$2} END{print l}' "$LOGF")" != scroll_anim ] && return 0
    sleep 0.1
  done
  echo "timed out waiting for the animation to end" >&2; return 1
}
