#! /usr/bin/env nix-shell
#! nix-shell -i bash -p wtype jq grim python3 imagemagick
# shellcheck shell=bash
# Spec: GL-P1 to GL-P4. Runs jellybean-gl against the fake server with a 250-title library, lets
# it open the first library and move down to the last title and back up (JELLYBEAN_GL_BENCH),
# and prints one `GLPERF name value` line per measure from the frame log.
#   HEADLESS_RES=1280x720 HEADLESS_SCALE=1 nix develop -c scripts/manual/headless.sh scripts/manual/gl-perf.sh
#   HEADLESS_RES=3840x2160 HEADLESS_SCALE=1 GL_ARGS=--fullscreen ... (a 4K drawable)
# Knobs: PERF_ITEMS (250), PERF_LATENCY (40 ms an answer), PERF_POSTER_LATENCY (30), GL_VSYNC (1, or 0 to
# measure the cost of a frame with the swap not waiting), GL_WARM (1: a second run on the cache of the first).
cd "$(dirname "$0")/../.." || exit 1
. scripts/manual/gl-lib.sh
require_no_instance
gl_setup "${PERF_ITEMS:-250}" "${PERF_LATENCY:-40}" "${PERF_POSTER_LATENCY:-30}"
rm -f "$FAKE/resume-progress"; touch "$FAKE/resume-progress"
say() { echo "GLPERF $1 $2"; }
pct() { # pct FILE P: the P-th percentile of a sorted column file
  awk -v p="$2" '{a[NR]=$1} END{i=int(NR*p/100); if(i<1)i=1; if(i>NR)i=NR; print a[i]}' "$1"
}
stats() { # stats NAME FILE
  sort -n "$2" >"$2.s"; local n; n=$(wc -l <"$2.s")
  say "$1_n" "$n"; say "$1_p50_ms" "$(pct "$2.s" 50)"; say "$1_p95_ms" "$(pct "$2.s" 95)"
  say "$1_p99_ms" "$(pct "$2.s" 99)"; say "$1_max_ms" "$(tail -1 "$2.s")"
}
run() { # run LABEL
  : >"$LOGF"
  local t0; t0=$(date +%s%3N)
  JELLYBEAN_GL_BENCH=scroll JELLYBEAN_GL_BENCH_EXIT=1 JELLYBEAN_GL_FRAMES=1 JELLYBEAN_GL_VSYNC="${GL_VSYNC:-1}" \
    JELLYBEAN_GL_FINISH=${GL_FINISH:-} \
    LOG=$T/app.log launch "$T/cfg" ${GL_ARGS:-}
  for _ in $(seq 300); do [ -n "$(ev rss)" ] && break; sleep 0.2; done
  say "$1_cold_start_to_first_frame_ms" $(($(ev first_frame) - t0))
  say "$1_cold_start_to_home_content_ms" $(($(ev home_content) - t0))
  cp "$LOGF" "${KEEP:-$OUT}/gl-perf-$1.log"
  local a b; a=$(ev bench_start); b=$(ev bench_end)
  say "$1_bench_seconds" "$(( (b - a) ))ms"
  awk -v a="$a" -v b="$b" '$2=="frame" && $1>=a && $1<=b {print $3}' "$LOGF" >"$T/interval"
  awk -v a="$a" -v b="$b" '$2=="frame" && $1>=a && $1<=b {print $4}' "$LOGF" >"$T/cpu"
  awk -v a="$a" -v b="$b" '$2=="frame" && $1>=a && $1<=b {c+=$5; q+=$6; n++} END{printf "GLPERF '"$1"'_draw_calls_per_frame %.1f\nGLPERF '"$1"'_quads_per_frame %.0f\n", c/n, q/n}' "$LOGF"
  stats "$1_frame_interval" "$T/interval"; stats "$1_frame_cpu" "$T/cpu"
  awk -v a="$a" -v b="$b" '$2=="key_to_frame" && $1>=a && $1<=b {print $3}' "$LOGF" >"$T/k2f"
  [ -s "$T/k2f" ] && stats "$1_key_to_frame" "$T/k2f"
  say "$1_rss_mb" "$(awk '$2=="rss"{print int($3/1024)}' "$LOGF")"
  say "$1_rss_peak_mb" "$(awk '$2=="sample"{split($3,a,"="); if(a[2]>m)m=a[2]} END{print int(m/1024)}' "$LOGF")"
  say "$1_textures_max" "$(awk '$2=="sample"{split($4,a,"="); if(a[2]>m)m=a[2]} END{print m}' "$LOGF")"
  cp "$LOGF" "${KEEP:-$OUT}/gl-perf-$1.log"
  cleanup; sleep 1
}
run cold
[ "${GL_WARM:-1}" = 1 ] && run warm
exit 0
