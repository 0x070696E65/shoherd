# 配布の計画（署名、公証、自動アップデート）

ほかの人の Mac で警告に止められずに開け、新しい版をアプリの中から入れられるようにするための計画。

2026-12-27 に始めた。署名、公証、自動アップデートまででき、README も整えた。リリースを自動にする仕組みも作った。リポジトリは2026-12-28に公開した。鍵も GitHub に登録し、同じ日に最初の版 [0.1.0](https://github.com/hukusuke1007/shoherd/releases/tag/v0.1.0) を公開した。残りは「5. 確かめる」にある。

## 決まっていること

- 署名と公証は、個人名義の Apple Developer アカウントで行う。
- アプリの中から新しい版に更新できるようにする。
- 配布先は GitHub Releases（[要件定義書](REQUIREMENTS.md) 3.2）。
- 製品名は ShoHerd、バンドル ID は `app.product.shoherd`（2026-12-27）。署名、自動アップデート、リリースの順に進める。
- Mac は Apple Silicon だけに配る。Intel の Mac には配らない（2026-12-27）。
- 更新ファイルも、公開したリポジトリの Releases に置く（2026-12-27）。
- コマンド1行でも入れられるようにする。macOS と、デスクトップのある Ubuntu ではアプリを入れ、`shoherd` コマンドはその中のものを使う（0.2.0 から）。アプリを更新すると、コマンドも新しくなる。画面のない Linux では CLI だけを入れ、同じコマンドをもう一度実行して新しくする。
- Linux のアプリは `.deb` で配る。Ubuntu 24.04 で作り、26.04 で確かめる（2026-12-31）。
- 新しい版は知らせるだけにし、「更新して再起動」を押したときに入れ替える（2026-12-27）。

## 今の状態

- アプリは、作者を示さない仮の署名（ad-hoc）で作っている。`tauri.conf.json` の `signingIdentity` が `-`。
- 公証に必要な Hardened Runtime は有効になっている。
- App Store の外で配るための Developer ID Application 証明書は、開発用の Mac のキーチェーンに入っている（2026-12-27）。発行元は G2 で、期限は2028年1月26日。アプリのコピーに署名し、`codesign --verify --deep --strict` が通ることを確かめた。
- 公証用の API キーは、開発用の Mac にある。アプリ、`.dmg`、CLI の公証が、それぞれ数分以内に通った（2026-12-27、Apple Silicon 版 0.1.0）。ダウンロードの印を付けた `.dmg` から取り出したアプリが、`spctl`、`stapler validate`、`syspolicy_check distribution` に通ることを確かめた。Finder から開く確認はこれから。
- 自動アップデートは入っている。動きは[要件定義書](REQUIREMENTS.md) 3.2、仕組みは[設計書](DESIGN.md)の9章。まだ何も配っていないので、GitHub からの更新は試していない。
- リポジトリは公開している（2026-12-28）。まだ何も配っていない。

## 用語

| 用語 | 意味 |
| --- | --- |
| 署名 | Apple が発行した証明書で、作者と、改ざんされていないことを示す |
| 公証 | アプリを Apple に送り、マルウェアなどがないか自動検査を受ける。App Store の審査とは別で、機能やデザインは見られない。配る版ごとに必要 |
| アップデート用の署名 | 更新ファイルが作者のものかを、アプリ自身が確かめるための署名。Apple の署名とは別の鍵を使う |

## 進める順番

自動アップデートは、最初に配る版から入れておく。入っていない版を使っている人は、次の版を手で入れ直すことになる。

### 0. 製品名を確かめる

配った後に変えると、バンドル ID や更新ファイルの URL も変わり、設定や macOS の許可が引き継がれず、自動アップデートも途切れるおそれがある。最初に配る版より前に、同じ分野の製品名や商標、GitHub、Homebrew、crates.io、ドメインで、すでに使われていないかを調べる。2026-12-27 に調べ、同じ名前は見つからなかった。ただし、同じ分野に「Shepherd」という名前のアプリが多く、検索では間違えられやすい。それを踏まえて、ShoHerd のまま配ると決めた。

変えるときは、次をまとめて置き換える。

| 対象 | 今の値 |
| --- | --- |
| アプリ名 | `ShoHerd`（`tauri.conf.json` の `productName`、画面の文言、README） |
| バンドル ID | `app.product.shoherd`（`tauri.conf.json` の `identifier` と、`shoherd-service` の `APP_ID`） |
| CLI のコマンド名 | `shoherd` |
| クレート名と環境変数 | `shoherd-*`、`SHOHERD_*` |
| GitHub のリポジトリ名 | `shoherd` |
| アイコンと画像 | README の画像（`docs/images`）に名前が入っている |

バンドル ID を変えると、設定、ウィンドウの位置、画面の開閉などの保存先も変わる。今使っている Mac では、古い保存先から移す。通知などの許可とログイン時の自動起動は、設定し直す。

### 1. 証明書と鍵を用意する（利用者）

1. Apple Developer のアカウントで、有料登録が続いていることを確かめる。
2. Developer ID Application 証明書を作り、この Mac のキーチェーンに入れる。作れるのは、原則としてアカウントの所有者（Account Holder）だけ。発行元を聞かれたら「G2 Sub-CA」を選ぶ。古い発行元の証明書は、2027年2月1日を過ぎると署名に使えない。証明書はアカウントに対するもので、製品名には左右されない。
3. App Store Connect の「ユーザとアクセス」→「統合」で、公証に使う API キーを Developer の権限で発行する。鍵のファイル（`.p8`）は一度しかダウンロードできない。

### 2. 署名と公証をこの Mac で通す

`pnpm dist` で、配る `.dmg` と CLI を作り、署名と公証をして、受け付けられることまで確かめる（[`scripts/dist.sh`](../scripts/dist.sh)）。普段のビルドは仮の署名のまま変えない。できたものは `target/dist/` に入り、使用中のアプリ（`target/release`）は書き換えない。

鍵は次の場所から読む。同じ名前の環境変数を渡すと、そちらを使う。

| 環境変数 | 値 | 渡さないとき |
| --- | --- | --- |
| `APPLE_SIGNING_IDENTITY` | Developer ID Application 証明書の名前 | キーチェーンにあるもの |
| `APPLE_API_KEY_PATH` | `.p8` ファイルの場所 | `~/.appstoreconnect/private_keys/AuthKey_*.p8` |
| `APPLE_API_KEY` | API キーの Key ID | `.p8` のファイル名から取る |
| `APPLE_API_ISSUER` | App Store Connect の Issuer ID | `~/.appstoreconnect/issuer_id` |

- 公証は、アプリ、`.dmg`、CLI の3回受ける。CLI には公証の結果を付けられないので、初めて開くときに macOS が Apple に問い合わせる。
- `.dmg` を開いたときのアイコンの配置と背景は、まだ整えていない。

### 3. 自動アップデートを作る

Tauri の公式の `tauri-plugin-updater` を使う。2026-12-27 に入れた。

`pnpm dist` は、GitHub Releases に載せるファイルを `target/dist/upload/` に揃える。更新ファイルは配布用のビルドだけで作り、普段のビルドには鍵を求めない。

| ファイル | 内容 |
| --- | --- |
| `ShoHerd.dmg` | ダウンロードして入れるアプリ |
| `ShoHerd.app.tar.gz` | 自動アップデートと `install.sh` が受け取る、公証済みのアプリ |
| `latest.json` | 最新の版、上のファイルの URL、その署名。アプリが新しい版を調べるときに読む |
| `shoherd-macos-arm64.tar.gz` | CLI。`install.sh --cli-only` で入れる |
| `SHA256SUMS` | `install.sh` が、壊れていないかを確かめるのに使う |

Linux の分は GitHub Actions で作り、[`gather.sh`](../scripts/gather.sh) が上のものとまとめる。

| ファイル | 内容 |
| --- | --- |
| `ShoHerd-linux-x64.deb`、`ShoHerd-linux-arm64.deb` | ダウンロードして入れるアプリ。`install.sh` と自動アップデートも、これを受け取る |
| `shoherd-linux-x64.tar.gz`、`shoherd-linux-arm64.tar.gz` | CLI だけを musl で1つにまとめたもの。画面のない所で使う |

アプリと CLI の版は、`Cargo.toml` の `[workspace.package]` の `version` で決まる。リリースには、このフォルダの中身をすべて添える（次の「4. リリースを自動にする」が行う）。`latest.json` がないと、その版は見つけてもらえない。ファイルの名前には版を入れないので、最新の版はいつも `https://github.com/hukusuke1007/shoherd/releases/latest/download/ShoHerd.dmg` で受け取れる。

更新の署名に使う鍵は、次の場所から読む。同じ名前の環境変数を渡すと、そちらを使う。

| 環境変数 | 値 | 渡さないとき |
| --- | --- | --- |
| `TAURI_SIGNING_PRIVATE_KEY` | 秘密鍵か、そのファイルの場所 | `~/.tauri/shoherd-updater.key` |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | 秘密鍵のパスワード | キーチェーンの `shoherd-updater-key` |

公開鍵は `tauri.conf.json` の `plugins.updater.pubkey` にある。鍵を替えると、前の公開鍵が入ったアプリには更新を届けられない。

### 4. リリースを自動にする

版のタグを付けると、GitHub Actions がビルド、署名、公証をして、GitHub Releases に下書きを作る（[`release.yml`](../.github/workflows/release.yml)）。2026-12-27 に作った。2026-12-28に、リリースを作らない試しが GitHub の上で通った。署名と公証を含めて約15分かかる。

#### 新しい版を出す

1. `main` で `pnpm release 0.2.0` を実行する。検査を通してから、`Cargo.toml` の版を書き換え、コミットとタグを GitHub に送る。
2. [Releases](https://github.com/hukusuke1007/shoherd/releases) に下書きができる。変更点の文を整え、`.dmg` と `.deb` を入れて動くことを確かめる。
3. 「Publish release」を押す。使っている人のアプリに、起動したときか1時間以内に「更新して再起動」が出る（0.1.1 までの版は、起動したときか1日以内）。

下書きのうちは、誰にも届かない。`0.2.0-beta.1` のように `-` を含む版は、プレリリースになる。公開しても、アプリの更新、`install.sh`、最新の版の URL には出てこない。

途中で失敗したら、GitHub の画面からやり直す。コードを直すときは、番号を1つ進めて出し直す。タグを付けずに試すには、Actions の画面で「Release」の「Run workflow」を押す。ファイルを作るところまで動き、リリースは作らない。

#### 鍵を登録する（利用者、最初の1回と証明書を作り直したとき）

鍵を置く Environment は、無料プランでは公開リポジトリでしか使えない。

1. 「キーチェーンアクセス」の「ログイン」→「自分の証明書」で、「Developer ID Application」の行だけを選び、右クリックして書き出す。形式は `.p12`。ここで決めるパスワードは、次で使う。
2. ターミナルで `scripts/release-secrets.sh ~/Desktop/証明書.p12` を実行し、パスワードを入れる。値は画面に出ない。
3. 書き出した `.p12` を消す。

次の7つが、Environment「release」の Secrets に入る。`main` か `v*` のタグで動いたときだけ使え、ほかのブランチに置いたワークフローからは読めない。登録した値は、GitHub の画面からも読み出せない。

| Secret | 値 |
| --- | --- |
| `APPLE_CERTIFICATE`、`APPLE_CERTIFICATE_PASSWORD` | 書き出した証明書と、そのパスワード |
| `APPLE_API_KEY_P8`、`APPLE_API_KEY`、`APPLE_API_ISSUER` | 公証に使う API キーのファイル、Key ID、Issuer ID |
| `TAURI_SIGNING_PRIVATE_KEY`、`TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | 更新の署名に使う鍵と、そのパスワード |

#### 作り

- macOS 版は、手元と同じ世代の Xcode が入った `xcode-27` で作る。古い SDK で作ると、メニューなどの見た目が変わる。
- Linux の CLI は musl で1つのファイルにまとめ、ディストリビューションを選ばずに動くようにする（[`dist-linux.sh`](../scripts/dist-linux.sh)）。x64 と arm64 を作る。
- Linux のアプリは、対応する中でいちばん古い Ubuntu 24.04 で `.deb` にする（[`dist-deb.sh`](../scripts/dist-deb.sh)）。作った後に入れ、コマンドと画面が動くことまで確かめる。`/usr/bin/shoherd` は、入れたときに作るアプリへのリンク（`linux/postinst`）。
- Linux での更新は、受け取った `.deb` の署名を確かめてから、`pkexec` で `/usr/lib/shoherd/install-update` を動かして入れる。`.deb` は標準入力で渡し、root だけが書ける場所でハッシュを照らし合わせる。`/tmp` に置いたパスを渡すと、パスワードを待っている間に、同じ利用者のほかのプログラムが差し替えられるため。パスワードはデスクトップの確認の窓が尋ね、ShoHerd は受け取らない。Tauri の標準の方法は使わない。確認を断ると、アプリがパスワードを受け取る別の窓を出すため。
- `dpkg` は、足りないライブラリを自分で取ってこない。`.deb` の依存を増やす版では、更新に失敗しない方法を先に決める。
- `install.sh` は `main` のものが使われるので、公開中の版でも動くようにする。0.1 の版では、Linux はコマンドだけ、macOS はアプリと別のコマンドを入れる。
- 証明書は、その回だけのキーチェーンに入れる（[`ci-signing.sh`](../scripts/ci-signing.sh)）。Actions の記録は公開されるので、証明書の名義とチーム ID を伏せる。
- 鍵を扱うので、GitHub 公式以外の Action とキャッシュは使わない。

### 5. 確かめる

- [ ] CLI だけを配るときも、使用しているライブラリのライセンスを添える（アプリには入っている）
- [ ] Linux の AppImage に同梱される GTK や WebKitGTK（LGPL など）のライセンスを確かめて添える
- [x] 公式サイト（ダウンロードページ）とプライバシーポリシーのページを公開し、設定の「アプリについて」からつなぐ（2026-12-28。アプリは 0.1.2 から）
- [x] 9言語の README の「インストール」に、`.dmg` のリンクと `install.sh` のコマンドを載せ、先頭に最新の版と CI のバッジを加える（2026-12-28）
- [x] 公開した `install.sh` を、URL から実行して入れられる（2026-12-28。macOS はコマンドだけの場合と、アプリの置き場所を一時フォルダに変えた場合。Linux は arm64 の Ubuntu 24.04 と Alpine のコンテナ。x64 は未確認）
- [x] GitHub Actions で、`pnpm release` から下書きができるところまで通る（2026-12-28、0.1.0）
- [x] GitHub Actions の公開される記録に、証明書の名義とチーム ID が出ていない（2026-12-28、リリースを作らない試し、0.1.0、0.1.2〜0.1.4、0.1.6〜0.1.9 で確認）
- [ ] ブラウザでダウンロードした `.dmg` から、警告に止められずに開ける
- [x] `spctl -a -vv -t exec ShoHerd.app` と `xcrun stapler validate ShoHerd.app` が通る
- [ ] メニューバー、通知、効果音、ログイン時の自動起動、Finder やターミナルを開く操作が今までどおり動く
- [x] GitHub に置いた版へ、1つ前の版から更新でき、開き直される（2026-12-28、0.1.0 から 0.1.1。約8秒）
- [ ] 更新した後も、設定、監視の状態、ウィンドウの位置、macOS の許可が残る
- [x] 改ざんした更新ファイルと、版を偽った `latest.json` を受け付けない（検証用のアプリと手元のサーバー）
- [x] 更新を調べられなくても、アプリは動き続ける（検証用のアプリ）
- [x] 設定でオフにすると、自動では調べない（自動テスト）

## 鍵の扱い

チャット、リポジトリ、ログに書かない。公開するリポジトリなので、氏名とチーム ID も文書に書かない。

| 鍵 | 置き場所 | なくしたとき |
| --- | --- | --- |
| Developer ID Application 証明書と、その秘密鍵 | キーチェーン、GitHub の Secrets | 作り直す |
| 公証用の API キー（`.p8`） | リポジトリの外、GitHub の Secrets | 取り消して作り直す |
| アップデート用の秘密鍵とパスワード | リポジトリの外、GitHub の Secrets、別の場所に控え | **配布済みのアプリに更新を届けられなくなる**。手で入れ直してもらうしかない |

Developer ID Application 証明書（G2）の期限は約1年で、毎年作り直す。期限が切れても、期限内に署名して配ったアプリは、そのまま入れて使える。新しい版の署名には、新しい証明書が要る。

## まだ確かめていないこと

- 動かせる macOS の下限。今の `Info.plist` は Tauri の既定の 10.13 のままで、実際に動く版を調べて直す。
- 更新した後も、macOS の通知やフォルダの許可が残るか。検証用のアプリは仮の署名だったので、Developer ID で署名した版どうしで確かめる。
- 仮の署名から Developer ID に変えたときに、macOS が通知やフォルダの許可をもう一度求めるか。

## 参考

- [Tauri: macOS の署名と公証](https://tauri.app/distribute/sign/macos/)
- [Tauri: Updater](https://tauri.app/plugin/updater/)
- [Tauri: 環境変数](https://tauri.app/reference/environment-variables/)
- [Apple: 配布前の公証](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution)
- [Apple: Developer ID 証明書の作成](https://developer.apple.com/help/account/certificates/create-developer-id-certificates/)
