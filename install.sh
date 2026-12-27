#!/bin/sh
# Installs ShoHerd from GitHub Releases. Run it again to update.
#
#   curl -fsSL https://raw.githubusercontent.com/hukusuke1007/shoherd/main/install.sh | sh
#
# macOS (Apple silicon): ShoHerd.app goes to /Applications, or to ~/Applications if that is not
# writable, and the shoherd command goes to ~/.local/bin. Linux: only the command, for now.
# It never asks for a password and does not edit your shell's startup files.
#
# To pass options, put them after `sh -s --`:
#   --cli-only         Install only the shoherd command
#   --version X.Y.Z    Install this version instead of the latest one
set -eu

RELEASES=https://github.com/hukusuke1007/shoherd/releases
BIN="$HOME/.local/bin"

say() { printf '%s\n' "$*"; }
fail() {
  printf 'ShoHerd was not installed: %s\n' "$*" >&2
  exit 1
}

# Prints the platform name used in the release's file names.
platform() {
  system=$(uname -s)
  machine=$(uname -m)
  # A shell running under Rosetta reports x86_64 on Apple silicon.
  if [ "$system" = Darwin ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null)" = 1 ]; then
    machine=arm64
  fi
  case "$system $machine" in
    'Darwin arm64') echo macos-arm64 ;;
    Darwin*) fail 'it needs a Mac with Apple silicon.' ;;
    'Linux x86_64') echo linux-x64 ;;
    'Linux aarch64' | 'Linux arm64') echo linux-arm64 ;;
    *) fail "$system on $machine is not supported." ;;
  esac
}

fetch() {
  curl -fsSL --proto '=https' --retry 3 -o "$work/$1" "$from/$1" ||
    fail "could not download $from/$1"
}

# Downloads a file and compares it with the release's SHA256SUMS.
download() {
  say "Downloading $1"
  fetch "$1"
  expected=$(awk -v name="$1" '$2 == name { print $1 }' "$work/SHA256SUMS")
  if command -v sha256sum >/dev/null; then
    actual=$(sha256sum "$work/$1")
  else
    actual=$(shasum -a 256 "$work/$1")
  fi
  [ -n "$expected" ] && [ "$expected" = "${actual%% *}" ] ||
    fail "$1 does not match its checksum. Run the command again."
}

# Checks that Apple notarized the file and that it is the one we expect.
check_signature() {
  codesign --verify --deep --strict --check-notarization \
    -R="identifier \"$2\" and anchor apple generic and notarized" "$1" 2>/dev/null ||
    fail "Apple's signature on ${1##*/} could not be confirmed."
}

prepare_command() {
  download "shoherd-$target.tar.gz"
  tar -xzf "$work/shoherd-$target.tar.gz" -C "$work" shoherd
  case "$target" in macos-*) check_signature "$work/shoherd" shoherd ;; esac
  version=$("$work/shoherd" --version) || fail 'the shoherd command does not run on this system.'
}

prepare_app() {
  download ShoHerd.app.tar.gz
  tar -xzf "$work/ShoHerd.app.tar.gz" -C "$work"
  check_signature "$work/ShoHerd.app" app.product.shoherd
}

install_command() {
  mkdir -p "$BIN"
  # Rename over the old one, so that the command is never missing.
  cp "$work/shoherd" "$BIN/.shoherd.new"
  mv -f "$BIN/.shoherd.new" "$BIN/shoherd"
  say "Installed $BIN/shoherd (${version#shoherd })"
  case ":$PATH:" in
    *":$BIN:"*) ;;
    *)
      say "To run it as \"shoherd\", add this line to your shell's startup file (such as ~/.zshrc):"
      say "  export PATH=\"\$HOME/.local/bin:\$PATH\""
      ;;
  esac
}

install_app() {
  folder=/Applications
  if [ ! -w "$folder" ]; then
    folder="$HOME/Applications"
    mkdir -p "$folder"
  fi
  app="$folder/ShoHerd.app"
  # macOS does not let us write into an installed app, but it can be renamed and removed. Copy the new
  # app next to the old one first, so that switching takes only two renames.
  rm -rf "$folder/.ShoHerd.app.new" "$folder/.ShoHerd.app.old"
  ditto "$work/ShoHerd.app" "$folder/.ShoHerd.app.new"
  if [ -e "$app" ]; then
    mv "$app" "$folder/.ShoHerd.app.old" || {
      rm -rf "$folder/.ShoHerd.app.new"
      fail "the previous version could not be replaced. Move $app to the Trash and run the command again."
    }
  fi
  mv "$folder/.ShoHerd.app.new" "$app"
  rm -rf "$folder/.ShoHerd.app.old" || say "Could not remove $folder/.ShoHerd.app.old"
  say "Installed $app"
  if pgrep -f "^$app/Contents/MacOS/" >/dev/null; then
    say 'ShoHerd is running. Quit it and open it again to use this version.'
  fi
}

main() {
  from="$RELEASES/latest/download"
  cli_only=
  while [ $# -gt 0 ]; do
    case "$1" in
      --cli-only) cli_only=1 ;;
      --version)
        [ $# -gt 1 ] || fail '--version needs a number, such as 0.1.0.'
        shift
        from="$RELEASES/download/v${1#v}"
        ;;
      *) fail "unknown option: $1" ;;
    esac
    shift
  done
  target=$(platform)
  work=$(mktemp -d)
  trap 'rm -rf "$work"' EXIT
  trap 'exit 1' HUP INT TERM

  case "$target" in
    macos-*) ;;
    *)
      [ -n "$cli_only" ] || say 'The desktop app is not packaged for Linux yet. Installing the command only.'
      cli_only=1
      ;;
  esac

  # Download and check everything before changing anything.
  fetch SHA256SUMS
  prepare_command
  [ -n "$cli_only" ] || prepare_app
  [ -n "$cli_only" ] || install_app
  install_command
}

# Everything runs from here, so that a script cut off while downloading does nothing.
main "$@"
