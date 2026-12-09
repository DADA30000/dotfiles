GIT_CREDENTIALS="${XDG_CONFIG_HOME:-$HOME/.config}/git/credentials"
if [[ -f "$GIT_CREDENTIALS" ]]; then
  GH_TOKEN=$(grep -oP 'https://[^:]+:\K[^@]+(?=@github\.com)' "$GIT_CREDENTIALS" | head -1)
  if [[ -n "$GH_TOKEN" ]]; then
    if [[ -n "${NIX_CONFIG:-}" ]]; then
      export NIX_CONFIG="${NIX_CONFIG}
extra-access-tokens = github.com=$GH_TOKEN"
    else
      export NIX_CONFIG="extra-access-tokens = github.com=$GH_TOKEN"
    fi
  fi
fi

STATE_FILE="$HOME/.cache/update-state"
NIXOS_DIR="/etc/nixos"
U_HELPER="%{{{uLogHelper}}}"

# Output monitor selection for debug mode: pipe nix build stderr into rom if available
USE_ROM_DEBUG=0
if command -v rom &>/dev/null; then
  USE_ROM_DEBUG=1
fi

# Default arguments passed to underlying commands
NH_ARGS=(--diff=full --keep-going)
NIX_ARGS=()

U_SESSION_DIR=""
U_PROMPTED=0
U_MONITOR_ACTIVE=0
U_INTERRUPTED=0

init_log_session() {
  if [[ -n "$U_SESSION_DIR" ]]; then
    return
  fi
  U_SESSION_DIR="$(mktemp -d "${TMPDIR:-/tmp}/u-session.XXXXXX")"
}

finalize_hash_replacements() {
  if [[ "$U_PROMPTED" -eq 1 || -z "$U_SESSION_DIR" ]]; then
    return 0
  fi
  U_PROMPTED=1
  trap - INT
  if [[ -s "$U_SESSION_DIR/findings.jsonl" ]]; then
    "$U_HELPER" prompt "$U_SESSION_DIR/findings.jsonl" "$NIXOS_DIR" || true
  fi
}

cleanup_u_session() {
  local exit_rc=$?
  finalize_hash_replacements
  if [[ -n "$U_SESSION_DIR" && -d "$U_SESSION_DIR" ]]; then
    rm -rf "$U_SESSION_DIR"
  fi
  return "$exit_rc"
}

on_u_int() {
  U_INTERRUPTED=1
  if ((U_MONITOR_ACTIVE == 0)); then
    exit 130
  fi
}

run_monitored() {
  init_log_session
  local stdout_file=""
  local rom_log=""
  while [[ $# -gt 0 ]]; do
    case "$1" in
    --stdout-file)
      stdout_file="$2"
      shift 2
      ;;
    --rom-log)
      rom_log="$2"
      shift 2
      ;;
    --)
      shift
      break
      ;;
    *)
      break
      ;;
    esac
  done
  local helper_args=("$U_HELPER" run --findings "$U_SESSION_DIR/findings.jsonl")
  if [[ -n "$stdout_file" ]]; then
    helper_args+=(--stdout-file "$stdout_file")
  fi
  if [[ -n "$rom_log" ]]; then
    helper_args+=(--rom-log "$rom_log")
  fi
  helper_args+=(-- "$@")

  local rc=0
  U_MONITOR_ACTIVE=1
  "${helper_args[@]}" || rc=$?
  U_MONITOR_ACTIVE=0
  if ((U_INTERRUPTED == 1 && rc == 0)); then
    rc=130
  fi
  return "$rc"
}

run_monitored_nh() {
  init_log_session
  local rom_log="${NH_ROM_LOG:-$U_SESSION_DIR/rom.jsonl}"
  local rc=0
  NH_ROM_LOG="$rom_log" run_monitored --rom-log "$rom_log" -- nh "$@" || rc=$?
  return "$rc"
}

trap cleanup_u_session EXIT
trap on_u_int INT

get_target_host() {
  if [[ -n "$TARGET_HOST" ]]; then
    echo "$TARGET_HOST"
    return
  fi
  local host
  host="$(hostname 2>/dev/null || uname -n)"
  if nix eval "$NIXOS_DIR#nixosConfigurations.${host}" --apply "x: true" >/dev/null 2>&1; then
    echo "$host"
  else
    echo "nixos"
  fi
}

run_action() {
  local action="$1"
  shift

  local HOST
  HOST="$(get_target_host)"

  local EVAL_ARGS=()
  local NH_PASSTHROUGH=()

  # Route arguments between eval and nh
  while [[ $# -gt 0 ]]; do
    case "$1" in
    -H | --hostname)
      HOST="$2"
      shift 2
      ;;
    --hostname=*)
      HOST="${1#*=}"
      shift
      ;;
    # Flags specific to nh or build actions
    -n | -a | --ask | --diff | --diff=* | -e | --elevation-strategy | -e=* | --elevation-strategy=*)
      NH_PASSTHROUGH+=("$1")
      shift
      ;;
    --dry | --dry-run)
      NH_PASSTHROUGH+=("--dry")
      shift
      ;;
    --no-validate | --show-activation-logs | --install-bootloader | -R | --bypass-root-check | --no-rom | --no-nom)
      NH_PASSTHROUGH+=("$1")
      shift
      ;;
    -o | --out-link | --profile)
      NH_PASSTHROUGH+=("$1" "$2")
      shift 2
      ;;
    --out-link=* | --profile=*)
      NH_PASSTHROUGH+=("$1")
      shift
      ;;
    *)
      EVAL_ARGS+=("$1")
      NH_PASSTHROUGH+=("$1")
      shift
      ;;
    esac
  done

  # ----------------------------------------------------------------------------
  # Stage 1: Explicit evaluation stage (times eval & warms the Nix flake cache)
  # ----------------------------------------------------------------------------
  echo -e "\e[1;34m==>\e[0m \e[1m[1/2] Evaluating NixOS configuration for '$HOST'...\e[0m" >&2
  local EVAL_START EVAL_END EVAL_MS EVAL_TIME
  EVAL_START=$(date +%s%N)

  if [[ "$action" == "debug" ]]; then
    EVAL_ARGS+=("--debugger" "--ignore-try")
  fi

  local drv_file rc=0
  init_log_session
  drv_file="$U_SESSION_DIR/drv.out"
  run_monitored --stdout-file "$drv_file" -- \
    nix path-info --derivation "$NIXOS_DIR#nixosConfigurations.${HOST}.config.system.build.toplevel" \
    "${EVAL_ARGS[@]}" "${NIX_ARGS[@]}" || rc=$?
  if ((rc != 0)); then
    finalize_hash_replacements
    return "$rc"
  fi
  local DRV
  DRV="$(<"$drv_file")"
  DRV="${DRV%$'\n'}"

  EVAL_END=$(date +%s%N)
  EVAL_MS=$(((EVAL_END - EVAL_START) / 1000000))
  if ((EVAL_MS < 1000)); then
    EVAL_TIME="${EVAL_MS}ms"
  else
    EVAL_TIME="$(printf "%d.%02ds" "$((EVAL_MS / 1000))" "$(((EVAL_MS % 1000) / 10))")"
  fi

  echo -e "\e[1;32m==>\e[0m \e[1mEvaluation finished in $EVAL_TIME. Derivation:\e[0m $DRV" >&2

  # ----------------------------------------------------------------------------
  # Stage 2: Build / Action stage (run by nh, or direct nix build + rom for debug)
  # ----------------------------------------------------------------------------
  case "$action" in
  debug)
    if ((USE_ROM_DEBUG == 1)); then
      echo -e "\e[1;34m==>\e[0m \e[1m[2/2] Realising derivation with rom (debugger enabled)...\e[0m" >&2
      run_monitored -- bash -c 'exec 3>&1; nix build --log-format internal-json -v "$1" --no-link "${@:2}" 2>&1 1>&3 | rom 1>&2 3>&-; exit "${PIPESTATUS[0]}"' _ "${DRV}^*" "${NH_PASSTHROUGH[@]}" "${NIX_ARGS[@]}" || rc=$?
    else
      echo -e "\e[1;34m==>\e[0m \e[1m[2/2] Realising derivation with nix (debugger enabled)...\e[0m" >&2
      run_monitored -- nix build "${DRV}^*" --no-link "${NH_PASSTHROUGH[@]}" "${NIX_ARGS[@]}" || rc=$?
    fi
    ;;
  build)
    echo -e "\e[1;34m==>\e[0m \e[1m[2/2] Building NixOS configuration with nh...\e[0m" >&2
    run_monitored_nh os build "$NIXOS_DIR" -H "$HOST" "${NH_PASSTHROUGH[@]}" "${NH_ARGS[@]}" || rc=$?
    ;;
  test)
    echo -e "\e[1;34m==>\e[0m \e[1m[2/2] Testing NixOS configuration with nh...\e[0m" >&2
    run_monitored_nh os test "$NIXOS_DIR" -H "$HOST" "${NH_PASSTHROUGH[@]}" "${NH_ARGS[@]}" || rc=$?
    ;;
  boot)
    echo -e "\e[1;34m==>\e[0m \e[1m[2/2] Setting boot configuration with nh...\e[0m" >&2
    run_monitored_nh os boot "$NIXOS_DIR" -H "$HOST" "${NH_PASSTHROUGH[@]}" "${NH_ARGS[@]}" || rc=$?
    ;;
  switch)
    echo -e "\e[1;34m==>\e[0m \e[1m[2/2] Building and switching with nh...\e[0m" >&2
    run_monitored_nh os switch "$NIXOS_DIR" -H "$HOST" "${NH_PASSTHROUGH[@]}" "${NH_ARGS[@]}" || rc=$?
    ;;
  esac

  finalize_hash_replacements
  return "$rc"
}

show_help() {
  cat <<EOF
Usage: u [command] [options...]

A unified wrapper for NixOS configuration updates and builds.
Separates evaluation and derivation building so progress is always visible.

Commands:
  full      Update locks, fetch runtimes, eval, build, and switch.
            (Saves state and resumes on failure)
            Use 'u full --reset' to clear state and start from step 1.
  test      Evaluate, then run 'nh os test'
  boot      Evaluate, then run 'nh os boot'
  build     Evaluate, then run 'nh os build'
  debug     Evaluate with debugger enabled, then build with rom
  switch    Evaluate, then run 'nh os switch'
  (none)    Same as switch

All unmapped arguments are passed to the underlying commands.
EOF
}

# Check for help flag
for arg in "$@"; do
  if [[ "$arg" == "-h" || "$arg" == "--help" ]]; then
    show_help
    exit 0
  fi
done

COMMAND="${1:-}"

case "$COMMAND" in
test)
  shift
  run_action test "$@"
  ;;
boot)
  shift
  run_action boot "$@"
  ;;
build)
  shift
  run_action build "$@"
  ;;
debug)
  shift
  run_action debug "$@"
  ;;
switch)
  shift
  run_action switch "$@"
  ;;
full)
  shift
  # Parse arguments specifically for 'full'
  RESET_STATE=0
  FULL_ARGS=()
  for arg in "$@"; do
    if [[ "$arg" == "--reset" ]]; then
      RESET_STATE=1
    else
      FULL_ARGS+=("$arg") # Store other args for nh
    fi
  done

  # Configure error handling
  printf "pipefail? [Y/n]: "
  read -n 1 -r response
  echo
  if [[ "$response" =~ ^[nN]$ ]]; then
    set +eo pipefail
    echo "Pipefail disabled."
  else
    set -eo pipefail
    echo "Pipefail enabled."
  fi

  mkdir -p "$HOME/.cache"
  if [[ $RESET_STATE -eq 1 ]]; then
    rm -f "$STATE_FILE"
    echo "State reset. Starting from step 1."
  fi

  CURRENT_STATE=$(cat "$STATE_FILE" 2>/dev/null || echo 1)
  [[ $CURRENT_STATE -gt 1 ]] && echo "Resuming update from step $CURRENT_STATE..."

  save_state() { echo "$1" >"$STATE_FILE"; }

  save_state 2

  # ------------------------------------------------------------------------------
  # STEP 2: Fetch SteamRT4
  # ------------------------------------------------------------------------------
  if [[ $CURRENT_STATE -le 2 ]]; then
    echo "Fetching steamrt4 version and hash..."
    STEAMRT4_VERSION="$(wget -q https://repo.steampowered.com/steamrt4/images/latest-public-stable.txt -O -)"
    STEAMRT4_HASH="$(wget -q https://repo.steampowered.com/steamrt4/images/"$STEAMRT4_VERSION"/SHA256SUMS -O - | grep SteamLinuxRuntime_4.tar.xz | awk '{print $1}' | xargs nix hash convert --hash-algo sha256 --to sri)"
    echo "{ \"version\": \"$STEAMRT4_VERSION\", \"hash\": \"$STEAMRT4_HASH\" }" | sudo tee /etc/nixos/stuff/home/umu/steamrt4.json
    echo "Finished fetching steamrt4"

    save_state 3
  fi

  # ------------------------------------------------------------------------------
  # STEP 3: Fetch SteamRT3
  # ------------------------------------------------------------------------------
  if [[ $CURRENT_STATE -le 3 ]]; then
    echo "Fetching steamrt3 version and hash..."
    STEAMRT3_VERSION="$(wget -q https://repo.steampowered.com/steamrt3/images/latest-public-stable.txt -O -)"
    STEAMRT3_HASH="$(wget -q https://repo.steampowered.com/steamrt3/images/"$STEAMRT3_VERSION"/SHA256SUMS -O - | grep SteamLinuxRuntime_sniper.tar.xz | awk '{print $1}' | xargs nix hash convert --hash-algo sha256 --to sri)"
    echo "{ \"version\": \"$STEAMRT3_VERSION\", \"hash\": \"$STEAMRT3_HASH\" }" | sudo tee /etc/nixos/stuff/home/umu/steamrt3.json
    echo "Finished fetching steamrt3"

    save_state 4
  fi

  # ------------------------------------------------------------------------------
  # STEP 4: Backup flake.lock
  # ------------------------------------------------------------------------------
  if [[ $CURRENT_STATE -le 4 ]]; then
    echo "Backing up flake.lock..."
    mkdir -p "$HOME/.cache/flake-lock-backups"
    cp "$NIXOS_DIR/flake.lock" "$HOME/.cache/flake-lock-backups/flake.lock_$(date +%Y.%m.%d_%H:%M:%S)"

    save_state 5
  fi

  # ------------------------------------------------------------------------------
  # STEP 5: Nix Flake Update
  # ------------------------------------------------------------------------------
  if [[ $CURRENT_STATE -le 5 ]]; then
    echo "Updating Nix flake..."
    TEMP_LOCK="$(mktemp)"

    update_rc=0
    run_monitored -- nix flake update --flake "$NIXOS_DIR" --output-lock-file "$TEMP_LOCK" || update_rc=$?
    if ((update_rc == 0)); then
      echo "Flake update succeeded. Copying lock file to $NIXOS_DIR..."
      sudo cp "$TEMP_LOCK" "$NIXOS_DIR/flake.lock"
      rm -f "$TEMP_LOCK"
      save_state 6
    else
      rm -f "$TEMP_LOCK"
      echo "Error: 'nix flake update' failed." >&2
      finalize_hash_replacements
      exit "$update_rc"
    fi
  fi

  # ------------------------------------------------------------------------------
  # STEP 6: Switch Configuration
  # ------------------------------------------------------------------------------
  if [[ $CURRENT_STATE -le 6 ]]; then
    echo "Building and switching NixOS configuration..."

    run_action switch "${FULL_ARGS[@]}"

    # Only remove state file on absolute success
    rm -f "$STATE_FILE"
    echo "Update completed successfully!"
  fi
  ;;
*)
  # Default behavior for just running `u` or `u --flag`
  run_action switch "$@"
  ;;
esac
