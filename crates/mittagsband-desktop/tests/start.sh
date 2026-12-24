#!/bin/bash
# Prüft unter Linux (X11) und macOS, dass das Programm ein Fenster öffnet und ohne Zustimmung
# nichts anlegt: bash tests/start.sh <programm> <bild.png>
set -euo pipefail
program=$1 picture=$2
here=$(cd "$(dirname "$0")" && pwd)
data=$(mktemp -d)
mkdir -p "$(dirname "$picture")"
"$program" --data-dir "$data/planung" &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; rm -rf "$data"' EXIT

# Nur ein Fenster dieses Programms zählt; ein AppImage startet es als Kindprozess.
window_shown() {
  local window owner
  for window in $(xdotool search --onlyvisible --name '^Mittagsband$' 2>/dev/null); do
    owner=$(xdotool getwindowpid "$window" 2>/dev/null) || continue
    while [ "${owner:-0}" -gt 1 ]; do
      [ "$owner" = "$pid" ] && return 0
      owner=$(ps -o ppid= -p "$owner" | tr -d ' ')
    done
  done
  return 1
}

shown=
for _ in $(seq 60); do
  kill -0 "$pid" 2>/dev/null || { echo 'Programm hat sich vor dem Öffnen des Fensters beendet'; exit 1; }
  if [ "$(uname)" = Darwin ]; then
    swift "$here/fenster.swift" "$pid" && shown=1 && break
  else
    window_shown && shown=1 && break
  fi
  sleep 0.5
done
[ -n "$shown" ] || { echo 'Kein Fenster gefunden'; exit 1; }

# Das Fenster steht vor seinem Inhalt; das Bild zeigt, ob auch dieser geladen ist.
sleep 5
kill -0 "$pid" || { echo 'Programm hat sich nach dem Öffnen des Fensters beendet'; exit 1; }
if [ "$(uname)" = Darwin ]; then screencapture -x "$picture"; else import -window root "$picture"; fi || echo 'Kein Bild möglich'
[ ! -e "$data/planung" ] || { echo 'Ohne Zustimmung angelegt:'; ls -la "$data/planung"; exit 1; }
echo 'Fenster geöffnet, nichts ohne Zustimmung angelegt'
