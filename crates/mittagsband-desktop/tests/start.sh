#!/bin/bash
# Prüft unter Linux (X11) und macOS, dass das Programm ein Fenster öffnet und ohne Zustimmung
# nichts anlegt: bash tests/start.sh <programm> <bild.png>
set -euo pipefail
program=$1 picture=$2
here=$(cd "$(dirname "$0")" && pwd)
data=$(mktemp -d)
mkdir -p "$(dirname "$picture")"
rm -f "$picture"
# Ohne --data-dir, damit der übliche Ordner im Benutzerverzeichnis geprüft wird. Der Zugang zum
# Bildschirm liegt womöglich im echten.
export XAUTHORITY=${XAUTHORITY:-$HOME/.Xauthority}
HOME=$data "$program" &
pid=$!
cleanup() {
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  # WebKit schreibt beim Beenden womöglich noch in seinen Cache.
  for _ in 1 2 3 4 5; do rm -rf "$data" 2>/dev/null && return; sleep 0.2; done
  echo "Nicht gelöscht: $data"
}
trap cleanup EXIT

# Nur ein Fenster dieses Programms zählt.
window_shown() {
  local window
  for window in $(xdotool search --onlyvisible --name '^Mittagsband$' 2>/dev/null); do
    [ "$(xdotool getwindowpid "$window" 2>/dev/null)" = "$pid" ] && return 0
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
if [ "$(uname)" = Darwin ]; then screencapture -x "$picture"; else import -window root "$picture"; fi
[ -s "$picture" ] || { echo 'Kein Bild entstanden'; exit 1; }
[ ! -e "$data/.mittagsband" ] || { echo 'Ohne Zustimmung angelegt:'; ls -la "$data/.mittagsband"; exit 1; }
echo 'Fenster geöffnet, nichts ohne Zustimmung angelegt'
