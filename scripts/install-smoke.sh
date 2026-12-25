#!/bin/sh
# The installer on a machine where an older Tether is online with an open terminal: the
# terminal's program must live on. Linux, needs a network.
# Usage: install-smoke.sh <old tether> <folder of the release> <left_terminal program> [systemd]
# With "systemd" it uses this user's real home and service manager: for CI only.
set -eu
old=$1 rel=$2 left=$3 sd=${4:-}
work=$(mktemp -d /tmp/tether-install.XXXXXX)
unset TETHER_CONFIG_DIR XDG_CONFIG_HOME XDG_CACHE_HOME || true
[ -n "$sd" ] || { export HOME="$work/h"; mkdir -p "$HOME"; unset XDG_RUNTIME_DIR DBUS_SESSION_BUS_ADDRESS || true; }
export SHELL=/bin/sh TETHER_FROM="$rel" TETHER_BIN="$work/bin"
conf=$HOME/.config/tether t=$work/bin/tether shell=
fail() { echo "FAIL: $*" >&2; cat "$work"/*.log "$conf/serve.log" >&2 2>/dev/null || true; exit 1; }
quit() { "$t" uninstall --yes >/dev/null 2>&1 || true; [ -z "$shell" ] || kill -9 "$shell" 2>/dev/null || true; rm -rf "$work"; }
trap quit EXIT
mkdir -p "$work/bin" && cp "$old" "$t" && chmod 755 "$t"
v1=$("$t" version)

shell=$("$left" "$t")
kill -0 "$shell" || fail "no open terminal to begin with"
"$t" pair > "$work/pair.log" 2>&1 & pairing=$!
for _ in $(seq 1 80); do ! grep -q "Pairing code" "$work/pair.log" || break; sleep 0.5; done
kill $pairing
"$t" status | grep -q "online for paired" || fail "the old one is not online"
[ -z "$sd" ] || systemctl --user is-active tether >/dev/null || fail "not run by systemd"
pid=$(sed -n '1s/ .*//p' "$conf/online.lock")

sh "$(dirname "$0")/install.sh" | tee "$work/install.log"
v2=$("$t" version)
[ "$v1" != "$v2" ] || fail "still $v1"
grep -q "Online again" "$work/install.log" || fail "not online again"
now=$(sed -n '1s/ .*//p' "$conf/online.lock")
[ "$now" != "$pid" ] && [ "$(readlink "/proc/$now/exe")" = "$t" ] || fail "the old one still runs"
[ -z "$sd" ] || [ "$(systemctl --user show -p MainPID --value tether)" = "$now" ] || fail "not run by systemd any more"
if [ -n "$sd" ]; then journalctl --user -u tether --no-pager -n 20 > "$work/said.log"; else cp "$conf/serve.log" "$work/said.log"; fi
[ -n "$sd" ] || grep -q "with 1 terminals from before" "$work/said.log" || fail "the terminal was not taken over"
sleep 2
kill -0 "$shell" 2>/dev/null || fail "the terminal's shell has ended"
[ "$(ls "$conf" | grep -c '^keep-')" = 0 ] || fail "a keeper still holds the terminal"
"$t" uninstall --yes > "$work/uninstall.log"
grep -q "Ended 1 terminals" "$work/uninstall.log" || fail "the new one does not know the terminal"
# Typed in one of its own terminals, which ends on the way: nothing of it is left all the same.
cp "$rel/tether-linux-x64" "$t" && chmod 755 "$t"
shell=$("$left" "$t" "sleep 4; '$t' uninstall --yes")
kill -0 "$shell" || fail "no second terminal"
for _ in $(seq 1 80); do [ -e "$t" ] || [ -e "$conf" ] || break; sleep 0.25; done
[ ! -e "$t" ] && [ ! -e "$conf" ] || fail "uninstalled halfway from a terminal of its own: $(ls -A "$conf" "$work/bin" 2>&1)"
for _ in $(seq 1 40); do kill -0 "$shell" 2>/dev/null || break; sleep 0.25; done
if kill -0 "$shell" 2>/dev/null; then fail "its own terminal runs on"; fi
# What could not be done there is still to be read afterwards: a paired machine that is not online.
cp "$rel/tether-linux-x64" "$t" && chmod 755 "$t"
shell=$("$left" "$t" "sleep 4; '$t' uninstall --yes")
kill -0 "$shell" || fail "no third terminal"
echo '{"peers":[{"id":"5866666666666666666666666666666666666666666666666666666666666666","name":"asleep","server":false,"controlsMe":true,"iControl":false}]}' > "$conf/peers.json"
for _ in $(seq 1 240); do [ -e "$t" ] || break; sleep 0.25; done
[ ! -e "$t" ] && [ "$(ls -A "$conf")" = uninstall.log ] || fail "after an uninstall with a machine that is away: $(ls -A "$conf" "$work/bin" 2>&1)"
grep -q "Not reached: asleep" "$conf/uninstall.log" || fail "nothing says that a machine was not told"
rm "$conf/uninstall.log" && rmdir "$conf"
echo "install smoke: ok ($v1 to $v2${sd:+, systemd})"
