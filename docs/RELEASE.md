# 配布の計画（署名、公証、自動アップデート）

ほかの人の Mac で警告に止められずに開け、新しい版をアプリの中から入れられるようにするための計画。

2026-12-27 に始めた。署名と公証までできた。次は自動アップデート。

## 決まっていること

- 署名と公証は、個人名義の Apple Developer アカウントで行う。
- アプリの中から新しい版に更新できるようにする。
- 配布先は GitHub Releases（[要件定義書](REQUIREMENTS.md) 3.4）。
- 製品名は ShoHerd、バンドル ID は `app.product.shoherd`（2026-12-27）。署名、自動アップデート、リリースの順に進める。

## 今の状態

- アプリは、作者を示さない仮の署名（ad-hoc）で作っている。`tauri.conf.json` の `signingIdentity` が `-`。
- 公証に必要な Hardened Runtime は有効になっている。
- App Store の外で配るための Developer ID Application 証明書は、開発用の Mac のキーチェーンに入っている（2026-12-27）。発行元は G2 で、期限は2028年1月26日。アプリのコピーに署名し、`codesign --verify --deep --strict` が通ることを確かめた。
- 公証用の API キーは、開発用の Mac にある。アプリ、`.dmg`、CLI の公証が、それぞれ数分以内に通った（2026-12-27、Apple Silicon 版 0.1.0）。ダウンロードの印を付けた `.dmg` から取り出したアプリが、`spctl`、`stapler validate`、`syspolicy_check distribution` に通ることを確かめた。Finder から開く確認はこれから。
- 自動アップデートの仕組みは入っていない。
- リポジトリは非公開。

## 用語

| 用語 | 意味 |
| --- | --- |
| 署名 | Apple が発行した証明書で、作者と、改ざんされていないことを示す |
| 公証 | アプリを Apple に送り、マルウェアなどがないか自動検査を受ける。App Store の審査とは別で、機能やデザインは見られない。配る版ごとに必要 |
| アップデート用の署名 | 更新ファイルが作者のものかを、アプリ自身が確かめるための署名。Apple の署名とは別の鍵を使う |

## 進める順番

自動アップデートは、最初に配る版から入れておく。入っていない版を使っている人は、次の版を手で入れ直すことになる。

### 0. 製品名を確かめる

配った後に変えると、バンドル ID や更新ファイルの URL も変わり、設定や macOS の許可が引き継がれず、自動アップデートも途切れるおそれがある。最初に配る版より前に、同じ分野の製品名や商標、GitHub、Homebrew、crates.io、ドメインで、すでに使われていないかを調べる。まだ調べていない。

変えるときは、次をまとめて置き換える。

| 対象 | 今の値 |
| --- | --- |
| アプリ名 | `ShoHerd`（`tauri.conf.json` の `productName`、画面の文言、README） |
| バンドル ID | `app.product.shoherd`（`tauri.conf.json` の `identifier` と、`shoherd-service` の `APP_ID`） |
| CLI のコマンド名 | `shoherd` |
| クレート名と環境変数 | `shoherd-*`、`SHOHERD_*` |
| GitHub のリポジトリ名 | `shoherd` |
| アイコンと画像 | README の画像（`docs/images/hero.png`）に名前が入っている |

バンドル ID を変えると、設定、ウィンドウの位置、画面の開閉などの保存先も変わる。今使っている Mac では、古い保存先から移す。通知などの許可とログイン時の自動起動は、設定し直す。

### 1. 証明書と鍵を用意する（利用者）

1. Apple Developer のアカウントで、有料登録が続いていることを確かめる。
2. Developer ID Application 証明書を作り、この Mac のキーチェーンに入れる。作れるのは、原則としてアカウントの所有者（Account Holder）だけ。発行元を聞かれたら「G2 Sub-CA」を選ぶ。古い発行元の証明書は、2027年2月1日を過ぎると署名に使えない。証明書はアカウントに対するもので、製品名には左右されない。
3. App Store Connect の「ユーザとアクセス」→「統合」で、公証に使う API キーを Developer の権限で発行する。鍵のファイル（`.p8`）は一度しかダウンロードできない。

### 2. 署名と公証をこの Mac で通す

`pnpm dist` で、配る `.dmg` と CLI を作り、署名と公証をして、受け付けられることまで確かめる（[`scripts/dist.sh`](../scripts/dist.sh)）。普段のビルドは仮の署名のまま変えない。できたものは `target/dist/release/` に入り、使用中のアプリ（`target/release`）は書き換えない。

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

Tauri の公式の `tauri-plugin-updater` を使う。

動き（提案）:

- 起動したときと、その後は1日に1回、新しい版があるかを調べる。
- 見つけたら、画面とメニューバーのメニューで知らせる。「更新して再起動」を押すまで入れ替えない。監視が勝手に途切れないようにするため。
- 設定に「新しい版を自動で調べる」を置き、オフにできるようにする。「今すぐ調べる」も置く。
- 確認やダウンロードに失敗しても、監視は続ける。

作業:

1. アップデート用の鍵を `tauri signer generate` で作る。公開鍵は `tauri.conf.json` に入れ、秘密鍵はリポジトリに入れない。
2. 調べる、ダウンロードする、入れ替えて再起動する、失敗するという状態の移り変わりを、先に `specs/` の TLA+ で確かめる。
3. Rust で実装し、React は表示だけを受け持つ。WebView の CSP は変えない。
4. 更新ファイルの作成（`createUpdaterArtifacts`）は、配布用のビルドだけで有効にする。普段のビルドに秘密鍵を求めないため。
5. 「外部とは通信しない」と書いている文書（`ARCHITECTURE.md`、`DESIGN.md`、`REQUIREMENTS.md`、README）に、更新の確認を例外として書き足す。会話、セッション、設定は送らない。問い合わせ先の GitHub には、IP アドレスなど通信に伴う情報が伝わる。

### 4. リリースを自動にする

GitHub Actions で、版のタグを付けたときにビルド、署名、公証、GitHub Releases への登録まで進める。

- 新しい版の情報は `latest.json` に書き、`https://github.com/<owner>/<repo>/releases/latest/download/latest.json` で配る。版、更新ファイルの URL、署名を入れる。
- 証明書と鍵は GitHub の Secrets に置く。証明書は `APPLE_CERTIFICATE` と `APPLE_CERTIFICATE_PASSWORD`、アップデート用の鍵は `TAURI_SIGNING_PRIVATE_KEY` と `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` で渡す。

### 5. 確かめる

- [ ] ブラウザでダウンロードした `.dmg` から、警告に止められずに開ける
- [x] `spctl -a -vv -t exec ShoHerd.app` と `xcrun stapler validate ShoHerd.app` が通る
- [ ] メニューバー、通知、効果音、ログイン時の自動起動、Finder やターミナルを開く操作が今までどおり動く
- [ ] 1つ前の版から更新でき、設定、監視の状態、ウィンドウの位置が残る
- [ ] 改ざんした更新ファイルを受け付けない
- [ ] ネットワークにつながらなくても、監視が続く
- [ ] 設定でオフにすると、通信しない

## 鍵の扱い

チャット、リポジトリ、ログに書かない。公開するリポジトリなので、氏名とチーム ID も文書に書かない。

| 鍵 | 置き場所 | なくしたとき |
| --- | --- | --- |
| Developer ID Application 証明書と、その秘密鍵 | キーチェーン、GitHub の Secrets | 作り直す |
| 公証用の API キー（`.p8`） | リポジトリの外、GitHub の Secrets | 取り消して作り直す |
| アップデート用の秘密鍵とパスワード | リポジトリの外、GitHub の Secrets、別の場所に控え | **配布済みのアプリに更新を届けられなくなる**。手で入れ直してもらうしかない |

Developer ID Application 証明書（G2）の期限は約1年で、毎年作り直す。期限が切れても、期限内に署名して配ったアプリは、そのまま入れて使える。新しい版の署名には、新しい証明書が要る。

## 始める前に決めること

| 項目 | 案 |
| --- | --- |
| 更新ファイルの置き場所 | リポジトリを公開して、その Releases に置く。非公開のままでは、利用者のアプリが取りに行けない。公開しない場合は、配布専用の公開リポジトリを作る |
| Intel の Mac に配るか | 今のビルドは Apple Silicon 専用。配るなら、両方で動く形（`universal-apple-darwin`）にするか、別々に作る |
| 更新のしかた | 上の提案どおり、知らせてから、押したら更新する |

## まだ確かめていないこと

- 動かせる macOS の下限。今の `Info.plist` は Tauri の既定の 10.13 のままで、実際に動く版を調べて直す。
- Linux の自動アップデート。プラグインは AppImage と `.deb` に対応しているが、`.deb` で管理者の権限を求められるかなど、動きは試していない。
- CLI の更新。`tauri-plugin-updater` の対象はデスクトップアプリだけなので、`install.sh` をもう一度実行してもらうかを決める。
- 更新後の再起動と、同時に1つしか起動しない仕組み（`tauri-plugin-single-instance`）が両立するか。
- 署名を変えたときに、macOS が通知やフォルダの許可をもう一度求めるか。

## 参考

- [Tauri: macOS の署名と公証](https://tauri.app/distribute/sign/macos/)
- [Tauri: Updater](https://tauri.app/plugin/updater/)
- [Tauri: 環境変数](https://tauri.app/reference/environment-variables/)
- [Apple: 配布前の公証](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution)
- [Apple: Developer ID 証明書の作成](https://developer.apple.com/help/account/certificates/create-developer-id-certificates/)
