#!/usr/bin/env bash
# GitHub Actions の状態を表示する。実行中なら最大1分待つ。
# 終了コード: 0 成功、1 失敗、2 実行中、3 確認できない
set -euo pipefail

run=${1:-$(gh run list --branch "$(git branch --show-current)" --limit 1 \
  --json databaseId --jq '.[0].databaseId // empty')} || exit 3
[ -n "$run" ] || { echo "CI の実行が見つかりません" >&2; exit 3; }

deadline=$((SECONDS + 60))
while :; do
  state=$(gh run view "$run" --json status,conclusion --jq '.status + " " + .conclusion') || exit 3
  case $state in completed*) break ;; esac
  [ "$SECONDS" -lt "$deadline" ] || break
  sleep 10
done

echo "CI $run  $(date +%H:%M:%S)"
gh run view "$run" --json jobs --jq '
  def since: (now - (. | fromdateiso8601)) | floor | "\(. / 60 | floor)分\(. % 60)秒";
  .jobs[]
  | if .status == "completed" then "\(.name): \(.conclusion)"
    elif .status == "in_progress" then
      "\(.name): 実行中 \(.startedAt | since)"
      + ([.steps[] | select(.status == "in_progress")
          | "\n  段階: \(.name)（\(.startedAt | since)）"] | add // "")
    else "\(.name): \(.status)" end' || exit 3

case $state in
  "completed success") exit 0 ;;
  completed*) exit 1 ;;
  *) exit 2 ;;
esac
