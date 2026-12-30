# ShoHerd の公式サイト

<https://shoherd.pages.dev> で公開している、ダウンロードページとプライバシーポリシーです。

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
| `src/assets/app` | 先頭の窓と見本に出すアプリの画面と、その上で動かす所の位置（`live.json`） |
| `functions/api/click.ts`、`migrations` | ボタンが押された回数を数える API と、その表 |
| `public` | そのままの名前で配るファイル |

- プライバシーポリシーの文面は `src/pages/privacy.*.md` です。変えたら `Privacy.tsx` の日付も直します。
- `/` に来た人は、ブラウザーの言語のページに送ります（`functions/index.ts`）。サイトの中で英語を選んだ人と、言語を伝えない検索のロボットには、英語を見せます。
- 検索に出る題名と説明は `src/copy` の `title` と `description` です。`sitemap.xml` は、書き出すときに作ります。
- 文言の `|` は、折り返してよい所です。日本語と中国語の見出しで使います。
- 日本語のフォント（LINE Seed JP）は、使う文字だけにして `src/assets/fonts` に作ります。コミットはしません。
- 先頭の窓と見本に出すアプリの画面と、リポジトリの README に出す画像（`docs/images` のうち `sessions`、`context`、`network`）は、匿名の見本データから9言語で撮ります。アプリの画面や言葉を変えたら、アプリをビルドしてから撮り直します。

  ```sh
  pnpm --filter desktop build && cargo build -p shoherd-e2e
  pnpm --filter lp screens && pnpm format
  ```

- SNS 用の画像（`public/og`）は `src/pages/Share.tsx` から作ります。アプリの画面や言葉を変えたら作り直します。文字をアプリに合わせるため、macOS の Google Chrome を使います。

  ```sh
  pnpm --filter lp og
  ```

## 計測

- 訪問は、Cloudflare Web Analytics で数えます。公開した場所のほかでは数えません。
- ダウンロードと GitHub のボタンは、日、ボタン、ページの言語ごとに、押された回数だけを D1 に足します。押した人の情報は残しません。

```sh
pnpm --filter lp clicks           # 今日、7日間、合計
pnpm --filter lp clicks --local   # 手元で試した分
```

## 公開

`main` に入れただけでは公開されません。書き出しから公開までを、次のコマンドで行います。初めに一度 `npx -y wrangler@4 login` でログインします。

```sh
pnpm --filter lp run deploy
```

公開先、データベース、計測のサイトは作ってあります。設定は `wrangler.jsonc` と `src/site.ts` にあり、載せている番号は秘密ではありません。

手元で試すときは、初めに `npx -y wrangler@4 d1 migrations apply shoherd-lp --local` で表を作ります。
