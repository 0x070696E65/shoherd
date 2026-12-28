#!/bin/bash
# 公式サイトを書き出して、Cloudflare Pages に公開する。初めの準備は README を見る。
set -euo pipefail
cd "$(dirname "$0")/.."

if grep -q '00000000-0000-0000-0000-000000000000' wrangler.jsonc; then
  echo "wrangler.jsonc の database_id を、作ったデータベースの番号に置き換えてください。" >&2
  exit 1
fi
pnpm build
npx -y wrangler@4 d1 migrations apply shoherd-lp --remote
npx -y wrangler@4 pages deploy --branch main
