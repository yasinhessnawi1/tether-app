#!/bin/sh
# This Tether against a released one, over a real relay. The released one runs in a network of
# its own that lets no UDP out, so nothing can be direct, and has 700 made-up sessions.
# For CI only: it needs sudo and changes the firewall. Usage: old-far-side.sh <address of a released tether>
#
# Where the download or every relay is out of reach, nothing is tested: it says so as a warning of
# the run and ends well. Once both were reached, whatever fails is a fault.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d /tmp/tether-far.XXXXXX)
chmod 755 "$work"
mkdir -p "$work/h/bin"

not_done() {
  echo "::warning title=NOT TESTED: a released Tether over a real relay::$1 cannot be reached ($2). This check was NOT done, and says nothing about this version."
  [ -z "${GITHUB_STEP_SUMMARY:-}" ] || echo "**NOT TESTED: a released Tether over a real relay.** $1 cannot be reached ($2)." >> "$GITHUB_STEP_SUMMARY"
  rm -rf "$work"
  exit 0
}
# What a server answers, as a number. 000: nothing, or not to its end.
answer() { curl -sSL --connect-timeout 10 --max-time "$1" -o "$2" -w '%{http_code}' "$3" 2>"$work/why" || echo 000; }

got=$(answer 120 "$work/h/bin/tether" "$1")
case "$got" in
  200) ;;
  # It broke off, or the server has trouble of its own.
  *000|429|5??) not_done "The download of the released Tether" "$(tail -1 "$work/why" | grep . || echo "answer $got")" ;;
  *) echo "FAIL: the download of the released Tether answers $got: is the address right?" >&2; exit 1 ;;
esac
chmod 755 "$work/h/bin/tether"
# Where two machines find each other, and the relays. One relay is enough.
got=$(answer 15 /dev/null "${TETHER_TEST_LOOKUP:-https://dns.iroh.link/}")
case "$got" in *000|5??) not_done "The server where machines find each other" "$(tail -1 "$work/why" | grep . || echo "answer $got")" ;; esac
relay=
for r in ${TETHER_TEST_RELAYS:-use1-1 usw1-1 euc1-1 aps1-1}; do
  [ "$(answer 10 /dev/null "https://$r.relay.n0.iroh.link/ping")" != 200 ] || { relay=$r; break; }
done
[ -n "$relay" ] || not_done "The relay" "none of them answers"
[ -z "${TETHER_TEST_REACH:-}" ] || { echo "both can be reached"; rm -rf "$work"; exit 0; }
cat > "$work/old" <<EOF
#!/bin/sh
exec sudo ip netns exec far sudo -u $(id -un) env -i HOME=$work/h SHELL=/bin/sh PATH=/usr/bin:/bin $work/h/bin/tether "\$@"
EOF
chmod 755 "$work/old"
quit() {
  "$work/old" uninstall --yes >/dev/null 2>&1 || true
  sudo ip netns del far 2>/dev/null || true
}
trap quit EXIT

sudo ip netns add far
sudo ip link add far0 type veth peer name far1 netns far
sudo ip addr add 10.77.0.1/24 dev far0 && sudo ip link set far0 up
sudo ip -n far addr add 10.77.0.2/24 dev far1 && sudo ip -n far link set far1 up && sudo ip -n far link set lo up
sudo ip -n far route add default via 10.77.0.1
sudo mkdir -p /etc/netns/far && echo "nameserver 1.1.1.1" | sudo tee /etc/netns/far/resolv.conf >/dev/null
sudo sysctl -qw net.ipv4.ip_forward=1
sudo iptables -t nat -A POSTROUTING -s 10.77.0.0/24 -j MASQUERADE
sudo iptables -I FORWARD -i far0 -j ACCEPT
sudo iptables -I FORWARD -o far0 -j ACCEPT
# Also not to this machine itself.
for c in OUTPUT INPUT; do
  sudo ip netns exec far iptables -A $c -p udp --dport 53 -j ACCEPT
  sudo ip netns exec far iptables -A $c -p udp --sport 53 -j ACCEPT
  sudo ip netns exec far iptables -A $c -p udp -j DROP
done

folder=$work/h/.claude/projects/-made-up
mkdir -p "$folder"
for n in $(seq 1 700); do
  id=$(printf '00000000-0000-4000-8000-%012d' "$n")
  printf '{"type":"user","sessionId":"%s","cwd":"/made/up","timestamp":"2026-01-01T00:00:00Z","uuid":"%s","message":{"role":"user","content":"question %s about %s"}}\n' \
    "$id" "$id" "$n" "$(echo "$n" | sha256sum)" > "$folder/$id.jsonl"
done

cd "$here/src-tauri"
TETHER_OLD="$work/old" cargo test --locked --no-default-features --features memory --lib -- \
  --ignored --exact --nocapture peer::term::tests::a_released_one_on_the_other_side_of_a_real_relay
