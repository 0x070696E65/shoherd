#!/bin/sh
# 配る .dmg と CLI を作り、署名と公証をする（macOS）。準備は docs/RELEASE.md の「1. 証明書と鍵を用意する」。
set -eu
cd "$(dirname "$0")/.."
# 使用中のアプリ（target/release）を書き換えない。
export CARGO_TARGET_DIR="$PWD/target/dist"
keys="$HOME/.appstoreconnect"

certificate() {
  security find-identity -v -p codesigning | sed -n 's/.*"\(Developer ID Application: .*\)"/\1/p' | head -1
}
export APPLE_SIGNING_IDENTITY="${APPLE_SIGNING_IDENTITY:-$(certificate)}"
export APPLE_API_KEY_PATH="${APPLE_API_KEY_PATH:-$(ls "$keys"/private_keys/AuthKey_*.p8 | head -1)}"
key=$(basename "$APPLE_API_KEY_PATH" .p8)
export APPLE_API_KEY="${APPLE_API_KEY:-${key#AuthKey_}}"
export APPLE_API_ISSUER="${APPLE_API_ISSUER:-$(cat "$keys/issuer_id")}"

notarize() {
  xcrun notarytool submit "$1" --wait \
    --key "$APPLE_API_KEY_PATH" --key-id "$APPLE_API_KEY" --issuer "$APPLE_API_ISSUER"
}

# CI=true で、.dmg を作る間に Finder のウィンドウを開かない。アプリの署名と公証は Tauri が行う。
CI=true pnpm --filter desktop tauri build --bundles app,dmg
dmg=$(ls -t "$CARGO_TARGET_DIR"/release/bundle/dmg/*.dmg | head -1)
notarize "$dmg"
xcrun stapler staple "$dmg"

cargo build --release -p shoherd-cli
cli="$CARGO_TARGET_DIR/release/shoherd"
codesign --force --options runtime --timestamp --sign "$APPLE_SIGNING_IDENTITY" "$cli"
ditto -c -k "$cli" "$cli.zip"
notarize "$cli.zip"

codesign --verify --strict --check-notarization -R=notarized "$cli"
spctl -a -vv -t exec "$CARGO_TARGET_DIR/release/bundle/macos/ShoHerd.app"
spctl -a -vv -t open --context context:primary-signature "$dmg"
echo "$dmg"
echo "$cli"
