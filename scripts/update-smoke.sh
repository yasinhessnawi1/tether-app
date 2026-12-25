#!/bin/sh
# A server program that updates itself while it runs: signed, taken, started again under the
# same process id. Needs a network for going online. Both programs are test builds that accept
# <key file>. Usage: update-smoke.sh <old tether> <new tether> <release_key program> <key file>
set -eu
old=$1 new=$2 sign=$3 key=$4
work=$(mktemp -d /tmp/tether-update.XXXXXX)
work=$(cd "$work" && pwd -P)
mkdir -p "$work/bin" "$work/rel"
cp "$old" "$work/bin/tether"
t() { env HOME="$work" SHELL=/bin/sh TETHER_CONFIG_DIR="$work/c" TETHER_UPDATE_FROM="$work/rel" "$work/bin/tether" "$@"; }
fail() { echo "FAIL: $*" >&2; cat "$work"/*.log >&2 || true; exit 1; }
quit() { [ -z "${pid:-}" ] || kill "$pid" 2>/dev/null || true; rm -rf "$work"; }
trap quit EXIT
sum() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d ' ' -f 1; }
v1=$("$old" version | cut -d ' ' -f 2) v2=$("$new" version | cut -d ' ' -f 2)
[ "$v1" != "$v2" ] || fail "two different versions are needed"
os=linux; [ "$(uname -s)" = Linux ] || os=macos
arch=$(uname -m | sed 's/arm64/aarch64/')
cp "$new" "$work/rel/prog"
printf '{"version":"%s","files":{"%s-%s":{"name":"prog","sha256":"%s"}}}' "$v2" "$os" "$arch" "$(sum "$work/rel/prog")" > "$work/rel/latest.json"

HOME=$work SHELL=/bin/sh TETHER_CONFIG_DIR=$work/c TETHER_UPDATE_FROM=$work/rel "$work/bin/tether" serve > "$work/serve.log" 2>&1 & pid=$!
wait_for() { for _ in $(seq 1 80); do grep -q "$1" "$work/serve.log" && return; sleep 0.25; done; fail "no \"$1\""; }
wait_for "tether $v1: online"

echo "$(printf '%0128d' 0)" > "$work/rel/latest.json.sig"
t update > "$work/forged.log" 2>&1 && fail "took an update that nobody signed"
[ "$(t version)" = "tether $v1" ] || fail "changed by an update that nobody signed"

"$sign" sign "$key" "$work/rel/latest.json"
t update > "$work/update.log" || fail "update"
wait_for "tether $v2: online"
kill -0 "$pid" || fail "the service has another process id"
[ "$(cut -d ' ' -f 1 "$work/c/online.lock")" = "$pid" ] || fail "another process is online"
# It says so once the network has answered.
for _ in $(seq 1 80); do t status > "$work/status.log"; ! grep -q "online for paired" "$work/status.log" || break; sleep 0.25; done
grep -q "online for paired" "$work/status.log" || fail "not online"
t update | grep -q "newest" || fail "updates twice"
serve() { HOME=$work SHELL=/bin/sh TETHER_CONFIG_DIR=$work/c TETHER_UPDATE_FROM=$work/rel "$work/bin/tether" serve > "$work/serve.log" 2>&1 & pid=$!; }

# Stopped by somebody in its first minute, it is not a bad one. After that it is not on trial any more.
[ -e "$work/c/update/before-service" ] || fail "no way back in the first minute"
kill "$pid"; wait "$pid" || true
serve
wait_for "tether $v2: online"
for _ in $(seq 1 120); do [ -e "$work/c/update/trial-service" ] || break; sleep 1; done
[ ! -e "$work/c/update/trial-service" ] && [ ! -e "$work/c/update/before-service" ] || fail "it runs and is still on trial"
[ "$(t version)" = "tether $v2" ] && [ ! -e "$work/c/update/refused" ] || fail "a stop counts as a crash"

# One that dies soon after it is online gets one more try. The second time it makes room for the one
# before it when it is started again.
kill "$pid"; wait "$pid" || true
cp "$old" "$work/bin/tether"
serve
wait_for "tether $v1: online"
t update > "$work/dies.log" || fail "update to one that dies"
wait_for "tether $v2: online"
kill -9 "$pid"; wait "$pid" || true
serve
wait_for "tether $v2: online"
[ ! -e "$work/c/update/refused" ] || fail "refused after it died once"
kill -9 "$pid"; wait "$pid" || true
serve
wait_for "tether $v1: online"
grep -q "the version before it is back" "$work/serve.log" || fail "the one that died did not go back"
[ "$(t version)" = "tether $v1" ] || fail "the one that died is still there"
t update | grep -q "newest" || fail "takes the one that died again"
rm "$work/c/update/refused"

# So does one that cannot go online twice, and it is not taken again. A window that has left is
# followed only by one that is online.
mv "$work/c/identity.key" "$work/key" && mkdir "$work/c/identity.key"
printf leaving > "$work/c/window.service"
t update > "$work/bad.log" || fail "update to a bad one"
grep -q "Updated to $v2" "$work/bad.log" || fail "the bad one was not tried"
wait "$pid" || true
grep -q "the version before it is back" "$work/serve.log" || fail "it did not go back"
[ "$(grep -c "starting again as the program" "$work/serve.log")" -ge 4 ] || fail "the bad one had no second try"
[ "$(t version)" = "tether $v1" ] || fail "the bad one is still there"
[ -e "$work/c/window.service" ] || fail "one that was never online has followed the window"
rmdir "$work/c/identity.key" && mv "$work/key" "$work/c/identity.key"
serve
wait_for "tether $v1: online"
[ ! -e "$work/c/window.service" ] || fail "the window is still followed"
t update | grep -q "newest" || fail "takes the bad one again"
echo "update smoke: ok ($v1 to $v2)"
