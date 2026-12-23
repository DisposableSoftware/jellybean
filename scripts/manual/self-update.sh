#! /usr/bin/env nix-shell
#! nix-shell -i bash -p jq grim wtype python3 util-linux iproute2 bubblewrap pkgsStatic.busybox
# shellcheck shell=bash
# Spec: UPD-2 to UPD-8, UPD-11, GL-23.
# With a second argument the release offered is that file as it is (not a copy of the running
# one): `self-update.sh Jellybean-0.7.2-x86_64.AppImage Jellybean-0.8.0-x86_64.AppImage` runs
# the real GTK 0.7.2 release and offers it the GL build as 0.8.0 (NEXT_VERSION). The old
# app updates itself to it, `Restart now` starts the GL app, which shows its sign-in notice
# (the saved server has no session) and keeps `.previous`. Both run under bwrap with an empty
# tmpfs over /nix (HIDE_NIX=0 turns that off).
# The real AppImage updates itself: it runs from a temp ~/Applications with APPIMAGE set by
# its own runtime, a server on 127.0.0.1 stands in for GitHub through the
# JELLYBEAN_RELEASES_URL test hook and offers the next patch version (a copy of the same
# AppImage with a few bytes appended, so its hash differs; its SHA256SUMS and API digest
# match), and the screens are driven with keys: the update row, the download (throttled so
# the progress shows), the swap, `.previous`, the installer's record, Restart now, the new
# process, and `.previous` gone after it ran 10 s. Run after scripts/build-appimage.sh:
#   TMPDIR=~/.cache/ae HEADLESS_RES=1280x720 HEADLESS_SCALE=1 OUT=/tmp/shots \
#     scripts/manual/headless.sh scripts/manual/self-update.sh
# The AppImage starts with APPIMAGE_EXTRACT_AND_RUN=1: FUSE does not work in the namespace
# below, so the FUSE mount and Steam's process tracking are only checked on a Steam Machine.
# KEEP=1 keeps the sandbox. Screenshots go to $OUT as selfupdate-*.png.
#
# It runs in its own user, mount and network namespace: an empty binfmt_misc (on NixOS the
# kernel would hand every file with the AppImage magic to appimage-run, which ignores
# --appimage-version) and only loopback, so nothing reaches the network.
cd "$(dirname "$0")/../.." || exit 1
[ -n "${HEADLESS:-}" ] || { echo "run through scripts/manual/headless.sh" >&2; exit 2; }
if [ -z "${SELF_UPDATE_NS:-}" ]; then
  exec unshare --user --map-root-user --mount --net env SELF_UPDATE_NS=1 bash "$0" "$@"
fi
if [ -d /proc/sys/fs/binfmt_misc ]; then
  mount -t binfmt_misc none /proc/sys/fs/binfmt_misc || { echo "no private binfmt_misc" >&2; exit 2; }
fi
ip link set lo up
. scripts/manual/lib.sh
require_no_instance

VERSION=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
IFS=. read -r MAJ MIN PAT <<<"$VERSION"
NEXT=$MAJ.$MIN.$((PAT + 1))
IMG=${1:-dist/Jellybean-$VERSION-x86_64.AppImage}
REL=${2:-}
[ -z "$REL" ] || NEXT=${NEXT_VERSION:-0.8.0}
[ -z "$REL" ] || [ -f "$REL" ] || { echo "no $REL" >&2; exit 2; }
[ -f "$IMG" ] || { echo "no $IMG: run scripts/build-appimage.sh first" >&2; exit 2; }

T=$(mktemp -d)
SRV_PID='' NEW_PID=''
finish() {
  cleanup
  [ -z "$NEW_PID" ] || kill "$NEW_PID" 2>/dev/null
  [ -z "$SRV_PID" ] || kill "$SRV_PID" 2>/dev/null
  if [ -n "${KEEP:-}" ]; then echo "kept $T"; else rm -rf "$T"; fi
}
trap finish EXIT
OUT=${OUT:-$T/shots}; mkdir -p "$OUT"
export HOME=$T/home XDG_CONFIG_HOME=$T/config XDG_DATA_HOME=$T/data
export XDG_STATE_HOME=$T/state XDG_CACHE_HOME=$T/cache
mkdir -p "$HOME/Applications" "$XDG_CONFIG_HOME" "$XDG_STATE_HOME"
# A saved server with no session: start-up opens its sign-in (ACCT-19), and Switch server reaches the
# list, which has the update row (UPD-3). Nothing listens on port 1.
mkdir -p "$XDG_STATE_HOME/jellybean"
printf '[device]\nid=selfupdate\n\n[server s1]\nname=Nowhere\naddress=http://127.0.0.1:1\n' >"$XDG_STATE_HOME/jellybean/accounts.ini"
A=$HOME/Applications/Jellybean.AppImage
cp "$IMG" "$A"; chmod 755 "$A"
OLD_SHA=$(sha256sum "$A" | cut -d' ' -f1)

# The release: the same AppImage with bytes after its squashfs, which nothing reads.
NAME=Jellybean-$NEXT-x86_64.AppImage
D=$T/srv/download/v$NEXT
mkdir -p "$D" "$T/srv/api"
if [ -n "$REL" ]; then cp "$REL" "$D/$NAME"; else
  cp "$IMG" "$D/$NAME"
  printf 'jellybean self-update test\n' >>"$D/$NAME"
fi
NEW_SHA=$(sha256sum "$D/$NAME" | cut -d' ' -f1)
SIZE=$(stat -c %s "$D/$NAME")
printf '%s  steam-hero.png\n%s  %s\n' "$(printf '0%.0s' {1..64})" "$NEW_SHA" "$NAME" >"$D/SHA256SUMS"

# The installer's record (PKG-10), as install-steamos.sh writes it.
REC=$XDG_STATE_HOME/jellybean-installer/files.sha256
mkdir -p "${REC%/*}"
printf '%s  %s\n%s  %s\n' "$OLD_SHA" "$A" "$(printf '1%.0s' {1..64})" \
  "$XDG_DATA_HOME/applications/io.github.DisposableSoftware.Jellybean.desktop" >"$REC"
REC_REST=$(tail -n 1 "$REC")

# Serves $T/srv, the AppImage at about a tenth of its size per second.
cat >"$T/server.py" <<'PY'
import http.server, sys, time
class Slow(http.server.SimpleHTTPRequestHandler):
    def copyfile(self, src, dst):
        while chunk := src.read(1 << 18):
            dst.write(chunk)
            if self.path.endswith(".AppImage"):
                time.sleep(float(sys.argv[2]))
http.server.ThreadingHTTPServer.allow_reuse_address = True
handler = lambda *a, **k: Slow(*a, directory=sys.argv[1], **k)
server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
print("port", server.server_address[1], flush=True)
server.serve_forever()
PY
DELAY=$(awk -v s="$SIZE" 'BEGIN { printf "%.4f", 8 / (s / 262144) }')
python3 -I -u "$T/server.py" "$T/srv" "$DELAY" >"$T/server.log" 2>&1 &
SRV_PID=$!
for _ in $(seq 50); do
  PORT=$(sed -n 's/^port \([0-9]*\)$/\1/p' "$T/server.log" | head -1)
  [ -n "$PORT" ] && break
  sleep 0.1
done
[ -n "$PORT" ] || { echo "the test server did not start" >&2; exit 1; }
U=http://127.0.0.1:$PORT
jq -n --arg tag "v$NEXT" --arg name "$NAME" --argjson size "$SIZE" --arg sha "$NEW_SHA" --arg u "$U" '{
  tag_name: $tag, name: "Notes nobody shows", body: "Never rendered", draft: false, prerelease: false,
  assets: [
    {name: $name, size: $size, digest: ("sha256:" + $sha),
     browser_download_url: ($u + "/download/" + $tag + "/" + $name)},
    {name: "SHA256SUMS", size: 200, digest: null,
     browser_download_url: ($u + "/download/" + $tag + "/SHA256SUMS")}]}' >"$T/srv/api/latest"
export JELLYBEAN_RELEASES_URL=$U/api/latest

if [ "${HIDE_NIX:-1}" = 1 ]; then
  # NixOS's /bin/sh points into /nix/store, which is hidden here, and `Restart now` starts
  # its helper with /bin/sh: a static busybox stands in (SteamOS has a real /bin/sh).
  cp "$(command -v busybox)" "$T/busybox"
  printf '#!/bin/sh\nexec bwrap --dev-bind / / --tmpfs /nix --tmpfs /bin --ro-bind "%s" /bin/busybox --symlink busybox /bin/sh --setenv APPIMAGE_EXTRACT_AND_RUN 1 "%s" "$@"\n' "$T/busybox" "$A" >"$T/run"
else
  printf '#!/bin/sh\nexec env APPIMAGE_EXTRACT_AND_RUN=1 "%s" "$@"\n' "$A" >"$T/run"
fi
chmod +x "$T/run"
BIN=$T/run
pids() { swaymsg -t get_tree | jq -r '.. | objects | select(.app_id? == "'"$APP"'") | .pid'; }
sha() { sha256sum "$1" 2>/dev/null | cut -d' ' -f1; }

echo "== $VERSION offered $NEXT"
LOG=$T/run1.log launch ""
sleep 2
OLD_PID=$(pids | head -1)
echo "APPIMAGE in the app: $(tr '\0' '\n' <"/proc/$OLD_PID/environ" | grep -E '^(APPIMAGE|APPDIR|ARGV0)=' | tr '\n' ' ')"
wait_for "the start checks the test server (UPD-2)" "grep -c 'GET /api/latest' $T/server.log" 1
sleep 1
switch_from_sign_in
shot "$OUT/selfupdate-row.png"
keys -k Up
shot "$OUT/selfupdate-row-focus.png"
keys -k Return
sleep 3
shot "$OUT/selfupdate-progress.png"
check "it downloads next to the AppImage as .new (UPD-4)" yes "$([ -f "$A.new" ] && echo yes)"
check "the AppImage is untouched meanwhile" "$OLD_SHA" "$(sha "$A")"
for _ in $(seq 400); do [ -f "$A.previous" ] && [ ! -f "$A.new" ] && break; sleep 0.2; done
sleep 1
shot "$OUT/selfupdate-restart.png"
check "the AppImage is the new one (UPD-6)" "$NEW_SHA" "$(sha "$A")"
check "and executable" yes "$([ -x "$A" ] && echo yes)"
check "the old one is kept as .previous" "$OLD_SHA" "$(sha "$A.previous")"
check "no .new left" no "$([ -e "$A.new" ] && echo yes || echo no)"
check "the record's AppImage line has the new hash (UPD-7)" "$NEW_SHA  $A" "$(head -n 1 "$REC")"
check "the rest of the record is the same" "$REC_REST" "$(tail -n 1 "$REC")"
check "the AppImage and SHA256SUMS came from the test server" 2 \
  "$(grep -cE "GET /download/v$NEXT/($NAME|SHA256SUMS) " "$T/server.log")"
check "the old process is still running" yes "$(kill -0 "$OLD_PID" 2>/dev/null && echo yes)"

echo "== Restart now (UPD-8)"
ASKED=$(grep -c "GET /api/latest" "$T/server.log")
keys -k Return
for _ in $(seq 50); do kill -0 "$OLD_PID" 2>/dev/null || break; sleep 0.2; done
check "the old process quit" no "$(kill -0 "$OLD_PID" 2>/dev/null && echo yes || echo no)"
for _ in $(seq 150); do
  NEW_PID=$(pids | grep -vx "$OLD_PID" | head -1)
  [ -n "$NEW_PID" ] && break
  sleep 0.2
done
check "a new window from a new process" yes "$([ -n "$NEW_PID" ] && echo yes)"
if [ -n "$NEW_PID" ]; then
  env_of() { tr '\0' '\n' <"/proc/$NEW_PID/environ" | sed -n "s/^$1=//p"; }
  check "its APPIMAGE is the same path" "$A" "$(env_of APPIMAGE)"
  sleep 1
  focus_app
  sleep 1.5
  shot "$OUT/selfupdate-restarted.png"
  if [ -n "$REL" ]; then
    sleep 12
    check "the GL app never deletes .previous, the way back stays (UPD-11)" "$OLD_SHA" "$(sha "$A.previous")"
    check "the GL app shows its notice: it is still running" yes "$(kill -0 "$NEW_PID" 2>/dev/null && echo yes)"
  else
    for _ in $(seq 100); do [ -e "$A.previous" ] || break; sleep 0.2; done
    check ".previous is gone once the new copy ran 10 s (UPD-6)" no \
      "$([ -e "$A.previous" ] && echo yes || echo no)"
  fi
  check "the next start did not ask the server again within the hour (UPD-2)" "$ASKED" \
    "$(grep -c 'GET /api/latest' "$T/server.log")"
fi
[ -z "${SHOW_LOG:-}" ] || { echo "--- app log"; grep -a FOCUS "$T"/run*.log | head -30; }
echo "screenshots in $OUT"
[ "$FAILS" = 0 ]
