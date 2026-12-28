#!/bin/bash
# 公式サイトを書き出して、Cloudflare Pages に公開する。初めの準備は README を見る。
set -euo pipefail
cd "$(dirname "$0")/.."

pnpm build
npx -y wrangler@4 d1 migrations apply shoherd-lp --remote
npx -y wrangler@4 pages deploy --branch main
