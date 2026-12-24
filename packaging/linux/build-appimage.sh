#!/usr/bin/env bash
# Builds dist/GhostTools-<version>-x86_64.AppImage.
#
# Needs linuxdeploy (https://github.com/linuxdeploy/linuxdeploy) on PATH or in
# $LINUXDEPLOY. Build on the oldest distribution you want to support: the
# AppImage needs at least the glibc version of the build machine.
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
cd "$root"
linuxdeploy=${LINUXDEPLOY:-linuxdeploy}
command -v "$linuxdeploy" >/dev/null || {
    echo "linuxdeploy not found; put it on PATH or set LINUXDEPLOY" >&2
    exit 1
}
version=$(sed -n 's/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -n 1)
target=${CARGO_TARGET_DIR:-target}

cargo build --locked --release --bin ghosttools-linux

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/AppDir"
install -Dm644 LICENSE "$app/usr/share/licenses/ghosttools/LICENSE"
install -Dm644 THIRD_PARTY.md "$app/usr/share/licenses/ghosttools/THIRD_PARTY.md"
install -Dm644 ui/mark.png "$work/ghosttools-linux.png"

# The window toolkit opens these at run time, so linuxdeploy cannot see them
# and a fresh system may not have them.
libraries=()
for name in libxkbcommon-x11.so.0 libXcursor.so.1 libXi.so.6; do
    file=$(ldconfig -p | awk -v n="$name" '$1 == n && /x86-64/ { print $NF; exit }')
    [ -n "$file" ] || { echo "$name not found" >&2; exit 1; }
    libraries+=(--library "$file")
done

mkdir -p dist
out="$root/dist/GhostTools-$version-x86_64.AppImage"
LDAI_OUTPUT="$out" ARCH=x86_64 "$linuxdeploy" \
    --appdir "$app" \
    --executable "$target/release/ghosttools-linux" \
    "${libraries[@]}" \
    --desktop-file packaging/linux/ghosttools-linux.desktop \
    --icon-file "$work/ghosttools-linux.png" \
    --output appimage
echo "$out"
