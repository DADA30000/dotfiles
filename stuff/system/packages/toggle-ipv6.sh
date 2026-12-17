set -euo pipefail

HOST_IFACES=("tun0" "all" "default" "lo")
NS_IFACES=("sb-net" "all" "default" "lo")

if [[ $EUID -ne 0 ]]; then
  exec run0 -- "$0" "$@"
fi

PRIMARY_PATH="/proc/sys/net/ipv6/conf/${HOST_IFACES[0]}/disable_ipv6"

if [[ ! -f "$PRIMARY_PATH" ]]; then
  echo "Error: $PRIMARY_PATH not found (is ${HOST_IFACES[0]} up?)" >&2
  exit 1
fi

current=$(<"$PRIMARY_PATH")
if [[ "$current" == "0" ]]; then
  target=1
  action="Disabling"
else
  target=0
  action="Enabling"
fi

echo "$action IPv6 (setting disable_ipv6=$target)..."

for iface in "${HOST_IFACES[@]}"; do
  f="/proc/sys/net/ipv6/conf/${iface}/disable_ipv6"
  if [[ -f "$f" ]]; then
    echo "$target" >"$f"
    echo "Host: ${iface} -> $target"
  fi
done

for ns in $(lsns -t net -n -o PATH | sort -u); do
  nsenter --net="$ns" sh -c '
    target=$1
    ns=$2
    shift 2
    for iface in "$@"; do
      f="/proc/sys/net/ipv6/conf/$iface/disable_ipv6"
      if [ -f "$f" ]; then
        echo "$target" > "$f"
        echo "NS ($ns): $iface -> $target"
      fi
    done
  ' _ "$target" "$ns" "${NS_IFACES[@]}"
done
