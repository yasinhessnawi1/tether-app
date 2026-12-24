#!/bin/sh
# Collects what a public release holds: programs, installer, checksums, the licences of the
# libraries in them, and the signed list by which installed Tethers update themselves. No
# source code. Usage: release.sh <owner/repo> <out> <tether-linux-x64> <Tether.app> <key file> [windows folder]
# The Windows folder holds the three tether-windows-x64*.exe from the build on GitHub.
set -eu
repo=$1 out=$2 linux=$3 app=$4 key=$5 win=${6:-}
here=$(cd "$(dirname "$0")" && pwd)
version=$("$app/Contents/MacOS/tether" version | sed 's/^tether //')
grep -q "\"version\": \"$version\"" "$here/../src-tauri/tauri.conf.json" || { echo "release: the app is $version, the source is not" >&2; exit 1; }
# The Linux program cannot run here, but it names its version.
strings - "$linux" | grep -qF "$version" || { echo "release: $linux is not $version" >&2; exit 1; }
if [ -n "$win" ]; then
  # The installer is packed and says nothing; the two programs name their version.
  for f in "$win/tether-windows-x64.exe" "$win/tether-windows-x64-app.exe"; do
    strings - "$f" | grep -qF "$version" || { echo "release: $f is not $version" >&2; exit 1; }
  done
  [ -s "$win/tether-windows-x64-setup.exe" ] || { echo "release: no Windows installer" >&2; exit 1; }
  python3 - "$win/tether-windows-x64-setup.exe" "$(sed -n 's/^version = "\(.*\)"/\1/p' "$(dirname "$0")/../src-tauri/Cargo.toml" | head -1)" <<'P' || exit 1
import sys
b, key = open(sys.argv[1], "rb").read(), "ProductVersion".encode("utf-16le")
at = b.find(key) + len(key)
has = b[at:at + 40].decode("utf-16le", "ignore").strip("\0").split("\0")[0]
if has != sys.argv[2]:
    sys.exit(f"release: the Windows installer holds {has}, not {sys.argv[2]}")
P
fi
# Paths of the machine that built it have no business in a public file.
for f in "$linux" "$app/Contents/MacOS/tether" ${win:+"$win/tether-windows-x64.exe" "$win/tether-windows-x64-app.exe"}; do
  # The address of the public releases is the one exception.
  if strings - "$f" | LC_ALL=C sed "s|github.com/$repo||g" | grep -qF -e "$(id -un)" -e /Users/; then echo "release: $f names the person who built it" >&2; exit 1; fi
done
codesign --verify --deep --strict "$app"
rm -rf "$out"
mkdir -p "$out"
cp "$linux" "$out/tether-linux-x64"
COPYFILE_DISABLE=1 tar -czf "$out/tether-macos-arm64.tar.gz" --uid 0 --gid 0 --uname root --gname wheel -C "$(dirname "$app")" Tether.app
# The published installer knows where it came from.
sed "s|\${TETHER_FROM:?[^}]*}|\${TETHER_FROM:-https://github.com/$repo/releases/latest/download}|" "$here/install.sh" > "$out/install.sh"
grep -q "releases/latest/download" "$out/install.sh"
if [ -n "$win" ]; then
  cp "$win/tether-windows-x64.exe" "$win/tether-windows-x64-app.exe" "$win/tether-windows-x64-setup.exe" "$out/"
  sed "s|if (-not \$from) { throw .*|if (-not \$from) { \$from = 'https://github.com/$repo/releases/latest/download' }|" "$here/install.ps1" > "$out/install.ps1"
  grep -q "releases/latest/download" "$out/install.ps1"
fi
(cd "$here/.." && pnpm licenses list --prod --json) > "$out/npm.json"
(cd "$here/../src-tauri" && cargo metadata --format-version 1 --locked) | python3 -I "$here/licences.py" "$out/npm.json" > "$out/THIRD-PARTY-LICENCES.txt"
rm "$out/npm.json"
cd "$out"
out=$(pwd -P)
shasum -a 256 tether-linux-x64 tether-macos-arm64.tar.gz install.sh THIRD-PARTY-LICENCES.txt ${win:+tether-windows-x64.exe tether-windows-x64-app.exe tether-windows-x64-setup.exe install.ps1} > SHA256SUMS
sum() { shasum -a 256 "$1" | cut -d ' ' -f 1; }
more=
[ -z "$win" ] || more=",
\"windows-x86_64\":{\"name\":\"tether-windows-x64.exe\",\"sha256\":\"$(sum tether-windows-x64.exe)\"},
\"windows-x86_64-app\":{\"name\":\"tether-windows-x64-app.exe\",\"sha256\":\"$(sum tether-windows-x64-app.exe)\"}"
cat > latest.json <<J
{"version":"$version","files":{
"linux-x86_64":{"name":"tether-linux-x64","sha256":"$(sum tether-linux-x64)"},
"macos-aarch64":{"name":"tether-macos-arm64.tar.gz","sha256":"$(sum tether-macos-arm64.tar.gz)"}$more}}
J
(cd "$here/../src-tauri" && cargo run -q --example release_key -- sign "$key" "$out/latest.json")
echo "release $version in $out"
