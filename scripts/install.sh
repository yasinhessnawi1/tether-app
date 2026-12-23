#!/bin/sh
# Puts Tether on this machine, for this user only. No root. On Linux the server program,
# on a Mac with Apple silicon the app. A server that is online already is updated: its
# terminals run on.
#   TETHER_FROM   where the files are (an address or a folder)
#   TETHER_BIN    where the program goes (default ~/.local/bin, on a Mac /Applications)
set -eu
# The pid of the service that runs from "$to/tether", if there is one.
online() {
  # Only the first line: older versions leave the end of a longer text behind it.
  p=$(sed -n '1s/ .*//p' "$conf/online.lock" 2>/dev/null) || return 0
  case "$p" in ''|*[!0-9]*) return 0 ;; esac
  [ "$(readlink "/proc/$p/exe" 2>/dev/null)" != "$to/tether" ] || echo "$p"
}

again() {
  cd "$HOME"
  if [ -z "${TETHER_CONFIG_DIR:-}" ] && [ -e "${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/tether.service" ] && systemctl --user start tether.service 2>/dev/null; then :
  elif command -v setsid >/dev/null; then setsid "$to/tether" serve < /dev/null > "$conf/serve.log" 2>&1 &
  else nohup "$to/tether" serve < /dev/null > "$conf/serve.log" 2>&1 &
  fi
  n=0
  until [ -n "$(online)" ] && grep -q " online" "$conf/online.lock"; do
    n=$((n + 1))
    [ $n -lt 150 ] || { echo "tether: it is installed but not online yet. Start it with: $to/tether serve" >&2; exit 1; }
    sleep 0.2
  done
  echo "Online again. From now on it updates itself."
}

main() {
  from=${TETHER_FROM:?set TETHER_FROM to the address of a release}
  to=${TETHER_BIN:-$HOME/.local/bin}
  case "$(uname -s)-$(uname -m)" in
    Linux-x86_64) file=tether-linux-x64 ;;
    Darwin-arm64) file=tether-macos-arm64.tar.gz to=${TETHER_BIN:-/Applications} ;;
    *) echo "tether: no build for $(uname -s) $(uname -m) yet" >&2; exit 1 ;;
  esac
  work=$(mktemp -d)
  trap 'rm -rf "$work"' EXIT
  fetch() {
    case "$from" in
      https://*) if command -v curl >/dev/null; then curl -fsSL "$from/$1" -o "$work/$1"; else wget -qO "$work/$1" "$from/$1"; fi ;;
      *) cp "$from/$1" "$work/$1" ;;
    esac
  }
  fetch "$file"
  fetch SHA256SUMS
  # A cut or changed download is not installed.
  (cd "$work" && grep " $file\$" SHA256SUMS | if command -v sha256sum >/dev/null; then sha256sum -c -; else shasum -a 256 -c -; fi >/dev/null) || { echo "tether: the download is damaged, nothing was installed" >&2; exit 1; }
  mkdir -p "$to"
  if [ "$file" = tether-macos-arm64.tar.gz ]; then
    [ ! -e "$to/Tether.app" ] || { echo "tether: Tether is in $to already; it updates itself" >&2; exit 1; }
    tar -xzf "$work/$file" -C "$work"
    codesign --verify --deep --strict "$work/Tether.app" || { echo "tether: the app is damaged, nothing was installed" >&2; exit 1; }
    mv "$work/Tether.app" "$to/Tether.app"
    echo "Installed $("$to/Tether.app/Contents/MacOS/tether" version) in $to"
    return
  fi
  chmod 755 "$work/$file"
  to=$(cd "$to" && pwd -P)
  cp -p "$work/$file" "$to/.tether.new"
  "$to/.tether.new" version >/dev/null || { rm -f "$to/.tether.new"; echo "tether: it does not run here, nothing was changed" >&2; exit 1; }
  conf=${TETHER_CONFIG_DIR:-${XDG_CONFIG_HOME:-$HOME/.config}/tether}
  pid=$(online)
  if [ -z "$pid" ] && command -v pgrep >/dev/null && pgrep -u "$(id -u)" -f "^$to/tether serve" >/dev/null; then
    rm -f "$to/.tether.new"
    echo "tether: one is running from here, but its notes in $conf do not say so. Nothing was changed." >&2
    exit 1
  fi
  # Before the file changes: a version before 0.4 finds its own program to hand the terminals
  # over only while that is in its old place.
  if [ -n "$pid" ]; then
    echo "Tether is online here. It stops for a moment; its terminals run on."
    kill "$pid"
    n=0
    while [ -n "$(online)" ]; do
      n=$((n + 1))
      [ $n -lt 150 ] || { rm -f "$to/.tether.new"; echo "tether: the running one does not stop, nothing was changed" >&2; exit 1; }
      sleep 0.2
    done
  fi
  mv -f "$to/.tether.new" "$to/tether"
  echo "Installed $("$to/tether" version) in $to"
  if [ -n "$pid" ]; then again; return; fi
  case ":$PATH:" in *":$to:"*) echo "Next: tether pair" ;; *) echo "Next: $to/tether pair" ;; esac
}
main "$@"
