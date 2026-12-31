#!/bin/sh
# 配るアプリの .deb と、更新に付ける署名を作る（Linux）。動かしている PC の CPU 向けになる。
#
# 使い方: scripts/dist-deb.sh linux-x64
set -eu
cd "$(dirname "$0")/.."
: "${TAURI_SIGNING_PRIVATE_KEY:?更新に付ける署名の鍵を渡してください}"
export CARGO_TARGET_DIR="$PWD/target/dist"
upload="$CARGO_TARGET_DIR/upload"
bundle="$CARGO_TARGET_DIR/release/bundle/deb"

rm -rf "$bundle"
pnpm --filter desktop tauri build --bundles deb --config '{"bundle":{"createUpdaterArtifacts":true}}'

# 名前に版を入れず、最新の版をいつも同じ URL で受け取れるようにする。
mkdir -p "$upload"
cp "$bundle"/*.deb "$upload/ShoHerd-$1.deb"
cp "$bundle"/*.deb.sig "$upload/ShoHerd-$1.deb.sig"
