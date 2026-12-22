#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim openssl python3
# Spec: ACCT-17, INT-44.
# Run from the repo root after `nix build`, through headless.sh:
#   scripts/manual/headless.sh scripts/manual/tls.sh
# An https fake server with a self-signed certificate: the app refuses it (ACCT-17). Look at
# untrusted.png: it must say the certificate can't be verified, not that https is missing,
# which shows the packaged build loads glib-networking and reaches the TLS handshake
# (INT-44). A successful https session needs a certificate the system trusts, so it is not
# checked here.
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/lib.sh
require_no_instance

T=$(mktemp -d); FAKE=$T/fake; mkdir -p "$FAKE"
trap 'cleanup; [ -n "${FPID:-}" ] && kill "$FPID" 2>/dev/null; rm -rf "$T"' EXIT
OUT=${OUT:-$T/shots}; mkdir -p "$OUT"
export XDG_STATE_HOME=$T/state

openssl req -x509 -newkey rsa:2048 -nodes -keyout "$T/key.pem" -out "$T/cert.pem" -days 2 \
  -subj "/CN=localhost" -addext "subjectAltName=IP:127.0.0.1" 2>/dev/null
scripts/manual/fake-jellyfin.py "$FAKE" "$T/cert.pem" "$T/key.pem" & FPID=$!
for _ in $(seq 50); do [ -s "$FAKE/port" ] && break; sleep 0.2; done
PORT=$(cat "$FAKE/port")

try() { # try SHOT: the first screen is Add server (ACCT-19): Enter address > https://127.0.0.1:PORT
  keys -k Return; sleep 0.5
  keys "https://127.0.0.1:$PORT"; keys -k Return; sleep 2.5
  shot "$1"
}

launch "$T/cfg"; sleep 1
try "$OUT/untrusted.png"
check "the certificate is refused (ACCT-17)" no "$(grep -q 'GET /System/Info/Public' "$FAKE/log" 2>/dev/null && echo yes || echo no)"

echo "screenshots in $OUT"
[ "$FAILS" = 0 ]
