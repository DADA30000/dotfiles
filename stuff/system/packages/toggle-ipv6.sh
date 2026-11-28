set -euo pipefail

HOST_IFACE="tun0"
NS_IFACE="sb-net"

if [[ $EUID -ne 0 ]]; then
  exec run0 -- "$0" "$@"
fi

HOST_PATH="/proc/sys/net/ipv6/conf/${HOST_IFACE}/disable_ipv6"

if [[ ! -f "$HOST_PATH" ]]; then
  echo "Error: $HOST_PATH not found (is ${HOST_IFACE} up?)" >&2
  exit 1
fi

current=$(<"$HOST_PATH")
if [[ "$current" == "0" ]]; then
  target=1
  action="Disabling"
else
  target=0
  action="Enabling"
fi

echo "$action IPv6 (setting disable_ipv6=$target)..."

echo "$target" >"$HOST_PATH"
echo "Host: ${HOST_IFACE} -> $target"

for ns in $(lsns -t net -n -o PATH | sort -u); do
  nsenter --net="$ns" sh -c '
    f="/proc/sys/net/ipv6/conf/$3/disable_ipv6"
    if [ -f "$f" ]; then
      echo "$1" > "$f"
      echo "NS ($2): $3 -> $1"
    fi
  ' _ "$target" "$ns" "$NS_IFACE"
done
