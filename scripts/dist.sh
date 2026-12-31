#!/bin/sh
# 配る .dmg、CLI、アプリの更新に使うファイルを作り、署名と公証をする（macOS）。準備は docs/RELEASE.md の
# 「1. 証明書と鍵を用意する」。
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
# 更新に付ける署名の鍵。Apple の証明書とは別のもの。
export TAURI_SIGNING_PRIVATE_KEY="${TAURI_SIGNING_PRIVATE_KEY:-$HOME/.tauri/shoherd-updater.key}"
export TAURI_SIGNING_PRIVATE_KEY_PASSWORD="${TAURI_SIGNING_PRIVATE_KEY_PASSWORD:-$(security find-generic-password -s shoherd-updater-key -w)}"

notarize() {
  xcrun notarytool submit "$1" --wait \
    --key "$APPLE_API_KEY_PATH" --key-id "$APPLE_API_KEY" --issuer "$APPLE_API_ISSUER"
}

# CI=true で、.dmg を作る間に Finder のウィンドウを開かない。アプリの署名と公証は Tauri が行う。
CI=true pnpm --filter desktop tauri build --bundles app,dmg \
  --config '{"bundle":{"createUpdaterArtifacts":true}}'
app="$CARGO_TARGET_DIR/release/bundle/macos/ShoHerd.app"
dmg=$(ls -t "$CARGO_TARGET_DIR"/release/bundle/dmg/*.dmg | head -1)
notarize "$dmg"
xcrun stapler staple "$dmg"

cargo build --release -p shoherd-cli
cli="$CARGO_TARGET_DIR/release/shoherd"
codesign --force --options runtime --timestamp --sign "$APPLE_SIGNING_IDENTITY" "$cli"
ditto -c -k "$cli" "$cli.zip"
notarize "$cli.zip"

codesign --verify --strict --check-notarization -R=notarized "$cli"
spctl -a -vv -t exec "$app"
spctl -a -vv -t open --context context:primary-signature "$dmg"

# install.sh は、このファイルを `shoherd` コマンドとして使う。
"$app/Contents/MacOS/shoherd-desktop" --version

# 更新のときに受け取るアプリにも、公証の結果が付いているか。
opened=$(mktemp -d)
tar -xzf "$app.tar.gz" -C "$opened"
xcrun stapler validate "$opened/ShoHerd.app"
rm -r "$opened"

# アプリが新しい版を調べるときに読む。
version=$(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")
# GitHub Releases に載せるもの。名前に版を入れず、最新の版をいつも同じ URL で受け取れるようにする。
upload="$CARGO_TARGET_DIR/upload"
rm -rf "$upload"
mkdir "$upload"
cp "$dmg" "$upload/ShoHerd.dmg"
cp "$app.tar.gz" "$upload"
COPYFILE_DISABLE=1 tar -czf "$upload/shoherd-macos-arm64.tar.gz" -C "$(dirname "$cli")" shoherd
cat >"$upload/latest.json" <<JSON
{
  "version": "$version",
  "pub_date": "$(date -u +%Y-%m-%dT%H:%M:%SZ)",
  "platforms": {
    "darwin-aarch64": {
      "url": "https://github.com/hukusuke1007/shoherd/releases/download/v$version/ShoHerd.app.tar.gz",
      "signature": "$(cat "$app.tar.gz.sig")"
    }
  }
}
JSON
# install.sh が、壊れていないかを確かめるのに使う。
(cd "$upload" && shasum -a 256 -- *.dmg *.tar.gz >SHA256SUMS)
ls "$upload"/*
