set -euo pipefail

TARGET_UID=${SUDO_UID:-${PKEXEC_UID:-$(id -u)}}
[[ $EUID -ne 0 ]] && exec run0 --setenv="TARGET_UID=$TARGET_UID" -- "$0" "$@"

RULE='table inet ipv6_toggle {
  chain output {
    type filter hook output priority -300; policy accept;
    oifname "lo" accept
    ip6 daddr { ::1/128, fd00:200::/126, fd00:201::/112 } accept
    meta nfproto ipv6 reject with icmpv6 type no-route
  }
}'

# Collect host netns + target user's netns that contain sb-net
NETNS_LIST=("/proc/1/ns/net")
while IFS= read -r ns; do
  [[ -z "$ns" || "$ns" == "/proc/1/ns/net" ]] && continue
  if nsenter --net="$ns" test -e /sys/class/net/sb-net 2>/dev/null; then
    NETNS_LIST+=("$ns")
  fi
done < <(lsns -t net -n -o PATH,UID | awk -v uid="$TARGET_UID" '$2 == uid {print $1}' | sort -u)

if nft list table inet ipv6_toggle >/dev/null 2>&1; then
  for ns in "${NETNS_LIST[@]}"; do
    nsenter --net="$ns" nft delete table inet ipv6_toggle 2>/dev/null || true
  done
  rm -f /run/ipv6-disabled
else
  for ns in "${NETNS_LIST[@]}"; do
    nsenter --net="$ns" nft -f - <<<"$RULE" 2>/dev/null || true
  done
  touch /run/ipv6-disabled
fi
