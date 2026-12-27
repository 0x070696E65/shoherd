#!/bin/sh
# 手元で確かめる .app を短時間で作り、動いているものと入れ替える（macOS）。配布用は `pnpm build`。
set -e
cd "$(dirname "$0")/.."
pnpm --filter desktop tauri build --bundles app -- --profile quick
if pkill -x shoherd-desktop; then
  while pgrep -x shoherd-desktop >/dev/null; do sleep 0.1; done
fi
open target/quick/bundle/macos/ShoHerd.app
