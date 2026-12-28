#!/bin/sh
# One command that verifies the app without a window: the notes, type check, frontend
# unit tests, frontend build, backend build, backend unit tests, the hermetic
# backend tests and the self test.
#
# Hermetic from the backend tests on: they run with HOME pointing at a scratch
# folder, with a stand-in claude and a stand-in ssh. No Claude config dir of
# yours is read, the real claude is never started and no host is contacted.
#
#   sh scripts/check.sh          (or: pnpm check)
#
# Exit status: 0 when every step passed, 1 otherwise. The log of a failed step
# is printed; all logs stay in the folder named at the end when a step failed.

cd "$(dirname "$0")/.." || exit 1
repo=$(pwd -P)

need() {
  command -v "$1" >/dev/null 2>&1 || { echo "check: $1 is not on PATH" >&2; exit 1; }
}
need pnpm
need cargo
case "$(node --version 2>/dev/null)" in
  v2[2-9]*|v[3-9][0-9]*) ;;
  *) echo "check: Node 22 or newer is needed (found: $(node --version 2>/dev/null || echo none))" >&2; exit 1 ;;
esac

work=$(mktemp -d /tmp/tether-check.XXXXXX) || exit 1
mkdir -p "$work/home" "$work/tmp" "$work/bin" "$work/logs"
# Unit tests have no business with a remote host.
printf '#!/bin/sh\necho "ssh is not available in the unit tests" >&2\nexit 255\n' > "$work/bin/ssh"
chmod +x "$work/bin/ssh"

# cargo keeps its registry, and rustup its toolchains, under the real home; say
# so before HOME changes.
cargo_home=${CARGO_HOME:-$HOME/.cargo}
rustup_home=${RUSTUP_HOME:-$HOME/.rustup}

# The backend tests under a scratch home, with sh as the login shell, so that
# no start-up file and no account of the person running this is involved.
scratch() {
  env -u CLAUDE_CONFIG_DIR -u TETHER_CLAUDE_BIN -u TETHER_BROWSER -u TETHER_CONFIG_DIR \
    -u TETHER_SSH_TIMEOUT_MS -u TETHER_SMOKE -u ENV -u BASH_ENV \
    HOME="$work/home" SHELL=/bin/sh TMPDIR="$work/tmp" PATH="$work/bin:$PATH" \
    CARGO_HOME="$cargo_home" RUSTUP_HOME="$rustup_home" CARGO_NET_OFFLINE=true "$@"
}

results=
failed=0
blocked=0
t_all=$(date +%s)

# step <name> <command...>: runs it, keeps its log, prints one line.
step() {
  name=$1
  shift
  log="$work/logs/$(echo "$name" | tr ' ' '-').log"
  if [ "$blocked" -eq 1 ]; then
    printf '  skip  %s\n' "$name"
    results="$results
  skip  $name (an earlier step it needs failed)"
    return
  fi
  t0=$(date +%s)
  if "$@" > "$log" 2>&1; then
    secs=$(( $(date +%s) - t0 ))
    printf '  ok    %s (%s s)\n' "$name" "$secs"
    results="$results
  ok    $name (${secs} s)"
  else
    secs=$(( $(date +%s) - t0 ))
    failed=$((failed + 1))
    printf '  FAIL  %s (%s s)\n' "$name" "$secs"
    tail -n 60 "$log" | sed 's/^/        /'
    results="$results
  FAIL  $name (${secs} s)  log: $log"
    return 1
  fi
}

echo "check: $repo"
# The notes are private and live in the main checkout only; a clone without them has nothing to check.
notes=$(dirname "$(git rev-parse --path-format=absolute --git-common-dir 2>/dev/null)")/.docs/docs.py
[ -f "$notes" ] && step "notes" python3 "$notes" check
step "typecheck" pnpm exec tsc --noEmit
step "frontend tests" pnpm exec vitest run
# The backend embeds dist/ at compile time, so nothing after this can run without it.
step "frontend build" pnpm exec vite build || blocked=1
cd src-tauri || exit 1
step "backend build" cargo build --all-targets || blocked=1
step "backend unit tests" scratch cargo test --lib
step "a persona and the rest" scratch cargo test --test persona --test limit --test settings
step "speed of a long list" scratch cargo test --lib -- --ignored --exact --nocapture fsops::tests::remote_list_of_2000_files_is_quick
step "a move broken off at every step" scratch cargo test --lib -- --ignored --exact moving::tests::a_move_that_breaks_off_changes_nothing_and_can_be_repeated moving::tests::a_plain_move_that_breaks_off_changes_nothing_and_can_be_repeated
step "hermetic tests" scratch cargo test --test hermetic -- --skip selftest
step "self test" scratch cargo test --test hermetic -- selftest

echo
echo "check: summary$results"
total=$(( $(date +%s) - t_all ))
if [ "$failed" -eq 0 ] && [ "$blocked" -eq 0 ]; then
  rm -rf "$work"
  echo "check: all steps passed in ${total} s"
  exit 0
fi
echo "check: $failed step(s) FAILED in ${total} s; logs in $work/logs"
exit 1
