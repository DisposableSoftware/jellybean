#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3
# shellcheck shell=bash
# Spec: UPD-3, SET-9. A newer release (a local release server) makes home show `Update to <version>`
# in its bottom row; with none, home shows no update button. Run after `nix build`:
#   HEADLESS_RES=1280x800 HEADLESS_SCALE=1 OUT=/tmp/shots scripts/manual/headless.sh scripts/manual/home-update.sh
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/lib.sh
require_no_instance

T=$(mktemp -d); FAKE=$T/fake; mkdir -p "$FAKE" "$T/cfg/jellybean" "$T/state/jellybean" "$T/srv/api"
trap 'cleanup; kill "${FPID:-}" "${SPID:-}" 2>/dev/null; rm -rf "$T"' EXIT
OUT=${OUT:-$T/shots}; mkdir -p "$OUT"
export XDG_STATE_HOME=$T/state XDG_CACHE_HOME=$T/cache
printf '[window]\nfullscreen = true\n' >"$T/cfg/jellybean/config.ini"
scripts/manual/fake-jellyfin.py "$FAKE" & FPID=$!
for _ in $(seq 50); do [ -s "$FAKE/port" ] && break; sleep 0.2; done
PORT=$(cat "$FAKE/port"); touch "$FAKE/no-qc"
printf '[device]\nid=home-update\n\n[server fake1]\nname=Fake Jelly\naddress=http://127.0.0.1:%s\nuser-name=jellyfan\nuser-id=U1\ntoken=TOK\n' "$PORT" >"$XDG_STATE_HOME/jellybean/accounts.ini"

SP=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
U=http://127.0.0.1:$SP
release() { # release VERSION: the latest release the test server answers with
  jq -n --arg v "$1" --arg u "$U" '{tag_name: ("v" + $v), draft: false, prerelease: false, assets: [
    {name: ("Jellybean-" + $v + "-x86_64.AppImage"), size: 100, digest: null, browser_download_url: ($u + "/a")},
    {name: "SHA256SUMS", size: 100, digest: null, browser_download_url: ($u + "/s")}]}' >"$T/srv/api/latest"
}
(cd "$T/srv" && exec python3 -I -m http.server "$SP" --bind 127.0.0.1 >"$T/srv.log" 2>&1) & SPID=$!
sleep 1
touch "$T/Jellybean.AppImage"; chmod 755 "$T/Jellybean.AppImage"
export JELLYBEAN_RELEASES_URL=$U/api/latest APPIMAGE=$T/Jellybean.AppImage

bottom() { for _ in 1 2 3 4 5 6 7 8; do keys -k Down; done; keys -k Right; keys -k Right; }

release 9.9.9
launch "$T/cfg"; sleep 4
check "start-up asked for the latest release (UPD-2)" yes "$(grep -q 'GET /api/latest' "$T/srv.log" && echo yes)"
bottom
shot "$OUT/home-update-9-9-9.png"
keys -k Right; keys -k Return; sleep 1.5      # Update to 9.9.9: the update screen (UPD-4)
shot "$OUT/home-update-screen.png"
check "the update screen asked for the download (UPD-4)" yes "$(grep -q 'GET /a' "$T/srv.log" && echo yes)"
cleanup; sleep 1

release 0.0.1
rm -f "$XDG_STATE_HOME"/jellybean/self-update.ini "$XDG_STATE_HOME"/jellybean-installer/* 2>/dev/null
launch "$T/cfg"; sleep 4
bottom
shot "$OUT/home-no-update.png"
echo "screenshots in $OUT (home-update-9-9-9: Update to 9.9.9 in the bottom row; home-no-update: no such button)"
[ "$FAILS" = 0 ]
