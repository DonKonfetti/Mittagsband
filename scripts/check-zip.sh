#!/bin/bash
# Unpacks the package for Windows or macOS into a new folder and checks contents, signature and start:
# bash scripts/check-zip.sh <package> <new folder>
set -euo pipefail
[ $# = 2 ] || { echo "Expected one package and a new folder: $*"; exit 1; }
package=$1 folder=$2
root=$(cd "$(dirname "$0")/.." && pwd)
[ ! -e "$folder" ] || { echo "$folder already exists"; exit 1; }
if [ "${OS:-}" = Windows_NT ]; then
  # Git Bash has no unzip.
  PACKAGE=$(cygpath -w "$package") FOLDER=$(cygpath -w "$folder") powershell -NoProfile -Command \
    '$ErrorActionPreference = "Stop"; Expand-Archive -LiteralPath $env:PACKAGE -DestinationPath $env:FOLDER'
else
  unzip -q "$package" -d "$folder"
fi
name=$(basename "$package" .zip)
version=${name#Mittagsband-} version=${version%-*-*}
top=$folder/$name
app=Mittagsband.app/Contents

case $name in
*-windows-x64)
  programs=$top
  expected='LICENSE
mittagsband-desktop.exe
mittagsband-mcp.exe
mittagsband.exe
rust-THIRD_PARTY_NOTICES.txt'
  notices=("$top")
  ;;
*-macos-arm64)
  programs=$top/$app/MacOS
  expected="LICENSE
$app/Info.plist
$app/MacOS/mittagsband
$app/MacOS/mittagsband-desktop
$app/MacOS/mittagsband-mcp
$app/Resources/LICENSE
$app/Resources/Mittagsband.icns
$app/Resources/rust-THIRD_PARTY_NOTICES.txt
$app/_CodeSignature/CodeResources
rust-THIRD_PARTY_NOTICES.txt"
  notices=("$top" "$top/$app/Resources")
  ;;
*) echo "Unknown package: $name"; exit 1 ;;
esac

[ "$(ls -A "$folder")" = "$name" ] || { echo 'Files outside the folder of the package'; exit 1; }
files=$(cd "$top" && find . ! -type d | sed 's|^\./||')
diff <(LC_ALL=C sort <<< "$expected") <(LC_ALL=C sort <<< "$files")
for place in "${notices[@]}"; do
  cmp "$root/LICENSE" "$place/LICENSE"
  cmp "$root/licenses/rust-THIRD_PARTY_NOTICES.txt" "$place/rust-THIRD_PARTY_NOTICES.txt"
done

if [[ $name = *-macos-* ]]; then
  minimum=$(plutil -extract LSMinimumSystemVersion raw "$top/$app/Info.plist")
  for program in mittagsband mittagsband-mcp mittagsband-desktop; do
    codesign --verify --strict --verbose=2 "$programs/$program"
    codesign --display --verbose=2 "$programs/$program" 2>&1 | grep -Fx 'Signature=adhoc'
    # A program of the package must not need a newer system than the app states.
    built_for=$(vtool -show-build "$programs/$program" | awk '$1 == "minos" { print $2 }')
    [ "$built_for" = "$minimum" ] || { echo "$program needs macOS $built_for, the app states $minimum"; exit 1; }
  done
  codesign --verify --deep --strict --verbose=2 "$top/Mittagsband.app"
fi
bash "$root/scripts/check-start.sh" "$programs" "$version"
