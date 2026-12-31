#!/bin/sh
# CI で、Linux のアプリのビルドに要るものを入れる。
set -eu
exec "$(dirname "$0")/ci-install.sh" sh -c 'sudo apt-get update && sudo apt-get install -y "$@"' apt \
  libwebkit2gtk-4.1-dev libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev
