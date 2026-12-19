set -e

# 0. Check if launched via .desktop shortcut (%k)
if [[ "${1:-}" == file://* ]]; then
  set -- "${1#file://}" "${@:2}"
fi

if [[ "${1:-}" == *.desktop && -f "$1" ]]; then
  desktop_file="$1"
  shift
  get_dprop() {
    sed -rn "s/^$1=(.*)$/\1/p" "$desktop_file" | head -n 1
  }
  target_exe="$(get_dprop 'X-UMU-Actual-Exe')"
  raw_args="$(get_dprop 'X-UMU-Raw-Args')"
  pfx_prop="$(get_dprop 'X-UMU-Prefix-Name')"
  [[ -n "$pfx_prop" ]] && export UMU_PREFIX_NAME="$pfx_prop"
  export UMU_PROTON_TYPE="$(get_dprop 'X-UMU-Proton-Type')"
  export UMU_GPU_SELECT="$(get_dprop 'X-UMU-GPU-Select')"
  export USE_GAMEMODE="$(get_dprop 'X-UMU-Gamemode')"
  export USE_MANGOHUD="$(get_dprop 'X-UMU-Mangohud')"
  export PROTON_ENABLE_WAYLAND="$(get_dprop 'X-UMU-Wayland')"
  export USE_STEAM_INTEGRATION="$(get_dprop 'X-UMU-Steam-Integration')"
  export USE_STEAM_OVERLAY="$(get_dprop 'X-UMU-Steam-Overlay')"
  export USE_STEAM_SANDBOXED="$(get_dprop 'X-UMU-Steam-Sandboxed')"
  export USE_STEAM_PORTS="$(get_dprop 'X-UMU-Steam-Ports')"
  export USE_VPN="$(get_dprop 'X-UMU-VPN')"
  export GAMEID="$(get_dprop 'X-UMU-Game-ID')"
  export USE_SANDBOX="$(get_dprop 'X-UMU-Sandbox')"
  export USE_GAMEPAD="$(get_dprop 'X-UMU-Gamepad')"
  export USE_NETWORK="$(get_dprop 'X-UMU-Network')"
  export UMU_EXTRA_PATHS="$(get_dprop 'X-UMU-Extra-Paths')"
  export USE_BIND_CWD="$(get_dprop 'X-UMU-Bind-CWD')"
  export UMU_X11_MODE="$(get_dprop 'X-UMU-X11')"
  export UMU_X11_DIR="$(get_dprop 'X-UMU-X11-Dir')"
  export UMU_SINGBOX_CONFIG="$(get_dprop 'X-UMU-Singbox-Config')"
  export UMU_PULSE_MODE="$(get_dprop 'X-UMU-Pulse')"
  export UMU_PIPEWIRE_MODE="$(get_dprop 'X-UMU-Pipewire')"
  export UMU_MICROPHONE="$(get_dprop 'X-UMU-Microphone')"
  export UMU_STREAM_AUDIO="$(get_dprop 'X-UMU-Stream-Audio')"
  export UMU_SB_GPU="$(get_dprop 'X-UMU-GPU')"
  export UMU_WEBCAM="$(get_dprop 'X-UMU-Webcam')"
  export UMU_DBUS_MODE="$(get_dprop 'X-UMU-DBus')"
  export UMU_DBUS_ARGS="$(get_dprop 'X-UMU-DBus-Args')"
  export UMU_SHM_MODE="$(get_dprop 'X-UMU-SHM')"
  export UMU_SHM_DIR="$(get_dprop 'X-UMU-SHM-Dir')"
  export UMU_TMP_MODE="$(get_dprop 'X-UMU-Tmp')"
  export UMU_TMP_DIR="$(get_dprop 'X-UMU-Tmp-Dir')"
  export UMU_LANDLOCK="$(get_dprop 'X-UMU-Landlock')"
  export UMU_SECCOMP="$(get_dprop 'X-UMU-Seccomp')"
  export UMU_SECCOMP_X86_64="$(get_dprop 'X-UMU-Seccomp-X86_64')"
  export UMU_SECCOMP_X86_64_ACTION="$(get_dprop 'X-UMU-Seccomp-X86_64-Action')"
  export UMU_SECCOMP_X86_64_NOTIFY="$(get_dprop 'X-UMU-Seccomp-X86_64-Notify')"
  export UMU_SECCOMP_X86_64_CLEAR="$(get_dprop 'X-UMU-Seccomp-X86_64-Clear')"
  export UMU_SECCOMP_X86_64_ALLOW="$(get_dprop 'X-UMU-Seccomp-X86_64-Allow')"
  export UMU_SECCOMP_X86_64_BLOCK="$(get_dprop 'X-UMU-Seccomp-X86_64-Block')"
  export UMU_SECCOMP_X86_64_DENY="$(get_dprop 'X-UMU-Seccomp-X86_64-Deny')"
  export UMU_SECCOMP_X86="$(get_dprop 'X-UMU-Seccomp-X86')"
  export UMU_SECCOMP_X86_ACTION="$(get_dprop 'X-UMU-Seccomp-X86-Action')"
  export UMU_SECCOMP_X86_NOTIFY="$(get_dprop 'X-UMU-Seccomp-X86-Notify')"
  export UMU_SECCOMP_X86_CLEAR="$(get_dprop 'X-UMU-Seccomp-X86-Clear')"
  export UMU_SECCOMP_X86_ALLOW="$(get_dprop 'X-UMU-Seccomp-X86-Allow')"
  export UMU_SECCOMP_X86_BLOCK="$(get_dprop 'X-UMU-Seccomp-X86-Block')"
  export UMU_SECCOMP_X86_DENY="$(get_dprop 'X-UMU-Seccomp-X86-Deny')"
  export UMU_SHARE_PID="$(get_dprop 'X-UMU-Share-Pid')"
  export UMU_PORTALS="$(get_dprop 'X-UMU-Portals')"
  export UMU_FLATPAK_PORTAL="$(get_dprop 'X-UMU-Flatpak-Portal')"
  export UMU_TMPFS="$(get_dprop 'X-UMU-Tmpfs')"
  export UMU_VPNIFY="$(get_dprop 'X-UMU-Vpnify')"
  export UMU_BRIDGES="$(get_dprop 'X-UMU-Bridges')"
  export UMU_BWRAP_ARGS="$(get_dprop 'X-UMU-Bwrap-Args')"
  export UMU_SB_ENV="$(get_dprop 'X-UMU-Env')"

  EXTRA_CLI_ARGS=("$@")
  RAW_ARGS_LIST=()
  if [[ -n "$raw_args" ]]; then
    mapfile -d '' RAW_ARGS_LIST < <(printf '%s\n' "$raw_args" | xargs -n1 printf '%s\0' 2>/dev/null || true)
  fi

  FINAL_ARGS=()
  has_cmd_placeholder=0
  in_env=1
  for a in "${RAW_ARGS_LIST[@]}"; do
    if [[ "$a" == "%command%" ]]; then
      in_env=0
      FINAL_ARGS+=("$target_exe")
      has_cmd_placeholder=1
    elif [[ $in_env -eq 1 && "$a" =~ ^[a-zA-Z_][a-zA-Z0-9_]*= ]]; then
      export "$a"
    else
      in_env=0
      FINAL_ARGS+=("$a")
    fi
  done
  if [[ $has_cmd_placeholder -eq 0 ]]; then
    FINAL_ARGS=("$target_exe" "${FINAL_ARGS[@]}")
  fi
  set -- "${FINAL_ARGS[@]}" "${EXTRA_CLI_ARGS[@]}"
fi

if [ $# -eq 0 ]; then
  echo "ERROR: umu-run-wrapper requires a target executable to run" >&2
  exit 1
fi

# 1. Resolve Prefix Storage Directory
prefix_name="${UMU_PREFIX_NAME:-default}"
PREFIX_DIR="$HOME/.umu/$prefix_name"
ORIG_UID=$(id -u)
RUNTIME_ROOT="${XDG_RUNTIME_DIR:-/run/user/$ORIG_UID}"
MERGED_PFX="$RUNTIME_ROOT/umu-pfx/$prefix_name"
app_id="umu-$prefix_name"

# Ensure we check for an already-running prefix BEFORE spawning a new scope
ORIG_GID=$(id -g)
escaped_pfx="$(%{{{systemdEscapeBin}}} "Aumu-$prefix_name" 2>/dev/null || printf 'Aumu\\x2d%s' "$prefix_name")"
escaped_pfx="${escaped_pfx#A}"
ATTACH_EXISTING=0

MY_CGROUP="/sys/fs/cgroup$(cat /proc/self/cgroup 2>/dev/null | cut -d: -f3)"
MY_SCOPE="$(basename "$MY_CGROUP" 2>/dev/null)"
in_prefix_scope=0
case "$MY_SCOPE" in
  "app-${escaped_pfx}-"*.scope)
    in_prefix_scope=1
    ;;
esac

if [[ $in_prefix_scope -eq 0 ]]; then
  if command -v manage-running-prefix >/dev/null 2>&1; then
    mrp_rc=0
    manage-running-prefix "$prefix_name" || mrp_rc=$?
    case "$mrp_rc" in
      0)
        ;;
      1)
        echo "Launch canceled by user."
        exit 0
        ;;
      2)
        ATTACH_EXISTING=1
        ATTACH_SANDBOXED=1
        ;;
      3)
        ATTACH_EXISTING=1
        ATTACH_SANDBOXED=0
        ;;
      *)
        exit "$mrp_rc"
        ;;
    esac
  fi
  if [[ $ATTACH_EXISTING -eq 0 ]]; then
    exec app2unit -a "$app_id" -d "UMU - $prefix_name" -- "$0" "$@"
  fi
fi

cleanup_all() {
  local exit_code=$?
  trap - EXIT INT TERM

  if [[ -n "${SOCKET_PATH:-}" ]]; then
    pkill -f "rust-bridge.*$SOCKET_PATH" 2>/dev/null || true
    rm -rf "$SOCKET_DIR" 2>/dev/null || true
  fi

  if [[ -n "${MERGED_PFX:-}" ]]; then
    unshare -r umount -l "$MERGED_PFX" 2>/dev/null || umount -l "$MERGED_PFX" 2>/dev/null || true
    rmdir "$MERGED_PFX" 2>/dev/null || true
  fi
  if [[ -n "${PREFIX_DIR:-}" ]]; then
    unshare -r rm -rf "$PREFIX_DIR/.work" 2>/dev/null || rm -rf "$PREFIX_DIR/.work" 2>/dev/null || true
  fi

  if [[ "${UMU_LAUNCHED:-0}" == "1" ]] && command -v scan-umu-for-lnk >/dev/null 2>&1; then
    scan-umu-for-lnk --from-env --prefix "$prefix_name" >/dev/null 2>&1 || true
  fi

  if [[ $exit_code -eq 0 ]]; then
    %{{{pkgs.libnotify}}}/bin/notify-send "Closed" "UMU exited ($prefix_name)"
  else
    %{{{pkgs.libnotify}}}/bin/notify-send -u critical "Closed (Error $exit_code)" "UMU exited with error ($prefix_name)"
  fi
}

if [[ $ATTACH_EXISTING -eq 0 ]]; then
  trap cleanup_all EXIT INT TERM

  # 3. Guard against legacy / polluted prefix folders (only upper, .work, sandbox and logs allowed)
  if [[ -d "$PREFIX_DIR" ]]; then
    unexpected_items=$(find "$PREFIX_DIR" -mindepth 1 -maxdepth 1 ! -name "upper" ! -name ".work" ! -name "sandbox" ! -name "logs" ! -name ".*" 2>/dev/null)
    if [[ -n "$unexpected_items" ]]; then
      %{{{pkgs.libnotify}}}/bin/notify-send -u critical "UMU Prefix Error" "Directory '$PREFIX_DIR' contains non-overlay files! Overlay prefix must only contain 'upper', '.work', 'sandbox' and 'logs'."
      echo "ERROR: Prefix '$PREFIX_DIR' is not a valid overlay prefix directory!" >&2
      echo "Found non-overlay files:" >&2
      echo "$unexpected_items" >&2
      echo "Please migrate or remove legacy prefix contents." >&2
      exit 1
    fi
  fi
  mkdir -p "$PREFIX_DIR/upper" "$PREFIX_DIR/.work" "$PREFIX_DIR/sandbox"
fi

%{{{pkgs.libnotify}}}/bin/notify-send "Starting UMU" "Launching $prefix_name"

# 4. Resolve Proton version dynamically
ORIG_UID=$(id -u)
SECURE_MOUNT="/run/umu/$ORIG_UID"
MOUNT_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/umu"

if [[ -z "$(printenv PROTONPATH)" ]]; then
  case "$UMU_PROTON_TYPE" in
    %{{{protonCaseBranches}}}
    *)
      export PROTONPATH="$SECURE_MOUNT/proton/%{{{defaultProtonCode}}}"
      ;;
  esac
fi

if [[ $ATTACH_EXISTING -eq 0 ]]; then
  # 5. Ensure runtime EROFS is freshly mounted via hardened systemd service
  if ! systemctl restart "umu-mount@$ORIG_UID.service" || ! mountpoint -q "$SECURE_MOUNT"; then
    %{{{pkgs.libnotify}}}/bin/notify-send "Closed" "UMU runtime mount failed."
    exit 1
  fi

  # Ensure mount target directory exists on host as a regular directory (NOT a symlink)
  if [[ -L "$MOUNT_DIR" ]]; then
    rm -f "$MOUNT_DIR"
  fi
  mkdir -p "$MOUNT_DIR"

  # 6. Resolve Base Prefix (lowerdir from umu-runtime)
  PROTON_NAME=$(basename "$PROTONPATH")
  BASE_PFX="$SECURE_MOUNT/base_prefixes/$PROTON_NAME"
  if [[ ! -d "$BASE_PFX" ]]; then
    BASE_PFX="$SECURE_MOUNT/proton/$PROTON_NAME/files/share/default_pfx"
    [[ -d "$BASE_PFX" ]] || BASE_PFX="$SECURE_MOUNT/proton/$PROTON_NAME/dist/share/default_pfx"
  fi

  # 7. Migrate/Rebase Upper Layer if Proton Version Changed
  CURRENT_PROTON_VER=$(cat "$BASE_PFX/version" 2>/dev/null || cat "$SECURE_MOUNT/proton/$PROTON_NAME/version" 2>/dev/null || echo "unknown")
  LAST_PROTON_VER=$(cat "$PREFIX_DIR/upper/.last_proton" 2>/dev/null || echo "")
  LAST_PROTON_PATH=$(cat "$PREFIX_DIR/upper/.last_proton_path" 2>/dev/null || echo "")

  if [[ -n "$LAST_PROTON_VER" && "$LAST_PROTON_VER" != "$CURRENT_PROTON_VER" ]]; then
    echo "Proton version change detected ($LAST_PROTON_VER -> $CURRENT_PROTON_VER). Running delta rebase..."
    OLD_PROTON_NAME=$(basename "$LAST_PROTON_PATH")
    OLD_BASE="$SECURE_MOUNT/base_prefixes/$OLD_PROTON_NAME"
    [[ -d "$OLD_BASE" ]] || OLD_BASE="$SECURE_MOUNT/proton/$OLD_PROTON_NAME/files/share/default_pfx"
    [[ -d "$OLD_BASE" ]] || OLD_BASE="$SECURE_MOUNT/proton/$OLD_PROTON_NAME/dist/share/default_pfx"

    umu-rebase-pfx \
      --old-base "$OLD_BASE" \
      --new-base "$BASE_PFX" \
      --upper "$PREFIX_DIR/upper" \
      --home "$HOME"
  elif [[ ! -f "$PREFIX_DIR/upper/config_info" || ! -f "$PREFIX_DIR/upper/.update-timestamp" ]]; then
    umu-rebase-pfx \
      --new-base "$BASE_PFX" \
      --upper "$PREFIX_DIR/upper" \
      --home "$HOME"
  fi

  # Ensure config_info matches runtime PROTONPATH so Proton never detects false version changes
  if [[ -f "$PREFIX_DIR/upper/config_info" ]]; then
    sed -i "s|$HOME/.local/share/umu/proton|$SECURE_MOUNT/proton|g" "$PREFIX_DIR/upper/config_info"
    sed -i "s|@UMU_USER_HOME@/.local/share/umu/proton|$SECURE_MOUNT/proton|g" "$PREFIX_DIR/upper/config_info"
  fi

  echo "$CURRENT_PROTON_VER" > "$PREFIX_DIR/upper/.last_proton"
  echo "$PROTONPATH" > "$PREFIX_DIR/upper/.last_proton_path"

  # 8. Clean and recreate empty .work directory
  unshare -r rm -rf "$PREFIX_DIR/.work" 2>/dev/null || rm -rf "$PREFIX_DIR/.work" 2>/dev/null || true
  mkdir -p "$PREFIX_DIR/.work"

  # 9. Setup runtime merged mountpoint in RAM
  mkdir -p "$MERGED_PFX"
fi

# 10. Hardware and GPU settings
if [[ "$USE_STEAM_INTEGRATION" == "1" ]]; then
  export WINEDLLOVERRIDES="steamclient64,SteamFix64,steam_api64,OnlineFix64,SteamOverlay64=n,b;$WINEDLLOVERRIDES"
else
  export WINEDLLOVERRIDES="steamclient,steamclient64=d;$WINEDLLOVERRIDES"
fi

unset ALSOFT_DRIVERS
export PROTON_DISCORD_BRIDGE=1
export WINEDLLOVERRIDES="msvcp140_2,dwmapi,voices38,dxgi,winhttp,winmm,version=n,b;$WINEDLLOVERRIDES"
export UMU_RUNTIME_UPDATE=0
export PROTON_ENABLE_WAYLAND=${PROTON_ENABLE_WAYLAND:-1}
export USE_STEAM_SANDBOXED=${USE_STEAM_SANDBOXED:-1}
cd "$(dirname "$1")" &> /dev/null || true

get_pci_id() {
  %{{{pkgs.pciutils}}}/bin/lspci -nn | grep -E "VGA compatible controller|3D controller|Display controller" | grep -i -E "$1" | grep -o -E "\[[0-9a-fA-F]{4}:[0-9a-fA-F]{4}\]" | head -n 1 | tr -d '[]'
}

case "$UMU_GPU_SELECT" in
  "AMD")
    pci_id=$(get_pci_id "AMD|Advanced Micro Devices|ATI")
    if [[ -n "$pci_id" ]]; then
      export DRI_PRIME="$pci_id!"
      export MESA_VK_DEVICE_SELECT="$pci_id!"
    fi
  ;;
  "Intel")
    pci_id=$(get_pci_id "Intel")
    if [[ -n "$pci_id" ]]; then
      export DRI_PRIME="$pci_id!"
      export MESA_VK_DEVICE_SELECT="$pci_id!"
    fi
  ;;
  "Nvidia")
    export __NV_PRIME_RENDER_OFFLOAD=1
    export __GLX_VENDOR_LIBRARY_NAME=nvidia
    export __VK_LAYER_NV_optimus=NVIDIA_only
    pci_id=$(get_pci_id "NVIDIA")
    if [[ -n "$pci_id" ]]; then
      export DRI_PRIME="$pci_id!"
      export MESA_VK_DEVICE_SELECT="$pci_id!"
    fi
  ;;
esac

CMD=()
if [[ "$USE_GAMEMODE" != "0" ]]; then
  CMD+=(%{{{pkgs.gamemode}}}/bin/gamemoderun)
fi
if [[ "$USE_MANGOHUD" != "0" ]]; then
  CMD+=(%{{{pkgs.mangohud}}}/bin/mangohud)
fi
CMD+=(%{{{umu}}}/bin/umu-run "$@")

STEAM_OVERLAY_ENV=()
if [[ "$USE_STEAM_OVERLAY" == "1" ]]; then
  STEAM_OVERLAY_ENV+=(
    SteamGameId=480
    ENABLE_VK_LAYER_VALVE_steam_overlay_1=1
    LD_PRELOAD="$HOME/.steam/bin32/gameoverlayrenderer.so:$HOME/.steam/bin64/gameoverlayrenderer.so"
    LD_LIBRARY_PATH="${LD_LIBRARY_PATH:+${LD_LIBRARY_PATH}:}%{{{pkgs.libGL}}}/lib:%{{{pkgs.pkgsi686Linux.libGL}}}/lib"
  )
fi

# 11. Prepare execution arguments and subsystem flags
GAMEPAD_ARGS=()
if [[ "${USE_GAMEPAD:-0}" != "0" ]]; then
  GAMEPAD_ARGS+=(--gamepad)
fi

NET_MODE="sandboxed"
SINGBOX_CFG_ARGS=()
if [[ "$USE_NETWORK" == "off" ]]; then
  NET_MODE="off"
elif [[ "$USE_NETWORK" == "passthrough" ]]; then
  NET_MODE="passthrough"
elif [[ "$USE_NETWORK" == "singbox" || "$USE_VPN" == "1" ]]; then
  NET_MODE="singbox"
fi
if [[ "$NET_MODE" == "singbox" && -n "${UMU_SINGBOX_CONFIG:-}" ]]; then
  if [[ "$UMU_SINGBOX_CONFIG" == \{* ]]; then
    SINGBOX_CFG_ARGS+=(--singbox-json "$UMU_SINGBOX_CONFIG")
  else
    SINGBOX_CFG_ARGS+=(--singbox-config "$UMU_SINGBOX_CONFIG")
  fi
fi

STEAM_BINDS=()
STEAM_BRIDGE=()
STEAM_TMP_SHM=()
STEAM_UNSANDBOXED_WRAP=()
USE_STEAM_ANY=0
if [[ "${USE_STEAM_INTEGRATION:-0}" == "1" || "${USE_STEAM_OVERLAY:-0}" == "1" ]]; then
  USE_STEAM_ANY=1
fi
if [[ "${USE_STEAM_PORTS:-0}" == "1" || "$USE_STEAM_ANY" == "1" ]]; then
  REAL_STEAM="$(readlink -f "$HOME/.steam" 2>/dev/null || echo "")"
  REAL_STEAM_SHARE="$(readlink -f "$HOME/.local/share/Steam" 2>/dev/null || echo "")"
  REAL_VULKAN_LAYERS="$(readlink -f "$HOME/.local/share/vulkan/implicit_layer.d" 2>/dev/null || echo "")"
  REAL_STEAM_PIPE="$(readlink -f "$HOME/.steam/steam.pipe" 2>/dev/null || echo "")"

  # Bind Steam data directory (RW so logs/gameoverlayrenderer.log can be written)
  if [[ -n "$REAL_STEAM_SHARE" && -d "$REAL_STEAM_SHARE" ]]; then
    STEAM_BINDS+=(--rw "$REAL_STEAM_SHARE:$REAL_STEAM_SHARE")
    if [[ "$REAL_STEAM_SHARE" != "$HOME/.local/share/Steam" ]]; then
      STEAM_BINDS+=(--rw "$REAL_STEAM_SHARE:$HOME/.local/share/Steam")
    fi
  fi

  # Bind only sdk/bin dirs and files from ~/.steam instead of entire directory
  if [[ -n "$REAL_STEAM" && -d "$REAL_STEAM" ]]; then
    for item in bin bin32 bin64 sdk32 sdk64 root steam registry.vdf steam.pid steam.token exportedsettings.json; do
      if [[ -e "$REAL_STEAM/$item" ]]; then
        STEAM_BINDS+=(--ro "$REAL_STEAM/$item:$HOME/.steam/$item")
        if [[ "$REAL_STEAM" != "$HOME/.steam" ]]; then
          STEAM_BINDS+=(--ro "$REAL_STEAM/$item:$REAL_STEAM/$item")
        fi
      fi
    done
  fi

  if [[ -n "$REAL_VULKAN_LAYERS" && -d "$REAL_VULKAN_LAYERS" ]]; then
    STEAM_BINDS+=(--ro "$REAL_VULKAN_LAYERS:$REAL_VULKAN_LAYERS")
    if [[ "$REAL_VULKAN_LAYERS" != "$HOME/.local/share/vulkan/implicit_layer.d" ]]; then
      STEAM_BINDS+=(--ro "$REAL_VULKAN_LAYERS:$HOME/.local/share/vulkan/implicit_layer.d")
    fi
  fi

  if [[ -n "$REAL_STEAM_PIPE" && -e "$REAL_STEAM_PIPE" ]]; then
    STEAM_BINDS+=(--rw "$REAL_STEAM_PIPE:$HOME/.steam/steam.pipe")
    if [[ "$REAL_STEAM_PIPE" != "$HOME/.steam/steam.pipe" ]]; then
      STEAM_BINDS+=(--rw "$REAL_STEAM_PIPE:$REAL_STEAM_PIPE")
    fi
  fi

  STEAM_BRIDGE+=(--bridge "from:127.0.0.1:57343,27060")
  if [[ "$USE_STEAM_ANY" == "1" ]]; then
    if [[ "$USE_STEAM_SANDBOXED" == "1" ]]; then
      STEAM_RT="$RUNTIME_ROOT/.nixpak/com.valvesoftware.Steam/runtime"
      steam_scope_active=0
      if systemctl --user list-units --state=running --plain --no-legend '*com.valvesoftware.Steam*' 2>/dev/null | grep -q .; then
        steam_scope_active=1
      fi
      steam_ready=1
      if [[ $steam_scope_active -eq 0 || ! -S "$STEAM_RT/ipc.sock" || ! -e "$STEAM_RT/shm/u${ORIG_UID}-ValveIPCSharedObj-Steam" ]]; then
        steam_ready=0
      fi
      if [[ "${USE_STEAM_OVERLAY:-0}" == "1" && ! -S "$STEAM_RT/tmp/.X11-unix/X0" ]]; then
        steam_ready=0
      fi
      if [[ $steam_ready -eq 0 ]]; then
        %{{{pkgs.libnotify}}}/bin/notify-send -u critical "Steam Not Running" "Sandboxed Steam must be running for Steam integration/overlay."
        echo "ERROR: Sandboxed Steam is not running ($STEAM_RT); launch Steam first or disable Steam sandbox bridging." >&2
        exit 1
      fi

      if [[ "${USE_SANDBOX:-0}" != "0" ]]; then
        STEAM_TMP_SHM+=(--share-pid --no-landlock --shm-dir "$STEAM_RT/shm")
        if [[ "${USE_STEAM_OVERLAY:-0}" == "1" ]]; then
          STEAM_TMP_SHM+=(--tmp-dir "$STEAM_RT/tmp" --x11-dir "$STEAM_RT/tmp/.X11-unix")
        fi
      else
        STEAM_UNSANDBOXED_WRAP=(
          %{{{bwrapBin}}}
          --dev-bind / /
          --bind /proc /proc
          --unshare-user
          --uid "$ORIG_UID"
          --gid "$ORIG_GID"
          --bind "$STEAM_RT/shm" /dev/shm
        )
        if [[ "${USE_STEAM_OVERLAY:-0}" == "1" ]]; then
          STEAM_UNSANDBOXED_WRAP+=(
            --bind "$STEAM_RT/tmp" /tmp
            --ro-bind "$STEAM_RT/tmp/.X11-unix" /tmp/.X11-unix
            --setenv DISPLAY :0
          )
        elif [[ "$PROTON_ENABLE_WAYLAND" == "1" ]]; then
          STEAM_UNSANDBOXED_WRAP+=(--unsetenv DISPLAY)
        fi
      fi
    else
      STEAM_TMP_SHM+=(--share-pid --no-landlock --shm passthrough)
      if [[ "${USE_STEAM_OVERLAY:-0}" == "1" ]]; then
        STEAM_TMP_SHM+=(--tmp passthrough --x11 passthrough)
      fi
    fi
  fi
fi

VR_BINDS=()
XDG_CONF="${XDG_CONFIG_HOME:-$HOME/.config}"
[[ -d "$XDG_CONF/openvr" ]] && VR_BINDS+=(--ro "$XDG_CONF/openvr:$XDG_CONF/openvr")
[[ -d "$XDG_CONF/openxr" ]] && VR_BINDS+=(--ro "$XDG_CONF/openxr:$XDG_CONF/openxr")
[[ -d "$RUNTIME_ROOT/wivrn" ]] && VR_BINDS+=(--ro "$RUNTIME_ROOT/wivrn:$RUNTIME_ROOT/wivrn")
[[ -d "/etc/xdg/openxr" ]] && VR_BINDS+=(--ro "/etc/xdg/openxr:/etc/xdg/openxr")

EXTRA_PATHS_ARGS=()
if [[ -n "$UMU_EXTRA_PATHS" ]]; then
  raw_paths=()
  mapfile -d '' raw_paths < <(printf '%s\n' "$UMU_EXTRA_PATHS" | xargs -n1 printf '%s\0' 2>/dev/null || true)
  idx=0
  while [[ $idx -lt ${#raw_paths[@]} ]]; do
    mode="${raw_paths[$idx]}"
    if [[ "$mode" == "--rw" || "$mode" == "--ro" || "$mode" == "--dev" ]]; then
      if [[ $((idx + 1)) -lt ${#raw_paths[@]} ]]; then
        EXTRA_PATHS_ARGS+=("$mode" "${raw_paths[$((idx + 1))]}")
        idx=$((idx + 2))
        continue
      fi
    fi
    idx=$((idx + 1))
  done
fi

DISPLAY_ARGS=()
if [[ "$PROTON_ENABLE_WAYLAND" == "1" ]]; then
  DISPLAY_ARGS+=(--wayland passthrough)
  if [[ "${USE_STEAM_OVERLAY:-0}" != "1" ]]; then
    DISPLAY_ARGS+=(--no-x11)
  fi
else
  DISPLAY_ARGS+=(--no-wayland)
  if [[ -n "${UMU_X11_DIR:-}" ]]; then
    DISPLAY_ARGS+=(--x11-dir "$UMU_X11_DIR")
  elif [[ "${UMU_X11_MODE:-passthrough}" == "dir" ]]; then
    DISPLAY_ARGS+=(--x11 off)
  else
    DISPLAY_ARGS+=(--x11 "${UMU_X11_MODE:-passthrough}")
  fi
fi

EXTRA_SB_ARGS=()
[[ -n "${UMU_PULSE_MODE:-}" ]] && EXTRA_SB_ARGS+=(--pulse "$UMU_PULSE_MODE")
[[ -n "${UMU_PIPEWIRE_MODE:-}" ]] && EXTRA_SB_ARGS+=(--pipewire "$UMU_PIPEWIRE_MODE")
[[ -n "${UMU_MICROPHONE:-}" ]] && EXTRA_SB_ARGS+=(--microphone "$UMU_MICROPHONE")
[[ -n "${UMU_STREAM_AUDIO:-}" ]] && EXTRA_SB_ARGS+=(--stream-audio "$UMU_STREAM_AUDIO")
if [[ "${UMU_SB_GPU:-1}" == "0" ]]; then
  EXTRA_SB_ARGS+=(--no-gpu)
else
  EXTRA_SB_ARGS+=(--gpu)
fi
if [[ -n "${UMU_WEBCAM:-}" && "${UMU_WEBCAM}" != "off" && "${UMU_WEBCAM}" != "0" ]]; then
  if [[ "${UMU_WEBCAM}" == "portal" || "${UMU_WEBCAM}" == "auto" ]]; then
    EXTRA_SB_ARGS+=(--webcam "$UMU_WEBCAM")
  else
    EXTRA_SB_ARGS+=(--webcam off)
    IFS=',' read -ra CAM_NODES <<< "$UMU_WEBCAM"
    for node in "${CAM_NODES[@]}"; do
      node="$(echo "$node" | tr -d ' ')"
      [[ -n "$node" ]] && EXTRA_SB_ARGS+=(--dev "/dev/video$node")
    done
  fi
else
  EXTRA_SB_ARGS+=(--webcam off)
fi
[[ -n "${UMU_DBUS_MODE:-}" ]] && EXTRA_SB_ARGS+=(--dbus "$UMU_DBUS_MODE")
if [[ -n "${UMU_SHM_DIR:-}" ]]; then
  EXTRA_SB_ARGS+=(--shm-dir "$UMU_SHM_DIR")
elif [[ -n "${UMU_SHM_MODE:-}" && "${UMU_SHM_MODE}" != "dir" ]]; then
  EXTRA_SB_ARGS+=(--shm "$UMU_SHM_MODE")
fi
if [[ -n "${UMU_TMP_DIR:-}" ]]; then
  EXTRA_SB_ARGS+=(--tmp-dir "$UMU_TMP_DIR")
elif [[ -n "${UMU_TMP_MODE:-}" && "${UMU_TMP_MODE}" != "dir" ]]; then
  EXTRA_SB_ARGS+=(--tmp "$UMU_TMP_MODE")
fi
if [[ "${UMU_LANDLOCK:-0}" == "1" ]]; then
  EXTRA_SB_ARGS+=(--landlock)
else
  EXTRA_SB_ARGS+=(--no-landlock)
fi
SECCOMP_SB_ARGS=()
if [[ "${UMU_SECCOMP:-1}" == "0" ]]; then
  SECCOMP_SB_ARGS+=(--no-seccomp)
else
  SECCOMP_SB_ARGS+=(--seccomp)
  for arch_pair in "x86_64:X86_64" "x86:X86"; do
    arch="${arch_pair%%:*}"
    ARCH_UP="${arch_pair##*:}"
    ev_en="UMU_SECCOMP_${ARCH_UP}"
    ev_act="UMU_SECCOMP_${ARCH_UP}_ACTION"
    ev_not="UMU_SECCOMP_${ARCH_UP}_NOTIFY"
    ev_clr="UMU_SECCOMP_${ARCH_UP}_CLEAR"
    ev_alw="UMU_SECCOMP_${ARCH_UP}_ALLOW"
    ev_blk="UMU_SECCOMP_${ARCH_UP}_BLOCK"
    ev_dny="UMU_SECCOMP_${ARCH_UP}_DENY"

    SECCOMP_SB_ARGS+=(--seccomp-arch "$arch")
    if [[ "${!ev_en:-1}" == "0" ]]; then
      SECCOMP_SB_ARGS+=(--no-seccomp)
    else
      SECCOMP_SB_ARGS+=(--seccomp)
    fi
    [[ -n "${!ev_act:-}" ]] && SECCOMP_SB_ARGS+=(--seccomp-action "${!ev_act}")
    [[ -n "${!ev_not:-}" ]] && SECCOMP_SB_ARGS+=(--seccomp-notify "${!ev_not}")
    [[ "${!ev_clr:-0}" == "1" ]] && SECCOMP_SB_ARGS+=(--seccomp-clear)
    [[ -n "${!ev_alw:-}" ]] && SECCOMP_SB_ARGS+=(--seccomp-allow "${!ev_alw}")
    [[ -n "${!ev_blk:-}" ]] && SECCOMP_SB_ARGS+=(--seccomp-block "${!ev_blk}")
    if [[ -n "${!ev_dny:-}" ]]; then
      IFS=';' read -ra DENY_ENTRIES <<< "${!ev_dny}"
      for entry in "${DENY_ENTRIES[@]}"; do
        [[ -n "$entry" ]] && SECCOMP_SB_ARGS+=(--seccomp-deny "$entry")
      done
    fi
  done
  SECCOMP_SB_ARGS+=(--seccomp-arch all)
fi
EXTRA_SB_ARGS+=("${SECCOMP_SB_ARGS[@]}")
[[ "${UMU_SHARE_PID:-0}" == "1" ]] && EXTRA_SB_ARGS+=(--share-pid)
[[ "${UMU_PORTALS:-1}" == "0" ]] && EXTRA_SB_ARGS+=(--no-portals)
if [[ "${UMU_FLATPAK_PORTAL:-1}" == "0" ]]; then
  EXTRA_SB_ARGS+=(--no-flatpak-portal)
else
  EXTRA_SB_ARGS+=(--flatpak-portal)
fi
[[ "${UMU_TMPFS:-0}" == "1" ]] && EXTRA_SB_ARGS+=(--tmpfs)
[[ "${UMU_VPNIFY:-0}" == "1" ]] && EXTRA_SB_ARGS+=(--vpnify)
if [[ -n "${UMU_BRIDGES:-}" ]]; then
  for br in $UMU_BRIDGES; do
    EXTRA_SB_ARGS+=(--bridge "$br")
  done
fi
if [[ -n "${UMU_DBUS_ARGS:-}" ]]; then
  for da in $UMU_DBUS_ARGS; do
    EXTRA_SB_ARGS+=(--dbus-arg "$da")
  done
fi
if [[ -n "${UMU_BWRAP_ARGS:-}" ]]; then
  for ba in $UMU_BWRAP_ARGS; do
    EXTRA_SB_ARGS+=(--bwrap-arg "$ba")
  done
fi
if [[ -n "${UMU_SB_ENV:-}" ]]; then
  for ev in $UMU_SB_ENV; do
    EXTRA_SB_ARGS+=(--env "$ev")
  done
fi

# 12. Execution configuration
if [[ $ATTACH_EXISTING -eq 1 ]]; then
  if [[ "${ATTACH_SANDBOXED:-0}" -eq 1 ]]; then
    ATTACH_ENV_ARGS=()
    if [[ -n "${UMU_SB_ENV:-}" ]]; then
      for ev in $UMU_SB_ENV; do
        ATTACH_ENV_ARGS+=(--env "$ev")
      done
    fi
    exec sb-run --id "umu-$prefix_name" --gui "${SECCOMP_SB_ARGS[@]}" "${ATTACH_ENV_ARGS[@]}" -- env WINEPREFIX="$MERGED_PFX" "${STEAM_OVERLAY_ENV[@]}" "${CMD[@]}"
  fi

  NS_PID=""
  NS_NEED_UNSHARE=0
  while read -r unit _; do
    case "$unit" in
      "app-${escaped_pfx}-"*.scope)
        cg="$(systemctl --user show -p ControlGroup --value "$unit" 2>/dev/null || true)"
        [[ -n "$cg" && -r "/sys/fs/cgroup$cg/cgroup.procs" ]] || continue
        for pid in $(cat "/sys/fs/cgroup$cg/cgroup.procs" 2>/dev/null); do
          if grep -qF " $MERGED_PFX " "/proc/$pid/mountinfo" 2>/dev/null; then
            ns_uid="$(awk 'NR==1{print $1}' "/proc/$pid/uid_map" 2>/dev/null || echo "")"
            if [[ "$ns_uid" == "$ORIG_UID" ]]; then
              NS_PID="$pid"
              NS_NEED_UNSHARE=0
              break 2
            elif [[ -z "$NS_PID" ]]; then
              NS_PID="$pid"
              NS_NEED_UNSHARE=1
            fi
          fi
        done
        ;;
    esac
  done < <(systemctl --user list-units --type=scope --state=active,activating --plain --no-legend 2>/dev/null)

  if [[ -z "$NS_PID" ]]; then
    %{{{pkgs.libnotify}}}/bin/notify-send -u critical "UMU Attach Failed" "Could not find active overlay mount for prefix '$prefix_name'."
    echo "ERROR: Could not find active overlay mount for prefix '$prefix_name'." >&2
    exit 1
  fi

  if [[ $NS_NEED_UNSHARE -eq 1 ]]; then
    %{{{setsidBin}}} -f %{{{nsenterBin}}} -t "$NS_PID" -U -m --preserve-credentials -- \
      unshare --user --map-user="$ORIG_UID" --map-group="$ORIG_GID" -- \
      env WINEPREFIX="$MERGED_PFX" "${STEAM_OVERLAY_ENV[@]}" "${CMD[@]}" </dev/null >/dev/null 2>&1
  else
    %{{{setsidBin}}} -f %{{{nsenterBin}}} -t "$NS_PID" -U -m --preserve-credentials -- \
      env WINEPREFIX="$MERGED_PFX" "${STEAM_OVERLAY_ENV[@]}" "${CMD[@]}" </dev/null >/dev/null 2>&1
  fi
  exit 0
fi

if [[ "${USE_SANDBOX:-0}" != "0" ]]; then
  mkdir -p "$PREFIX_DIR/sandbox"
  OVERLAY_EXEC_CMD=(
    sb-run
    --fhs-env %{{{umuFhsSpec}}}
    --uid "$ORIG_UID"
    --gid "$ORIG_GID"
    --id "umu-$prefix_name"
    --dir "$PREFIX_DIR/sandbox"
    --rw "$MERGED_PFX"
    --rw "$SECURE_MOUNT"
    --rw "$SECURE_MOUNT:$MOUNT_DIR"
    "${DISPLAY_ARGS[@]}"
    "${GAMEPAD_ARGS[@]}"
    --net "$NET_MODE"
    "${SINGBOX_CFG_ARGS[@]}"
    "${EXTRA_SB_ARGS[@]}"
    "${STEAM_BINDS[@]}"
    "${STEAM_BRIDGE[@]}"
    "${STEAM_TMP_SHM[@]}"
    "${VR_BINDS[@]}"
    "${EXTRA_PATHS_ARGS[@]}"
    -- env WINEPREFIX="$MERGED_PFX" "${STEAM_OVERLAY_ENV[@]}" "${CMD[@]}"
  )
else
  if [[ ${#STEAM_UNSANDBOXED_WRAP[@]} -gt 0 ]]; then
    OVERLAY_EXEC_CMD=(
      "${STEAM_UNSANDBOXED_WRAP[@]}"
      env WINEPREFIX="$MERGED_PFX" "${STEAM_OVERLAY_ENV[@]}" "${CMD[@]}"
    )
  else
    OVERLAY_EXEC_CMD=(
      unshare --user --map-user="$ORIG_UID" --map-group="$ORIG_GID" env WINEPREFIX="$MERGED_PFX" "${STEAM_OVERLAY_ENV[@]}" "${CMD[@]}"
    )
  fi
fi

if command -v scan-umu-for-lnk >/dev/null 2>&1; then
  scan-umu-for-lnk --save-prefix-settings --prefix "$prefix_name" >/dev/null 2>&1 || true
fi
UMU_LAUNCHED=1

run_overlay_app() {
  unshare -r -m bash -c '
    mount --bind "$1" "$2" || exit 1
    mount -t overlay overlay -o "lowerdir=$3,upperdir=$4,workdir=$5" "$6" || exit 1
    shift 6
    exec "${@:3}"
  ' _ "$SECURE_MOUNT" "$MOUNT_DIR" "$BASE_PFX" "$PREFIX_DIR/upper" "$PREFIX_DIR/.work" "$MERGED_PFX" "$ORIG_UID" "$ORIG_GID" "${OVERLAY_EXEC_CMD[@]}"
}

if [[ "$USE_VPN" == "1" ]]; then
   export _VPN_LD_PRELOAD="$LD_PRELOAD"
   export _VPN_LD_LIBRARY_PATH="$LD_LIBRARY_PATH"

   vpnify sh -c '
     export LD_PRELOAD="$_VPN_LD_PRELOAD"
     export LD_LIBRARY_PATH="$_VPN_LD_LIBRARY_PATH"
     "$0"
   ' run_overlay_app
else
  run_overlay_app
fi
