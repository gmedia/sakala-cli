#!/usr/bin/env bash
# Packs one built binary as the archive a release publishes, then runs the
# binary from that archive.
#
#   scripts/package.sh <folder with the binary> <os_arch> <dist folder>
set -euo pipefail

if [ "$#" -ne 3 ]; then
    printf 'usage: %s <binary folder> <os_arch> <dist folder>\n' "$0" >&2
    exit 2
fi
binary_dir=$1
platform=$2
dist=$3

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
name="sakala_${version}_${platform}"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/$name" "$work/check" "$dist"
dist=$(cd "$dist" && pwd)

case $platform in
    windows_*) binary=sakala.exe ;;
    *) binary=sakala ;;
esac
cp "$binary_dir/$binary" LICENSE NOTICE README.md CHANGELOG.md "$work/$name/"

case $platform in
    windows_*)
        # 7-Zip is part of the Windows runner image; Git Bash has no zip.
        archive="$dist/$name.zip"
        (cd "$work" && 7z a -tzip -bso0 "$(cygpath -w "$archive")" "$name")
        (cd "$work/check" && 7z x -bso0 "$(cygpath -w "$archive")")
        ;;
    *)
        archive="$dist/$name.tar.gz"
        chmod 0755 "$work/$name/$binary"
        tar -czf "$archive" -C "$work" "$name"
        tar -xzf "$archive" -C "$work/check"
        ;;
esac

reported=$("$work/check/$name/$binary" version | tr -d '\r')
if [ "$reported" != "sakala $version" ]; then
    printf "The packed binary says '%s', not 'sakala %s'.\n" "$reported" "$version" >&2
    exit 1
fi
printf '%s\n' "$archive"
