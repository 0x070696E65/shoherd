#!/bin/bash
# install.sh を、偽の配布元と一時フォルダで試す。本物の「アプリケーション」や apt には触らない。
set -eu
cd "$(dirname "$0")/.."
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
release="$root/release"
export HOME="$root/home" PATH="$root/bin:$PATH" ASKED="$root/asked"
mkdir -p "$release" "$root/bin" "$root/Applications" "$HOME"
unset DISPLAY WAYLAND_DISPLAY SSH_CONNECTION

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
install() { sh "$root/install.sh" "$@" >"$root/output" 2>&1; }

program() {
  printf '#!/bin/sh\necho "shoherd %s"\n' "$2" >"$1"
  chmod +x "$1"
}

# この版を配る。0.1 の版には、Linux のアプリがない。
pack() {
  rm -f "$release"/*
  program "$root/shoherd" "$1"
  for target in linux-x64 macos-arm64; do
    tar -czf "$release/shoherd-$target.tar.gz" -C "$root" shoherd
  done
  mkdir -p "$root/ShoHerd.app/Contents/MacOS"
  program "$root/ShoHerd.app/Contents/MacOS/shoherd-desktop" "$1 app"
  tar -czf "$release/ShoHerd.app.tar.gz" -C "$root" ShoHerd.app
  case "$1" in 0.1.*) ;; *) echo "$1" >"$release/ShoHerd-linux-x64.deb" ;; esac
  sums
}
sums() { (cd "$release" && rm -f SHA256SUMS && shasum -a 256 -- * >"$root/sums" && mv "$root/sums" SHA256SUMS); }

says() { grep -Fq -- "$1" "$root/output"; }
has() { [ "$("$command")" = "shoherd $1" ]; }

sed -e "s|folder=/Applications|folder=$root/Applications|" -e "s|/etc/os-release|$root/os-release|" \
  install.sh >"$root/install.sh"
check '置き場所を、一時フォルダに変えた' '! cmp -s install.sh "$root/install.sh"'

fake curl 'for last; do :; done
while [ "$1" != -o ]; do shift; done
echo "$last" >>"$ASKED"
cp "'"$release"'/${last##*/}" "$2"'
fake sysctl 'exit 1'
fake pgrep 'exit 1'
app="$root/Applications/ShoHerd.app"
command="$HOME/.local/bin/shoherd"

# 画面のない Linux
on Linux x86_64
pack 0.1.0
check 'Linux の古い版では、コマンドだけを入れる' 'install && has 0.1.0'
check 'パスが通っていなければ、足す行を案内する' 'says "export PATH="'
check 'ほかのファイルは作らない' '[ "$(find "$HOME" ! -type d)" = "$command" ]'
check '最新の版を取りに行く' 'grep -q "/releases/latest/download/SHA256SUMS$" "$ASKED"'
pack 0.2.0
check 'もう一度動かすと、新しい版になる' 'PATH="$HOME/.local/bin:$PATH" install && has 0.2.0 && ! says "export PATH="'
check '画面がないので、アプリを入れないことを伝える' 'says "not a desktop session"'
check '版を選べる' 'install --version 0.1.5 && grep -q "/releases/download/v0.1.5/shoherd-linux-x64" "$ASKED"'

pack 0.3.0
echo broken >>"$release/shoherd-linux-x64.tar.gz"
check '中身が違うものは入れず、前の版を残す' '! install && says "checksum" && has 0.2.0'
rm "$release/shoherd-linux-x64.tar.gz"
check '配っていないものは、取れなかったと伝える' '! install && says "could not download" && has 0.2.0'

# デスクトップのある Ubuntu。apt には何もさせず、渡されたものを残す。
ubuntu() { printf 'ID=%s\nVERSION_ID="%s"\nPRETTY_NAME="%s %s"\n' "$1" "$2" "$1" "$2" >"$root/os-release"; }
fake apt-get 'echo "apt-get $*" >>"$ASKED"
for last; do :; done
cp "$last" "$HOME/installed.deb"'
fake sudo 'echo sudo >>"$ASKED"; exec "$@"'
fake id 'echo 1000'
fake shoherd-desktop 'echo "shoherd $(cat "$HOME/installed.deb") app"'
packaged() { [ -e "$HOME/installed.deb" ] && [ "$(cat "$HOME/installed.deb")" = "$1" ]; }
export WAYLAND_DISPLAY=wayland-0
pack 0.4.0
ubuntu ubuntu 22.04
check '古い Ubuntu では、コマンドだけを入れる' 'install && says "needs Ubuntu 24.04" && has 0.4.0 && ! packaged 0.4.0'
ubuntu debian 13
check 'ほかのディストリビューションでも、コマンドだけを入れる' 'install && says "this is debian 13" && ! packaged 0.4.0'
ubuntu ubuntu 26.04
check 'SSH でつないでいるときも、コマンドだけを入れる' \
  'SSH_CONNECTION=1 install && says "not a desktop session" && ! packaged 0.4.0'
check '頼まれれば、コマンドだけを入れる' 'install --cli-only && has 0.4.0 && ! packaged 0.4.0'
: >"$ASKED"
check 'Ubuntu では、.deb を apt で入れる' 'install && packaged 0.4.0 && grep -q "^sudo" "$ASKED" && says "from your apps"'
check '前からあるコマンドは、アプリへのリンクになる' \
  'has "0.4.0 app" && [ "$(readlink "$command")" = "$root/bin/shoherd-desktop" ]'
rm "$command"
fake id 'echo 0'
: >"$ASKED"
check 'root なら、sudo を使わない' 'install && ! grep -q "^sudo" "$ASKED"'
check 'コマンドは .deb に入っているので、リンクを足さない' '[ ! -e "$command" ]'
rm "$HOME/installed.deb"
fake apt-get 'exit 1'
check 'apt で入らなければ、ほかの入れ方を伝える' '! install && says "--cli-only"'
echo broken >>"$release/ShoHerd-linux-x64.deb"
check '中身が違う .deb は、apt に渡さない' '! install && says "checksum"'

# Mac
on Darwin x86_64
check 'Intel の Mac では止まる' '! install && says "Apple silicon"'
check '知らない指定では止まる' '! install --nope && says "unknown option"'
on Darwin arm64
fake ditto 'cp -R "$1" "$2"'
fake codesign 'exit 1'
check '公証のないものは入れない' '! install && says "signature" && [ ! -e "$app" ] && [ ! -e "$command" ]'
fake codesign 'case "$*" in *"identifier \"app.product.shoherd\""*notarized*|*"identifier \"shoherd\""*notarized*) ;; *) exit 1 ;; esac'
pack 0.1.9
check '古い版では、アプリとは別のコマンドを入れる' 'install && [ -d "$app" ] && has 0.1.9 && [ ! -L "$command" ]'
pack 0.5.0
check '新しい版では、コマンドがアプリへのリンクになる' \
  'install && has "0.5.0 app" && [ "$(readlink "$command")" = "$app/Contents/MacOS/shoherd-desktop" ]'
check 'ほかのファイルは残さない' \
  '[ "$(find "$HOME" ! -type d)" = "$command" ] && [ "$(ls -A "$root/Applications")" = ShoHerd.app ]'
check '頼まれれば、コマンドだけを別に入れる' 'install --cli-only && has 0.5.0 && [ ! -L "$command" ]'
check 'リンクに戻せる' 'install && has "0.5.0 app" && ! says "is running"'
fake pgrep 'case "$2" in *"/shoherd-desktop( --hidden)?$") ;; *) exit 1 ;; esac'
check '動いていれば、開き直しを案内する' 'install && says "Quit it and open it again"'
rm -rf "$app"
chmod 500 "$root/Applications"
app="$HOME/Applications/ShoHerd.app"
check '「アプリケーション」に書けなければ、ホームの下に置く' 'install && [ -d "$app" ] && has "0.5.0 app"'

rm -rf "$app" "$command"
sed '$d' "$root/install.sh" >"$root/cut.sh"
check '途中で切れたスクリプトは、何もしない' \
  'sh "$root/cut.sh" >"$root/output" 2>&1 && [ ! -s "$root/output" ] && [ ! -e "$command" ]'
