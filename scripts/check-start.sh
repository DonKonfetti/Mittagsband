#!/bin/bash
# Starts all programs of an unpacked or installed package without consent to store data:
# bash scripts/check-start.sh <folder with the programs> <version>
set -euo pipefail
folder=$1 version=$2
root=$(cd "$(dirname "$0")/.." && pwd)
suffix=
home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
export HOME=$home
unset XDG_DATA_HOME XDG_CONFIG_HOME XDG_CACHE_HOME
if [ "${OS:-}" = Windows_NT ]; then
  suffix=.exe
  USERPROFILE=$(cygpath -w "$home")
  export USERPROFILE
fi

"$folder/mittagsband$suffix" help > /dev/null
for program in mittagsband mittagsband-desktop; do
  shown=$("$folder/$program$suffix" --version | tr -d '\r')
  if [ "$shown" != "$program $version" ]; then
    echo "Expected $program $version, got: $shown"
    exit 1
  fi
done
"$folder/mittagsband$suffix" licenses | cmp - "$root/licenses/rust-THIRD_PARTY_NOTICES.txt"
"$folder/mittagsband-desktop$suffix" --help | grep -F 'Mittagsband – Kursplanung'
bash "$root/scripts/check-mcp-start.sh" "$folder/mittagsband-mcp$suffix" "$version"
if [ -n "$(ls -A "$home")" ]; then
  echo 'Created without consent:'
  ls -lAR "$home"
  exit 1
fi
# The counter-check: with consent, the data belongs exactly here.
"$folder/mittagsband$suffix" init > /dev/null
test -e "$home/.mittagsband/mittagsband.sqlite"
echo 'All programs start and create no data without consent'
