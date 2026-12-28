# ShoHerd の公式サイト

ダウンロードページです。Cloudflare Pages で公開します。まだ公開していません。

リポジトリのルートで実行します。

```sh
pnpm lp                          # 開発用サーバー
pnpm --filter lp build           # dist に書き出す
pnpm --filter lp preview         # 書き出したものを、公開したときと同じ動きで開く
pnpm --filter lp test
```

## しくみ

`src/pages` の部品から、書き出すときに HTML を作ります。React はここだけで使い、ブラウザーには送りません。動きは `src/client` の小さな JavaScript で付けます。

| 場所 | 置くもの |
|---|---|
| `src/**/*.html` | ページの場所と、そこで読む CSS と JavaScript。中身は `src/pages` から入る |
| `src/pages`、`src/parts` | ページと部品 |
| `src/copy` | 9言語の文言。アプリの画面と同じ言葉は、アプリの `locales` から使う |
| `src/shared` | 羊の動きや、アイコンと音の見本。書き出すときとブラウザーの両方で使う |
| `src/client`、`src/style` | ブラウザーで動くものと CSS |
| `src/assets/logos`、`src/assets/screens` | ロゴ（`apps/desktop/logos`）とアプリの画面（`docs/images`）へのリンク。コピーはしない |
| `functions/api/click.ts`、`migrations` | ボタンが押された回数を数える API と、その表 |
| `public` | そのままの名前で配るファイル |

- 文言の `|` は、折り返してよい所です。日本語と中国語の見出しで使います。
- 日本語のフォント（LINE Seed JP）は、使う文字だけにして `src/assets/fonts` に作ります。コミットはしません。
- 見出しやアプリの画面を変えたら、SNS 用の画像を作り直します。Google Chrome を使います。

  ```sh
  pnpm --filter lp build && pnpm --filter lp og
  ```

## 計測

- 訪問は、Cloudflare Web Analytics で数えます。公開した場所のほかでは数えません。
- ダウンロードと GitHub のボタンは、日、ボタン、ページの言語ごとに、押された回数だけを D1 に足します。押した人の情報は残しません。

```sh
pnpm --filter lp clicks           # 今日、7日間、合計
pnpm --filter lp clicks --local   # 手元で試した分
```

## 公開

初めの準備です。

1. `npx -y wrangler@4 login` でログインする。
2. `npx -y wrangler@4 pages project create shoherd --production-branch main` で場所を作る。
3. `npx -y wrangler@4 d1 create shoherd-lp` でデータベースを作り、出た番号を `wrangler.jsonc` の `database_id` に入れる。
4. Cloudflare の「Web 分析」に `shoherd.pages.dev` を足し、出た番号を `src/site.ts` の `ANALYTICS_TOKEN` に入れる。どちらの番号もページや設定に載せてよい値で、秘密ではない。

そのあとは、変えるたびに次を実行します。

```sh
pnpm --filter lp run deploy
```

手元で試すときは、初めに `npx -y wrangler@4 d1 migrations apply shoherd-lp --local` で表を作ります。
