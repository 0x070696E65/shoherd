#!/bin/sh
# 配る CLI を作る（Linux）。どのディストリビューションでも動くよう、musl で1つのファイルにまとめる。
#
# 使い方: scripts/dist-linux.sh linux-x64 x86_64-unknown-linux-musl
set -eu
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR="$PWD/target/dist"
upload="$CARGO_TARGET_DIR/upload"

cargo build --release --locked -p shoherd-cli --target "$2"
built="$CARGO_TARGET_DIR/$2/release"
"$built/shoherd" status
mkdir -p "$upload"
tar -czf "$upload/shoherd-$1.tar.gz" -C "$built" shoherd
