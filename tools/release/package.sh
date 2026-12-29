#!/usr/bin/env bash
# Packs the built programs with the readme, the licence and the licences of the libraries inside them.
# Usage: package.sh <programs> <packages>
set -euo pipefail

programs="$(realpath "$1")"
mkdir -p "$2"
packages="$(realpath "$2")"
cd "$(dirname "$0")/../.."

work="$(mktemp -d)"
trap 'rm -r "$work"' EXIT
folder="$work/dygn"
mkdir "$folder"
cp README.md "$folder/LÄSMIG.md"
cp LICENSE "$folder/LICENS.txt"
cargo about generate --locked --fail --manifest-path crates/dygn-app/Cargo.toml \
    --config tools/release/about.toml --output-file "$folder/LICENSER.html" tools/release/about.hbs

cp "$programs/program-Linux/dygn" "$folder/"
chmod +x "$folder/dygn"
tar --create --gzip --directory "$work" --file "$packages/dygn-linux-x86_64.tar.gz" dygn
rm "$folder/dygn"

cp "$programs/program-Windows/dygn.exe" "$folder/"
(cd "$work" && zip --quiet --recurse-paths "$packages/dygn-windows-x86_64.zip" dygn)

cd "$packages"
sha256sum dygn-* > SHA256SUMS.txt
