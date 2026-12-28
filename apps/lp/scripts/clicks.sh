#!/bin/bash
# ボタンが押された回数を、名前と言語ごとに表示する。`--local` を付けると、手元で試した分を読む。
set -euo pipefail
cd "$(dirname "$0")/.."

npx -y wrangler@4 d1 execute shoherd-lp "${1:---remote}" --command "
  SELECT name, page,
    SUM(count) FILTER (WHERE day = date('now', '+9 hours')) AS today,
    SUM(count) FILTER (WHERE day > date('now', '+9 hours', '-7 days')) AS week,
    SUM(count) AS total
  FROM clicks GROUP BY name, page ORDER BY total DESC"
