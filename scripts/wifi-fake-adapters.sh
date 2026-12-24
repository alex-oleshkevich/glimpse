#!/usr/bin/env bash
# Two Wi-Fi adapters and two networks, made of simulated radios (mac80211_hwsim).
#
# Usage: sudo scripts/wifi-fake-adapters.sh [networks...]
#
# wlan0 and wlan1 are for NetworkManager. The others are access points: "Birch" (WPA2, password
# "correct horse") and "Free" (open), or the names given; a name with a password is "name=password".
# Ctrl-C takes everything away. Run it in the VM, never on a computer that is online over Wi-Fi.
set -euo pipefail

[[ $EUID == 0 ]] || { echo "needs root" >&2; exit 1; }
for command in wpa_supplicant dnsmasq nmcli; do
  command -v "$command" >/dev/null || { echo "missing: $command" >&2; exit 1; }
done
if [[ -n "$(find /sys/class/net/*/phy80211 -maxdepth 0 2>/dev/null)" ]]; then
  echo "this computer already has Wi-Fi" >&2
  exit 1
fi

networks=("$@")
[[ $# -gt 0 ]] || networks=("Birch=correct horse" "Free")
state=$(mktemp -d)

cleanup() {
  trap - EXIT INT TERM
  for pid in "$state"/*.pid; do
    kill "$(cat "$pid")" 2>/dev/null || true
  done
  sleep 1
  modprobe -r mac80211_hwsim || true
  rm -r "$state"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

modprobe mac80211_hwsim radios=$((2 + ${#networks[@]}))
sleep 2
for at in "${!networks[@]}"; do
  radio=wlan$((at + 2))
  name=${networks[at]%%=*}
  secret='key_mgmt=NONE'
  if [[ ${networks[at]} == *=* ]]; then
    secret=$'key_mgmt=WPA-PSK\n  proto=RSN\n  pairwise=CCMP\n  psk="'"${networks[at]#*=}\""
  fi
  nmcli device set "$radio" managed no
  printf 'network={\n  ssid="%s"\n  mode=2\n  frequency=%s\n  %s\n}\n' \
    "$name" $((2412 + 25 * (at % 3))) "$secret" >"$state/$radio.conf"
  wpa_supplicant -B -i "$radio" -c "$state/$radio.conf" -P "$state/$radio.pid" >/dev/null
  ip address add "10.77.$at.1/24" dev "$radio"
  dnsmasq --conf-file=/dev/null --port=0 --interface="$radio" --bind-interfaces \
    --dhcp-range="10.77.$at.10,10.77.$at.99,1h" --dhcp-leasefile="$state/$radio.leases" \
    --pid-file="$state/$radio-dhcp.pid"
  echo "$name on $radio"
done
echo "ready"
sleep infinity &
wait $!
