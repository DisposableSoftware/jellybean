#! /usr/bin/env nix-shell
#! nix-shell -i bash -p jq grim wtype python3 util-linux iproute2 bubblewrap pkgsStatic.busybox imagemagick
# shellcheck shell=bash
# Spec: GL-24, UPD-1 to UPD-8, UPD-10.
# The GL AppImage updates itself: from a temp ~/Applications, with a fake Jellyfin server for home
# and a fake release server (JELLYBEAN_RELEASES_URL) offering the same image with bytes appended
# as the next patch version (or the file RELEASE=path, as NEXT_VERSION). The button on home, a
# cancel, the download, the swap, `.previous`, the installer's record, Restart now. The app runs
# under bwrap with /nix hidden and an empty binfmt_misc (as self-update.sh), with
# APPIMAGE_EXTRACT_AND_RUN=1. Run after `nix build .#appimage -o result-appimage-gl`:
#   APPIMAGE=./result-appimage-gl HEADLESS_RES=1280x720 HEADLESS_SCALE=1 OUT=/tmp/shots \
#     scripts/manual/headless.sh scripts/manual/gl-update.sh
cd "$(dirname "$0")/../.." || exit 1
[ -n "${HEADLESS:-}" ] || { echo "run through scripts/manual/headless.sh" >&2; exit 2; }
if [ -z "${GL_UPDATE_NS:-}" ]; then
  exec unshare --user --map-root-user --mount --net env GL_UPDATE_NS=1 bash "$0" "$@"
fi
if [ -d /proc/sys/fs/binfmt_misc ]; then
  mount -t binfmt_misc none /proc/sys/fs/binfmt_misc || { echo "no private binfmt_misc" >&2; exit 2; }
fi
ip link set lo up
. scripts/manual/gl-lib.sh
require_no_instance
FAKE_RUNNER="python3 -I" gl_setup 40 0 0

VERSION=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
IFS=. read -r MAJ MIN PAT <<<"$VERSION"
NEXT=${NEXT_VERSION:-$MAJ.$MIN.$((PAT + 1))}
IMG=${APPIMAGE:-./result-appimage-gl}
[ -f "$IMG" ] || { echo "no $IMG" >&2; exit 2; }
SRV_PID='' NEW_PID=''
finish() {
  [ -z "$NEW_PID" ] || kill "$NEW_PID" 2>/dev/null
  [ -z "$SRV_PID" ] || kill "$SRV_PID" 2>/dev/null
  gl_cleanup
}
trap finish EXIT
export HOME=$T/home XDG_CONFIG_HOME=$T/cfg XDG_DATA_HOME=$T/data
mkdir -p "$HOME/Applications"
A=$HOME/Applications/Jellybean.AppImage
cp -L "$IMG" "$A"; chmod 755 "$A"
OLD_SHA=$(sha256sum "$A" | cut -d' ' -f1)

NAME=Jellybean-$NEXT-x86_64.AppImage
D=$T/srv/download/v$NEXT
mkdir -p "$D" "$T/srv/api"
cp -L "$IMG" "$D/$NAME"; chmod u+w "$D/$NAME"
[ -z "${RELEASE:-}" ] || cp -L "$RELEASE" "$D/$NAME"
[ -n "${RELEASE:-}" ] || printf 'jellybean gl self-update test\n' >>"$D/$NAME"
NEW_SHA=$(sha256sum "$D/$NAME" | cut -d' ' -f1)
SIZE=$(stat -c %s "$D/$NAME")
printf '%s  steam-hero.png\n%s  %s\n' "$(printf '0%.0s' {1..64})" "$NEW_SHA" "$NAME" >"$D/SHA256SUMS"

REC=$XDG_STATE_HOME/jellybean-installer/files.sha256
mkdir -p "${REC%/*}"
printf '%s  %s\n%s  %s\n' "$OLD_SHA" "$A" "$(printf '1%.0s' {1..64})" \
  "$XDG_DATA_HOME/applications/io.github.DisposableSoftware.Jellybean.desktop" >"$REC"
REC_REST=$(tail -n 1 "$REC")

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
DELAY=$(awk -v s="$SIZE" 'BEGIN { printf "%.4f", 14 / (s / 262144) }')
python3 -I -u "$T/server.py" "$T/srv" "$DELAY" >"$T/server.log" 2>&1 &
SRV_PID=$!
for _ in $(seq 50); do
  PORT_R=$(sed -n 's/^port \([0-9]*\)$/\1/p' "$T/server.log" | head -1)
  [ -n "$PORT_R" ] && break
  sleep 0.1
done
[ -n "$PORT_R" ] || { echo "the release server did not start" >&2; exit 1; }
U=http://127.0.0.1:$PORT_R
jq -n --arg tag "v$NEXT" --arg name "$NAME" --argjson size "$SIZE" --arg sha "$NEW_SHA" --arg u "$U" '{
  tag_name: $tag, name: "Notes nobody shows", body: "Never rendered", draft: false, prerelease: false,
  assets: [
    {name: $name, size: $size, digest: ("sha256:" + $sha),
     browser_download_url: ($u + "/download/" + $tag + "/" + $name)},
    {name: "SHA256SUMS", size: 200, digest: null,
     browser_download_url: ($u + "/download/" + $tag + "/SHA256SUMS")}]}' >"$T/srv/api/latest"
export JELLYBEAN_RELEASES_URL=$U/api/latest

cp "$(command -v busybox)" "$T/busybox"
printf '#!/bin/sh\nexec bwrap --dev-bind / / --tmpfs /nix --tmpfs /bin --ro-bind "%s" /bin/busybox --symlink busybox /bin/sh --setenv APPIMAGE_EXTRACT_AND_RUN 1 "%s" "$@"\n' "$T/busybox" "$A" >"$T/run"
chmod +x "$T/run"
BIN=$T/run
pids() { swaymsg -t get_tree | jq -r '.. | objects | select(.app_id? == "'"$APP"'") | .pid'; }
sha() { sha256sum "$1" 2>/dev/null | cut -d' ' -f1; }

echo "== $VERSION offered $NEXT"
LOG=$T/run1.log launch "$T/cfg"
wait_ev home_content || { cat "$T/run1.log"; exit 1; }
sleep 1
OLD_PID=$(pids | head -1)
echo "env in the app: $(tr '\0' '\n' <"/proc/$OLD_PID/environ" | grep -E '^(APPIMAGE|APPDIR|ARGV0)=' | tr '\n' ' ')"
wait_for "the start checks the release server (UPD-2)" "grep -c 'GET /api/latest' $T/server.log" 1
sleep 1
shot "$OUT/gl-update-home.png"
gkeys -k Up
shot "$OUT/gl-update-button-focus.png"
check "the AppImage is untouched before the choice" "$OLD_SHA" "$(sha "$A")"

echo "== cancel (UPD-4)"
gkeys -k Return
sleep 4
shot "$OUT/gl-update-progress.png"
check "it downloads next to the AppImage as .new (UPD-4)" yes "$([ -f "$A.new" ] && echo yes)"
gkeys -k Escape
sleep 1
check "back cancelled it: no .new left" no "$([ -e "$A.new" ] && echo yes || echo no)"
check "the AppImage is untouched" "$OLD_SHA" "$(sha "$A")"
shot "$OUT/gl-update-cancelled.png"

echo "== update (UPD-4 to UPD-7)"
gkeys -k Return
sleep 3
for _ in $(seq 400); do [ -f "$A.previous" ] && [ ! -f "$A.new" ] && break; sleep 0.2; done
sleep 1
shot "$OUT/gl-update-restart.png"
check "the AppImage is the new one (UPD-6)" "$NEW_SHA" "$(sha "$A")"
check "and executable" yes "$([ -x "$A" ] && echo yes)"
check "the old one is kept as .previous" "$OLD_SHA" "$(sha "$A.previous")"
check "no .new left" no "$([ -e "$A.new" ] && echo yes || echo no)"
check "the record's AppImage line has the new hash (UPD-7)" "$NEW_SHA  $A" "$(head -n 1 "$REC")"
check "the rest of the record is the same" "$REC_REST" "$(tail -n 1 "$REC")"
check "the old process is still running" yes "$(kill -0 "$OLD_PID" 2>/dev/null && echo yes)"

echo "== Restart now (UPD-8)"
ASKED=$(grep -c "GET /api/latest" "$T/server.log")
gkeys -k Return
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
  sleep 3
  shot "$OUT/gl-update-restarted.png"
  check "the restarted app offers the remembered version without asking (UPD-2, UPD-3)" yes "$(grep -q . "$XDG_STATE_HOME/jellybean/self-update.ini" && grep -q "latest=$NEXT" "$XDG_STATE_HOME/jellybean/self-update.ini" && echo yes)"
  check "the next start did not ask the release server again within the hour (UPD-2)" "$ASKED" \
    "$(grep -c 'GET /api/latest' "$T/server.log")"
fi
echo "screenshots in $OUT"
[ "$FAILS" = 0 ]
