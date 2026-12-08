#!/usr/bin/env bash
set -euo pipefail
# Usage: GODOT_VERSION=4.7.2 scripts/release.sh [VERSION]; `just release` sets GODOT_VERSION.
: "${GODOT_VERSION:?set GODOT_VERSION to the Godot version export templates must match}"
cd "$(dirname "$0")/.."
version="${1:-${VERSION:-}}"
if [[ -z "$version" ]]; then
    echo "give a version: 'just release 1.2.3' or VERSION=1.2.3 just release" >&2
    exit 1
fi
if ! [[ "$version" =~ ^([0-9]+)\.([0-9]+)\.([0-9]+)(-[0-9A-Za-z.-]+)?$ ]]; then
    echo "version must look like 1.2.3 or 1.2.3-rc.1, got '$version'" >&2
    exit 1
fi
# Windows file versions are four numbers.
file_version="${BASH_REMATCH[1]}.${BASH_REMATCH[2]}.${BASH_REMATCH[3]}.0"
templates="${XDG_DATA_HOME:-$HOME/.local/share}/godot/export_templates/$GODOT_VERSION.stable"
for t in linux_release.x86_64 windows_release_x86_64.exe; do
    [[ -f "$templates/$t" ]] || { echo "missing $templates/$t; run 'just export-templates'" >&2; exit 1; }
done
command -v x86_64-w64-mingw32-gcc >/dev/null || { echo "missing x86_64-w64-mingw32-gcc; install mingw-w64-gcc" >&2; exit 1; }

root=$PWD
out="$root/dist/$version"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
rm -rf "$out"
mkdir -p "$out"

echo "== server"
# The bundled SQLite calls Windows APIs that older mingw headers (Ubuntu
# 22.04's) hide unless told the target is newer than XP. Rust's
# windows-gnu target needs Windows 10 anyway.
for target in x86_64-unknown-linux-gnu x86_64-pc-windows-gnu; do
    VERSION="$version" CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
        CFLAGS_x86_64_pc_windows_gnu=-D_WIN32_WINNT=0x0A00 \
        cargo build -q --release --locked --manifest-path server/Cargo.toml --target "$target"
done

echo "== client"
# Export from a copy with the version stamped in, so the tree stays clean.
cp -r client "$work/client"
rm -rf "$work/client/.godot"
sed -i "s|^config/name=\"LANsgibbing\"|&\nconfig/version=\"$version\"|" "$work/client/project.godot"
sed -i "s|^application/file_version=.*|application/file_version=\"$file_version\"|; s|^application/product_version=.*|application/product_version=\"$file_version\"|" "$work/client/export_presets.cfg"
godot --headless --path "$work/client" --import >/dev/null 2>&1
for platform in linux windows; do
    name="lansgibbing-$version-$platform-x86_64"
    mkdir -p "$work/$name"
    if [[ $platform == linux ]]; then
        preset=Linux; client=lansgibbing; bin=server/target/x86_64-unknown-linux-gnu/release; exe=
    else
        preset=Windows; client=lansgibbing.exe; bin=server/target/x86_64-pc-windows-gnu/release; exe=.exe
    fi
    log="$work/export-$platform.log"
    if ! godot --headless --path "$work/client" --export-release "$preset" "$work/$name/$client" >"$log" 2>&1 \
        || [[ ! -s "$work/$name/$client" ]]; then
        cat "$log" >&2
        echo "Godot export for $preset failed" >&2
        exit 1
    fi
    cp "$bin/lansgibbing-server$exe" "$bin/lansgibbing-bot$exe" "$work/$name/"
    cp -r maps docs README.md "$work/$name/"
    if [[ $platform == linux ]]; then
        tar -C "$work" -czf "$out/$name.tar.gz" "$name"
    else
        (cd "$work" && bsdtar -a -cf "$out/$name.zip" "$name")
    fi
done
(cd "$out" && sha256sum lansgibbing-* > SHA256SUMS)
echo "== dist/$version"
ls -lh "$out"
