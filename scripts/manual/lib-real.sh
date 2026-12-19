# shellcheck shell=bash
# Helpers for a throwaway REAL Jellyfin server (nixpkgs jellyfin) with generated media.
# Source after lib.sh. real_start sets REAL_DIR, REAL_PORT, REAL_URL, REAL_USER,
# REAL_PASS, REAL_TOKEN, REAL_UID and prints them; real_stop stops it.
# It never touches the user's own Jellyfin: its own port, its own data, config, cache,
# log and media dirs, discovery and UPnP off, bound to 127.0.0.1 only.
# Needs on PATH: curl jq ffmpeg python3 (the scripts using it list them in nix-shell -p).
REAL_USER=tester
REAL_PASS='p@ss word'

real_api() { # real_api METHOD PATH [JSON]: authenticated call, prints the body
  local m=$1 p=$2; shift 2
  curl -sS -X "$m" "$REAL_URL$p" -H 'Content-Type: application/json' \
    -H "Authorization: MediaBrowser Token=\"${REAL_TOKEN:-}\", Client=\"qa\", Device=\"qa\", DeviceId=\"qa\", Version=\"1\"" \
    ${1:+-d "$1"}
}

real_media() { # real_media DIR: ffmpeg-made library
  local m=$1 v a
  mkdir -p "$m/movies" "$m/shows"
  v=(-f lavfi -i testsrc2=size=640x360:rate=24)
  a=(-f lavfi -i sine=frequency=440)
  local mv="$m/movies/Test Movie (2020)"; mkdir -p "$mv"
  for i in $(seq 0 149); do
    printf '%d\n00:%02d:%02d,000 --> 00:%02d:%02d,900\nEmbedded English\n\n' "$i" $((i/60)) $((i%60)) $((i/60)) $((i%60))
    printf '%d\n00:%02d:%02d,000 --> 00:%02d:%02d,900\nExternal Francais\n\n' "$i" $((i/60)) $((i%60)) $((i/60)) $((i%60)) >>"$mv/Test Movie (2020).fr.srt"
  done >"$m/en.srt"
  ffmpeg -loglevel error -y "${v[@]}" "${a[@]}" -f lavfi -i sine=frequency=880 -i "$m/en.srt" \
    -map 0:v -map 1:a -map 2:a -map 3 -t 150 -c:v libx264 -preset ultrafast -pix_fmt yuv420p \
    -c:a aac -c:s srt -metadata:s:a:0 language=eng -metadata:s:a:1 language=fra \
    -metadata:s:s:0 language=eng "$mv/Test Movie (2020).mkv"
  ffmpeg -loglevel error -y -f lavfi -i testsrc2=size=300x450:rate=1 -frames:v 1 "$mv/poster.jpg"
  cat >"$mv/movie.nfo" <<NFO
<movie><title>Test Movie</title><year>2020</year><plot>$(for p in 1 2 3 4 5 6; do printf 'Paragraph %d. A long overview line that goes on and on to check that the title page wraps, caps and scrolls a very long synopsis without breaking the layout. ' "$p"; [ $p -lt 6 ] && printf '\n\n'; done)</plot></movie>
NFO
  mkdir -p "$m/movies/Plain Mp4 (2021)" "$m/movies/Hevc Movie (2022)" "$m/movies/Café \"Quoted\" & Co (2018)"
  ffmpeg -loglevel error -y "${v[@]}" "${a[@]}" -t 30 -c:v libx264 -preset ultrafast -pix_fmt yuv420p -c:a aac \
    -movflags +faststart "$m/movies/Plain Mp4 (2021)/Plain Mp4 (2021).mp4"
  ffmpeg -loglevel error -y "${v[@]}" "${a[@]}" -t 30 -c:v libx265 -preset ultrafast -pix_fmt yuv420p -c:a aac \
    "$m/movies/Hevc Movie (2022)/Hevc Movie (2022).mkv"
  rm -rf "$m/movies/Café \"Quoted\" & Co (2018)"
  local u="$m/movies/Café \"Quoted\" & Co (2018)"; mkdir -p "$u"
  ffmpeg -loglevel error -y "${v[@]}" "${a[@]}" -t 20 -c:v libx264 -preset ultrafast -pix_fmt yuv420p -c:a aac "$u/Café \"Quoted\" & Co (2018).mp4"
  local s e
  for s in 1 2; do
    mkdir -p "$m/shows/Test Show (2019)/Season 0$s"
    for e in 1 2 3; do
      ffmpeg -loglevel error -y "${v[@]}" "${a[@]}" -t 20 -c:v libx264 -preset ultrafast -pix_fmt yuv420p -c:a aac \
        "$m/shows/Test Show (2019)/Season 0$s/Test Show S0${s}E0$e.mp4"
    done
  done
  mkdir -p "$m/shows/Test Show (2019)/Season 00"
  ffmpeg -loglevel error -y "${v[@]}" "${a[@]}" -t 10 -c:v libx264 -preset ultrafast -pix_fmt yuv420p -c:a aac \
    "$m/shows/Test Show (2019)/Season 00/Test Show S00E01.mp4"
  ffmpeg -loglevel error -y -f lavfi -i testsrc2=size=300x450:rate=1 -frames:v 1 "$m/shows/Test Show (2019)/poster.jpg"
}

real_start() { # real_start [DIR]
  REAL_DIR=${1:-$(mktemp -d)}
  mkdir -p "$REAL_DIR"/{data,cache,log,config,media}
  REAL_PORT=$(python3 -c 'import socket;s=socket.socket();s.bind(("127.0.0.1",0));print(s.getsockname()[1])')
  REAL_URL=http://127.0.0.1:$REAL_PORT
  cat >"$REAL_DIR/config/network.xml" <<XML
<?xml version="1.0" encoding="utf-8"?>
<NetworkConfiguration>
  <InternalHttpPort>$REAL_PORT</InternalHttpPort>
  <PublicHttpPort>$REAL_PORT</PublicHttpPort>
  <EnableHttps>false</EnableHttps>
  <AutoDiscovery>false</AutoDiscovery>
  <EnableUPnP>false</EnableUPnP>
  <LocalNetworkAddresses><string>127.0.0.1</string></LocalNetworkAddresses>
</NetworkConfiguration>
XML
  real_media "$REAL_DIR/media"
  local jf; jf=$(nix build nixpkgs#jellyfin --no-link --print-out-paths 2>/dev/null | head -1)
  (setsid "$jf/bin/jellyfin" --service --nowebclient --datadir "$REAL_DIR/data" --configdir "$REAL_DIR/config" \
    --cachedir "$REAL_DIR/cache" --logdir "$REAL_DIR/log" >"$REAL_DIR/server.log" 2>&1 </dev/null &)
  local i; for i in $(seq 120); do grep -q 'Startup complete' "$REAL_DIR/server.log" && break; sleep 1; done
  curl -sf "$REAL_URL/System/Info/Public" >/dev/null || { echo "real jellyfin did not start" >&2; tail "$REAL_DIR/server.log" >&2; return 1; }
  real_api POST /Startup/Configuration '{"UICulture":"en-US","MetadataCountryCode":"US","PreferredMetadataLanguage":"en"}' >/dev/null
  real_api GET /Startup/User >/dev/null
  real_api POST /Startup/User "$(jq -n --arg n "$REAL_USER" --arg p "$REAL_PASS" '{Name:$n,Password:$p}')" >/dev/null
  real_api POST /Startup/RemoteAccess '{"EnableRemoteAccess":true,"EnableAutomaticPortMapping":false}' >/dev/null
  real_api POST /Startup/Complete >/dev/null
  local auth
  auth=$(curl -sS -X POST "$REAL_URL/Users/AuthenticateByName" -H 'Content-Type: application/json' \
    -H 'Authorization: MediaBrowser Client="qa", Device="qa", DeviceId="qa", Version="1"' \
    -d "$(jq -n --arg n "$REAL_USER" --arg p "$REAL_PASS" '{Username:$n,Pw:$p}')")
  REAL_TOKEN=$(jq -r .AccessToken <<<"$auth"); REAL_UID=$(jq -r .User.Id <<<"$auth")
  # The server keeps no resume position (and calls the title played) for anything under 300 s.
  real_api GET /System/Configuration | jq '.MinResumeDurationSeconds=1' | real_api POST /System/Configuration @- >/dev/null
  real_api POST '/Library/VirtualFolders?name=Movies&collectionType=movies&refreshLibrary=false' \
    "{\"LibraryOptions\":{\"PathInfos\":[{\"Path\":\"$REAL_DIR/media/movies\"}],\"EnableRealtimeMonitor\":false}}" >/dev/null
  real_api POST '/Library/VirtualFolders?name=Shows&collectionType=tvshows&refreshLibrary=false' \
    "{\"LibraryOptions\":{\"PathInfos\":[{\"Path\":\"$REAL_DIR/media/shows\"}],\"EnableRealtimeMonitor\":false}}" >/dev/null
  real_api POST /Library/Refresh >/dev/null
  for i in $(seq 120); do
    [ "$(real_api GET "/Items?userId=$REAL_UID&recursive=true&includeItemTypes=Movie,Episode" | jq .TotalRecordCount)" -ge 11 ] && break
    sleep 2
  done
  sleep 3
  printf 'REAL_DIR=%q\nREAL_PORT=%s\nREAL_URL=%s\nREAL_TOKEN=%s\nREAL_UID=%s\n' "$REAL_DIR" "$REAL_PORT" "$REAL_URL" "$REAL_TOKEN" "$REAL_UID" >"$REAL_DIR/env"
  echo "real jellyfin: $REAL_URL  user: $REAL_USER  password: $REAL_PASS  dir: $REAL_DIR"
}

real_attach() { # real_attach DIR: use a server real_start left running (KEEP=1 in real-jellyfin.sh)
  . "$1/env"
}

real_stop() { # found by its own data dir, so nothing else is ever signalled
  [ -n "${REAL_DIR:-}" ] && pkill -f -- "--datadir $REAL_DIR/data" 2>/dev/null; true
}
