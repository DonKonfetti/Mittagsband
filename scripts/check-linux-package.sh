#!/bin/bash
# Installs a package in a new container, starts the programs, opens the window and removes the package:
# bash scripts/check-linux-package.sh <package> <image> <folder for the picture>
# The container needs the network for the packages of the distribution. Nothing is installed outside it.
set -euo pipefail

if [ "${1:-}" != --inside ]; then
  [ $# = 3 ] || { echo "Expected one package, an image and a folder: $*"; exit 1; }
  package=$(realpath "$1") image=$2
  mkdir -p "$3"
  pictures=$(realpath "$3")
  root=$(cd "$(dirname "$0")/.." && pwd)
  engine=$(command -v docker || command -v podman) || { echo 'docker or podman is required'; exit 1; }
  exec "$engine" run --rm --security-opt label=disable -v "$root:/source:ro" -v "$(dirname "$package"):/packages:ro" \
    -v "$pictures:/pictures" "$image" bash /source/scripts/check-linux-package.sh --inside "/packages/$(basename "$package")"
fi

package=$2
fail() { echo "$1"; exit 1; }
expected='/usr/bin/mittagsband
/usr/bin/mittagsband-desktop
/usr/bin/mittagsband-mcp
/usr/share/applications/mittagsband-desktop.desktop
/usr/share/icons/hicolor/256x256/apps/mittagsband-desktop.png
/usr/share/licenses/mittagsband/LICENSE
/usr/share/licenses/mittagsband/rust-THIRD_PARTY_NOTICES.txt'

case $package in
*.rpm)
  files=$(rpm -qp --qf '[%{FILEMODES:perms} %{FILENAMES}\n]' "$package" | sed -n 's/^[^d][^ ]* //p')
  requires=$(rpm -qp --requires "$package")
  libraries='webkit2gtk4.1 gtk3'
  scripts=$(rpm -qp --scripts "$package")
  # For cmp and runuser, which the image lacks.
  dnf install -y diffutils util-linux
  version=$(rpm -qp --qf '%{VERSION}' "$package")
  installed() { rpm -q "$1" > /dev/null 2>&1; }
  # Without weak dependencies: the required ones have to suffice.
  install_packages() { dnf install -y --setopt=install_weak_deps=False "$@"; }
  remove_package() { dnf remove -y mittagsband; }
  tools='ImageMagick dbus-daemon desktop-file-utils openbox xdotool xorg-x11-server-Xvfb xorg-x11-xauth'
  ;;
*.deb)
  export DEBIAN_FRONTEND=noninteractive
  expected+=$'\n/usr/share/doc/mittagsband/copyright'
  files=$(dpkg-deb --fsys-tarfile "$package" | tar -t | sed -n 's/^\.\(.*[^/]\)$/\1/p')
  requires=$(dpkg-deb -f "$package" Depends | tr ',' '\n' | sed 's/^ *//')
  libraries='libwebkit2gtk-4.1-0 libgtk-3-0'
  scripts=$(dpkg-deb --ctrl-tarfile "$package" | tar -t | grep -vxE '\./|\./control' || true)
  version=$(dpkg-deb -f "$package" Version)
  installed() { dpkg -s "$1" > /dev/null 2>&1; }
  install_packages() { apt-get install -y --no-install-recommends "$@"; }
  remove_package() { apt-get purge -y mittagsband; }
  tools='dbus desktop-file-utils imagemagick openbox xauth xdotool xvfb'
  apt-get -o Acquire::Retries=3 update
  ;;
*) fail "Unknown package: $package" ;;
esac

echo '--- Contents and dependencies'
[ "$(sort <<< "$files")" = "$(sort <<< "$expected")" ] || fail "Unexpected contents:"$'\n'"$files"
[ -z "$scripts" ] || fail "Unexpected scripts: $scripts"
echo "$requires"
for library in $libraries; do
  grep -qE "^$library( |$)" <<< "$requires" || fail "Does not require $library"
  # Otherwise the container would hide a missing dependency.
  ! installed "$library" || fail "$library was already installed"
done

echo '--- Installation'
install_packages "$package"
for program in mittagsband mittagsband-mcp mittagsband-desktop; do
  linked=$(ldd "/usr/bin/$program")
  ! grep -F 'not found' <<< "$linked" || fail "$program lacks libraries"
done

echo '--- Window'
# The programs have started before the test tools bring further libraries.
# As an ordinary user, who needs the permissions that root ignores.
useradd --create-home tester
as_user() { runuser -u tester -- env HOME=/home/tester "$@"; }
# A copy, because the checkout may be readable for its owner only.
mkdir -p /checks/crates/mittagsband-desktop
cp -r /source/LICENSE /source/licenses /source/scripts /checks/
cp -r /source/crates/mittagsband-desktop/tests /checks/crates/mittagsband-desktop/
chmod -R a+rX /checks
as_user bash /checks/scripts/check-start.sh /usr/bin "${version/\~/-}"
# shellcheck disable=SC2086
install_packages $tools
for notice in LICENSE licenses/rust-THIRD_PARTY_NOTICES.txt; do
  as_user cmp "/checks/$notice" "/usr/share/licenses/mittagsband/$(basename "$notice")"
done
entry=/usr/share/applications/mittagsband-desktop.desktop
as_user desktop-file-validate "$entry"
command=$(sed -n 's/^Exec=//p' "$entry") icon=$(sed -n 's/^Icon=//p' "$entry")
as_user test -r "/usr/share/icons/hicolor/256x256/apps/$icon.png" || fail "The icon $icon of the menu entry is missing"
tests=/checks/crates/mittagsband-desktop/tests
# The window opens with the command of the menu entry.
as_user bash "$tests/xvfb.sh" bash "$tests/start.sh" "$command" /tmp/window/picture.png
cp /tmp/window/picture.png "/pictures/$(basename "$package").png"

echo '--- Removal'
remove_package
! installed mittagsband || fail 'Still installed'
while read -r file; do
  [ ! -e "$file" ] || fail "Left behind: $file"
done <<< "$expected"
[ ! -e /usr/share/licenses/mittagsband ] || fail 'Left behind: /usr/share/licenses/mittagsband'
echo "$(basename "$package"): installed, started and removed"
