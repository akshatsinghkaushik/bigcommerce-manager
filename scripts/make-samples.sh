#!/bin/sh
# Regenerate the sample GIFs in docs/media from real runs against the store.
# Every sample is a short read-only operation: nothing here saves or deletes.
set -eu

BIN="${BIN:-bigcommerce-manager}"
OUT="${OUT:-docs/media}"
mkdir -p "$OUT"

finish() {
  name="$1"
  dir=$("$BIN" session stop 2>/dev/null | sed -n 's/.*"dir": "\([^"]*\)".*/\1/p')
  [ -n "$dir" ] || { echo "no run folder for $name"; return 0; }
  video="$dir/video.mp4"
  [ -f "$video" ] || { echo "no video for $name"; return 0; }
  # The last seconds are the settled page: the screencast's early frames are
  # the loading state, which is honest but useless as a sample.
  ffmpeg -y -v error -sseof -3 -i "$video" \
    -t 12 -vf "fps=6,scale=640:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=64[p];[b][p]paletteuse=dither=bayer:bayer_scale=3" \
    -loop 0 "$OUT/$name.gif"
  if command -v gifsicle >/dev/null 2>&1; then
    gifsicle -O3 --lossy=100 -o "$OUT/$name.gif" "$OUT/$name.gif"
  fi
  printf '%-28s %s\n' "$name.gif" "$(du -h "$OUT/$name.gif" | cut -f1)"
  rm -rf "$dir"
}

export BC_RECORD=1

# The control panel paints a spinner before its content. Without waiting for the
# content, the last seconds of the video are the spinner and the GIF is empty.
wait_for() {
  label="$1"; needle="$2"
  i=0
  while [ "$i" -lt 40 ]; do
    BC_SESSION_LABEL="$label" "$BIN" page --mode text --limit 120 2>/dev/null | grep -q "$needle" && return 0
    sleep 1
    i=$((i + 1))
  done
  echo "warning: $label never showed $needle" >&2
  # Stop the run so the next command cannot append to the failed sample.
  BC_SESSION_LABEL="$label" "$BIN" session stop >/dev/null 2>&1 || true
  return 1
}

BC_SESSION_LABEL=sample-browse-products "$BIN" goto /manage/products >/dev/null 2>&1
wait_for sample-browse-products "View Products"
BC_SESSION_LABEL=sample-browse-products "$BIN" page --mode elements --max 40 >/dev/null 2>&1
sleep 2
finish browse-products

BC_SESSION_LABEL=sample-filter-products "$BIN" goto /manage/products >/dev/null 2>&1
wait_for sample-filter-products "View Products"
BC_SESSION_LABEL=sample-filter-products "$BIN" type "sample" --text "Filter by Keyword" >/dev/null 2>&1
BC_SESSION_LABEL=sample-filter-products "$BIN" click --text "Filter" >/dev/null 2>&1
wait_for sample-filter-products "matched"
sleep 2
finish filter-products

BC_SESSION_LABEL=sample-open-add-product "$BIN" goto /manage/products/add >/dev/null 2>&1
wait_for sample-open-add-product "Add product"
BC_SESSION_LABEL=sample-open-add-product "$BIN" page --mode elements --max 30 >/dev/null 2>&1
sleep 2
finish open-add-product

BC_SESSION_LABEL=sample-customers "$BIN" goto /manage/customers >/dev/null 2>&1
wait_for sample-customers "Customers"
BC_SESSION_LABEL=sample-customers "$BIN" query "table tbody tr" --limit 5 >/dev/null 2>&1
sleep 2
finish customers-list
