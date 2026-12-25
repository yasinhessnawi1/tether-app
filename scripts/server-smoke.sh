#!/bin/sh
# The server program for real: two copies with homes of their own pair over the internet,
# then one is uninstalled. Needs a network. Usage: server-smoke.sh <tether> [systemd]
# With "systemd" the first copy uses this user's real home and service manager: for CI only.
set -eu
bin=$1
work=$(mktemp -d /tmp/tether-smoke.XXXXXX)
work=$(cd "$work" && pwd -P)
mkdir -p "$work/a/bin" "$work/b"
cp "$bin" "$work/a/bin/tether"
a() { if [ "${sd:-}" ]; then "$work/a/bin/tether" "$@"; else HOME="$work/a" SHELL=/bin/sh "$work/a/bin/tether" "$@"; fi; }
b() { HOME="$work/b" SHELL=/bin/sh "$bin" "$@"; }
sd=${2:-}
unset CLAUDE_CONFIG_DIR TETHER_CONFIG_DIR XDG_CONFIG_HOME XDG_CACHE_HOME || true
fail() { echo "FAIL: $*" >&2; cat "$work"/*.log >&2 || true; exit 1; }
quit() { [ -z "${serve:-}" ] || kill "$serve" 2>/dev/null || true; [ ! -x "$work/a/bin/tether" ] || a uninstall --yes >/dev/null 2>&1 || true; rm -rf "$work"; }
trap quit EXIT

a pair > "$work/pair.log" 2>&1 & pairing=$!
code=
for _ in $(seq 1 60); do
  code=$(sed -n 's/.*Pairing code:  *//p' "$work/pair.log"); [ -z "$code" ] || break; sleep 0.5
done
[ -n "$code" ] || fail "no code"
# It may take a moment until the relay knows the code's address.
for _ in 1 2 3 4 5; do
  if echo y | b join "$code" > "$work/join.log" 2>&1; then break; fi; sleep 1
done
wait $pairing || fail "pair"
grep -q "Paired with" "$work/pair.log" || fail "not paired"
[ -z "$sd" ] || [ "$(systemctl --user is-enabled tether)" = enabled ] || fail "not started with the machine"
for _ in $(seq 1 80); do a status > "$work/status.log"; ! grep -q "online for paired" "$work/status.log" || break; sleep 0.25; done
grep -q "online for paired" "$work/status.log" || fail "not online"
name=$(b status | sed -n 's/^  \(.*\)  (.*/\1/p')
b check "$name" || fail "no answer"
# Not through b: the pid must be the program's own.
HOME="$work/b" SHELL=/bin/sh "$bin" serve > "$work/serve.log" 2>&1 & serve=$!
for _ in $(seq 1 40); do grep -q ": online as" "$work/serve.log" && break; sleep 0.25; done
# The check is asked of the service. It reaches the other side, and can be shown to anybody.
for _ in 1 2 3 4 5; do if a check > "$work/check.log" 2>&1; then checked=1; break; fi; sleep 2; done
[ "${checked:-}" ] || fail "the check finds something wrong"
grep -q "is online in the background" "$work/check.log" || fail "the check does not come from the service"
grep -q "can be reached. It controls this machine" "$work/check.log" || fail "the check does not reach the other side"
if grep -Eq '[0-9a-f]{64}|[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+' "$work/check.log"; then fail "a key or an address in the check"; fi

# A code typed where the service runs: the service does the joining and stays online.
lock=$(if [ "$sd" ]; then echo "$HOME"; else echo "$work/a"; fi)
lock=$(find "$lock/.config/tether" "$lock/Library" -name online.lock 2>/dev/null | head -1)
before=$(cut -d' ' -f1 "$lock")
b pair > "$work/pair2.log" 2>&1 & pairing=$!
code=
for _ in $(seq 1 60); do
  code=$(sed -n 's/.*Pairing code:  *//p' "$work/pair2.log"); [ -z "$code" ] || break; sleep 0.5
done
[ -n "$code" ] || fail "no second code"
echo y | a join "$code" > "$work/join2.log" 2>&1 || fail "join beside the service"
grep -q "It keeps control of this machine" "$work/join2.log" || fail "join took control away"
wait $pairing || fail "the second pairing"
[ "$(cut -d' ' -f1 "$lock")" = "$before" ] || fail "the service went offline for a join"
a status | grep "both ways" >/dev/null || fail "not both ways"

# One account that was signed in through Tether, and one that was there before.
if [ -z "$sd" ]; then
  mkdir -p "$work/a/.local/bin"
  cp "$(dirname "$0")/../src-tauri/tests/fixtures/bin/claude" "$work/a/.local/bin/claude"
  HOME="$work/a" CLAUDE_CONFIG_DIR=/x/added "$work/a/.local/bin/claude" auth login >/dev/null
  HOME="$work/a" "$work/a/.local/bin/claude" auth login >/dev/null
  conf=$(dirname "$(find "$work/a" -name online.lock)")
  echo '{"signedIn":["/x/added"]}' > "$conf/config.json"
fi

a uninstall < /dev/null > "$work/refused.log" 2>&1 && fail "uninstalled without a yes"
[ -x "$work/a/bin/tether" ] || fail "deleted without a yes"
a uninstall --yes 2>&1 | tee "$work/uninstall.log"
grep -q "Tether is gone" "$work/uninstall.log" || fail "uninstall"
grep -q "The paired machines know" "$work/uninstall.log" || fail "the other side was not told"
[ ! -e "$work/a/bin/tether" ] || fail "the program is still there"
if [ -z "$sd" ]; then
  [ "$(ls "$work/a/.fake-logins")" = unset.json ] || fail "signed in: $(ls "$work/a/.fake-logins")"
  rm -rf "$work/a/.fake-logins" "$work/a/.fake-claude.log" "$work/a/.local/bin/claude"
  # What the login shell writes for itself is not ours.
  rm -rf "$work"/a/.bash*
  [ -z "$(find "$work/a" -type f)" ] || fail "left: $(find "$work/a" -type f)"
fi
[ -z "$sd" ] || { [ ! -e "$HOME/.config/tether" ] && [ ! -e "$HOME/.config/systemd/user/tether.service" ]; } || fail "files left"
if pgrep -f "$work/a/bin/tether" >/dev/null; then fail "still running"; fi
b status | grep "Not paired" >/dev/null || fail "the other side still lists it"
echo "server smoke: ok"
