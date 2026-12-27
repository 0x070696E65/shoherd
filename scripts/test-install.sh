#!/bin/sh
# install.sh を、偽の配布元と一時フォルダで試す。本物の「アプリケーション」には何も置かない。
set -eu
cd "$(dirname "$0")/.."
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
release="$root/release"
export HOME="$root/home" PATH="$root/bin:$PATH" ASKED="$root/asked"
mkdir -p "$release" "$root/bin" "$HOME"

check() {
  if ! eval "$2"; then
    echo "✘ $1" >&2
    cat "$root/output" >&2
    exit 1
  fi
  echo "✓ $1"
}

fake() {
  printf '#!/bin/sh\n%s\n' "$2" >"$root/bin/$1"
  chmod +x "$root/bin/$1"
}

on() { fake uname "case \$1 in -s) echo $1 ;; *) echo $2 ;; esac"; }

# 終了コードを返し、出力は output に残す。
install() { sh install.sh "$@" >"$root/output" 2>&1; }

pack() {
  printf '#!/bin/sh\necho "shoherd %s"\n' "$1" >"$root/shoherd"
  chmod +x "$root/shoherd"
  for target in linux-x64 macos-arm64; do
    tar -czf "$release/shoherd-$target.tar.gz" -C "$root" shoherd
  done
  mkdir -p "$root/ShoHerd.app"
  tar -czf "$release/ShoHerd.app.tar.gz" -C "$root" ShoHerd.app
  (cd "$release" && shasum -a 256 ./*.tar.gz | sed 's|\./||' >SHA256SUMS)
}

fake curl 'for last; do :; done
while [ "$1" != -o ]; do shift; done
echo "$last" >>"$ASKED"
cp "'"$release"'/${last##*/}" "$2"'
fake sysctl 'exit 1'
command="$HOME/.local/bin/shoherd"

pack 0.1.0
on Linux x86_64
check 'Linux では、コマンドだけを入れる' 'install && [ "$("$command")" = "shoherd 0.1.0" ]'
check 'パスが通っていなければ、足す行を案内する' 'grep -q "export PATH=" "$root/output"'
check 'ほかのファイルは作らない' '[ "$(find "$HOME" -type f)" = "$command" ]'
check '最新の版を取りに行く' 'grep -q "/releases/latest/download/SHA256SUMS$" "$ASKED"'

pack 0.2.0
check 'もう一度動かすと、新しい版になる' 'install && [ "$("$command")" = "shoherd 0.2.0" ]'
check '版を選べる' 'install --version 0.1.5 && grep -q "/releases/download/v0.1.5/shoherd-linux-x64" "$ASKED"'

pack 0.3.0
echo broken >>"$release/shoherd-linux-x64.tar.gz"
check '中身が違うものは入れず、前の版を残す' '! install && [ "$("$command")" = "shoherd 0.2.0" ]'
rm "$release/shoherd-linux-x64.tar.gz"
check '配っていないものは、取れなかったと伝える' '! install && grep -q "could not download" "$root/output"'

pack 0.4.0
on Darwin x86_64
check 'Intel の Mac では止まる' '! install && grep -q "Apple silicon" "$root/output"'
check '知らない指定では止まる' '! install --nope && grep -q "unknown option" "$root/output"'
if command -v codesign >/dev/null; then
  on Darwin arm64
  check '公証のないものは入れず、前の版を残す' \
    '! install && grep -q "signature" "$root/output" && [ "$("$command")" = "shoherd 0.2.0" ]'
fi

on Linux x86_64
sed '$d' install.sh >"$root/cut.sh"
rm "$command"
check '途中で切れたスクリプトは、何もしない' 'sh "$root/cut.sh" >"$root/output" 2>&1 && [ ! -s "$root/output" ] && [ ! -e "$command" ]'
