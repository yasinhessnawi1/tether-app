#!/bin/sh
# This Tether against a released one, over a real relay. The released one runs in a network of
# its own that lets no UDP out, so nothing can be direct, and has 700 made-up sessions.
# For CI only: it needs sudo and changes the firewall. Usage: old-far-side.sh <released tether>
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d /tmp/tether-far.XXXXXX)
chmod 755 "$work"
mkdir -p "$work/h/bin"
cp "$1" "$work/h/bin/tether" && chmod 755 "$work/h/bin/tether"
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
  --ignored --exact --nocapture peer::term::tests::a_released_0_24_1_on_the_other_side_of_a_real_relay
