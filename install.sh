#!/bin/sh
# Installs ShoHerd from GitHub Releases. Run it again to update.
#
#   curl -fsSL https://raw.githubusercontent.com/hukusuke1007/shoherd/main/install.sh | sh
#
# On a Mac, it needs Apple silicon. ShoHerd.app goes to /Applications, or to ~/Applications if that is
# not writable, and ~/.local/bin/shoherd becomes a link to the command inside it.
#
# On an Ubuntu desktop (24.04 or later), it installs a .deb with apt, so sudo asks for your password.
# On servers, over SSH and on other Linux systems, it puts only the command in ~/.local/bin, and does
# not ask for a password.
#
# It does not edit your shell's startup files.
#
# To pass options, put them after `sh -s --`:
#   --cli-only         Install only the shoherd command
#   --version X.Y.Z    Install this version instead of the latest one
set -eu

RELEASES=https://github.com/hukusuke1007/shoherd/releases
BIN="$HOME/.local/bin"
# Where the command is inside the app.
INSIDE=ShoHerd.app/Contents/MacOS/shoherd-desktop
# Where Linux says which distribution it is.
RELEASE_FILE=/etc/os-release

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

# Checks that the app has a desktop to run on. If not, says why.
has_desktop() {
  if [ -z "${WAYLAND_DISPLAY-}${DISPLAY-}" ] || [ -n "${SSH_CONNECTION-}" ]; then
    say 'This is not a desktop session, so only the command will be installed.'
    return 1
  fi
  # shellcheck source=/dev/null
  if [ -r "$RELEASE_FILE" ]; then . "$RELEASE_FILE"; fi
  major=${VERSION_ID-}
  major=${major%%.*}
  if [ "${ID-}" != ubuntu ] || [ "${major:-0}" -lt 24 ]; then
    say "The app needs Ubuntu 24.04 or later, and this is ${PRETTY_NAME:-another system}."
    say 'Only the command will be installed.'
    return 1
  fi
}

fetch() {
  curl -fsSL --proto '=https' --retry 3 -o "$work/$1" "$from/$1" ||
    fail "could not download $from/$1"
}

# Before 0.2.0, there was no app for Linux, and the Mac app could not act as the command.
has_command_in_app() { grep -q ' ShoHerd-linux-' "$work/SHA256SUMS"; }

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

# Puts a new file or link in place of the old command, so that the command is never missing.
place_command() {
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

install_command() {
  mkdir -p "$BIN"
  rm -f "$BIN/.shoherd.new"
  cp "$work/shoherd" "$BIN/.shoherd.new"
  place_command
}

link_command() {
  mkdir -p "$BIN"
  ln -sf "$1" "$BIN/.shoherd.new"
  place_command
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
}

# Agents may be running the same program as an MCP server, so look for the app only.
say_if_running() {
  if pgrep -f "^$1( --hidden)?\$" >/dev/null; then
    say 'ShoHerd is running. Quit it and open it again to use this version.'
  fi
}

install_on_mac() {
  prepare_app
  if has_command_in_app; then
    version=$("$work/$INSIDE" --version) || fail 'it does not run on this Mac.'
    install_app
    link_command "$folder/$INSIDE"
  else
    prepare_command
    install_app
    install_command
  fi
  say_if_running "$folder/$INSIDE"
}

install_package() {
  download "ShoHerd-$target.deb"
  # apt reads the package as another user.
  chmod 755 "$work"
  say 'Installing it with apt, so that Ubuntu can remove it later. sudo may ask for your password.'
  if [ "$(id -u)" = 0 ]; then set --; else set -- sudo; fi
  "$@" apt-get install -y --allow-downgrades "$work/ShoHerd-$target.deb" ||
    fail 'apt could not install it. With --cli-only, only the command is installed.'
  # A command from before would hide the one in the package.
  if [ -e "$BIN/shoherd" ] || [ -L "$BIN/shoherd" ]; then
    version=$(shoherd-desktop --version)
    link_command "$(command -v shoherd-desktop)"
  fi
  say 'Open ShoHerd from your apps.'
  say_if_running '(/usr/bin/)?shoherd-desktop'
}

main() {
  from="$RELEASES/latest/download"
  cli_only=
  while [ $# -gt 0 ]; do
    case "$1" in
      --cli-only) cli_only=1 ;;
      --version)
        [ $# -gt 1 ] || fail '--version needs a number, such as 0.2.0.'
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

  # Everything is downloaded and checked before anything is changed.
  fetch SHA256SUMS
  if [ -z "$cli_only" ]; then
    case "$target" in
      macos-*)
        install_on_mac
        return
        ;;
    esac
    if has_command_in_app && has_desktop; then
      install_package
      return
    fi
  fi
  prepare_command
  install_command
}

# Everything runs from here, so that a script cut off while downloading does nothing.
main "$@"
