#!/usr/bin/env bash
# Open a note with an AppImage on a screen that isn't there, and take its picture.
set -euo pipefail
app=$(realpath "$1")
out=$(dirname "$app")
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/Notes/.obsidian" "$tmp/home"
printf '# It works 🎉\n\nSome **bold** text and a [[link]].\n\n- [x] Done\n' > "$tmp/Notes/Hello.md"

"$app" --appimage-extract-and-run --version

cat > "$tmp/run.sh" <<'IN'
set -u
"$1" --appimage-extract-and-run "$2" > "$3/try.log" 2>&1 &
pid=$!
sleep 15
import -window root "$3/try.png"
if ! kill -0 $pid; then echo "It stopped:"; cat "$3/try.log"; exit 1; fi
title=$(xdotool search --onlyvisible --class europium getwindowname)
kill $pid
cat "$3/try.log"
echo "Window: $title"
[ "$title" = "Notes - Europium" ]
IN
env -u WAYLAND_DISPLAY HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/home/.config" XDG_DATA_HOME="$tmp/home/.local/share" \
    xvfb-run -a -s "-screen 0 1280x800x24" bash "$tmp/run.sh" "$app" "$tmp/Notes/Hello.md" "$out"
# Something is drawn, not one color.
[ "$(identify -format '%k' "$out/try.png")" -gt 50 ]
