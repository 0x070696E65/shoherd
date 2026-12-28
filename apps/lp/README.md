# ShoHerd の LP

公式サイト（ダウンロードページ）とプライバシーポリシーのページを作る場所です。今あるのは仮のページだけで、まだ公開していません。

リポジトリのルートで実行します。

```sh
pnpm lp                    # 開発用サーバー
pnpm --filter lp build     # dist に書き出す
pnpm --filter lp preview   # 書き出したものを開く
```

| 場所 | 置くもの |
|---|---|
| `src` | ページと CSS。`src/ja/privacy.html` は `/ja/privacy.html` になる |
| `src/assets/logos`、`src/assets/screens` | ロゴ（`apps/desktop/logos`）とアプリの画面（`docs/images`）へのリンク。コピーはしない |
| `public` | そのままの名前で配るファイル（`robots.txt` や SNS 用の画像など）。必要になったら作る |
