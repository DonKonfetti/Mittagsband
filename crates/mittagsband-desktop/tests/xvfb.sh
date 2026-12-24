#!/bin/bash
# Befehl mit eigenem virtuellem Bildschirm, Fensterverwaltung und D-Bus ausführen (Linux):
# bash tests/xvfb.sh node tests/ablauf.mjs ../../target/release/mittagsband-desktop /tmp/bilder
export GDK_BACKEND=x11 NO_AT_BRIDGE=1
exec dbus-run-session -- xvfb-run -a -s '-screen 0 1280x900x24' bash -c 'openbox >/dev/null 2>&1 & sleep 1; "$@"' _ "$@"
