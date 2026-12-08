#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C

if command -v python3 >/dev/null 2>&1; then
  PY=(python3)
else
  PY=(nix shell nixpkgs#python3 -c python3)
fi

summarize_cache_storage() {
  local meta_path="$1"
  local rt_path="$2"
  local top_n="${3:-10}"

  "${PY[@]}" - "$rt_path" "$meta_path" "$top_n" <<'EOF'
import json, sys
from collections import deque

rt_path, meta_path, top_n = sys.argv[1], sys.argv[2], int(sys.argv[3])
def norm(p):
    return p.removeprefix("/nix/store/")

meta = json.load(open(meta_path))
kept_drvs = set(meta["kept_drvs"])
kept_outs = set(meta["kept_outs"])
boundary_outs = meta["boundary_outs"]

text = open(rt_path).read()
dec = json.JSONDecoder()
i, n = 0, len(text)
rt = {}
while i < n:
    while i < n and text[i].isspace():
        i += 1
    if i >= n:
        break
    obj, i = dec.raw_decode(text, i)
    if isinstance(obj, list):
        for x in obj:
            rt[norm(x["path"])] = x
    elif isinstance(obj, dict):
        src = obj.get("info", obj)
        for k, v in src.items():
            if isinstance(v, dict):
                rt[norm(k)] = v

if not rt:
    print("Your cache storage: 0 paths (no built outputs recorded)")
    sys.exit(0)

sizes = {p: info.get("narSize") or 0 for p, info in rt.items()}
refs = {p: [norm(r) for r in (info.get("references") or []) if norm(r) in rt] for p, info in rt.items()}

cache_paths = {
    p for p, info in rt.items()
    if p in kept_outs or norm(info.get("deriver") or "") in kept_drvs
}

total_all = sum(sizes.values())
total_cache = sum(sizes[p] for p in cache_paths)
present_targets = sum(1 for outs in boundary_outs.values() if any(p in rt for p in outs))
print(f"Your cache storage: {len(cache_paths):4d} paths | {total_cache / 1024**3:6.2f} GiB uncompressed NAR (~{total_cache * 0.35 / 1024**3:.2f} GiB zstd; {present_targets}/{len(boundary_outs)} targets built)")
print(f"Full push closure:  {len(rt):4d} paths | {total_all / 1024**3:6.2f} GiB uncompressed NAR (if cache.nixos.org Upstream is NOT set on Cachix)")

if top_n > 0 and cache_paths:
    target_reach = {}
    for drv, outs in boundary_outs.items():
        seeds = [p for p in outs if p in rt]
        if not seeds:
            continue
        seen = set(seeds)
        q = deque(seeds)
        while q:
            u = q.popleft()
            for v in refs.get(u, ()):
                if v not in seen:
                    seen.add(v)
                    q.append(v)
        target_reach[drv] = seen & cache_paths

    ref_count = {}
    for reach in target_reach.values():
        for p in reach:
            ref_count[p] = ref_count.get(p, 0) + 1

    savings = []
    for drv, reach in target_reach.items():
        exclusive = [p for p in reach if ref_count[p] == 1]
        sz = sum(sizes[p] for p in exclusive)
        savings.append((sz, len(exclusive), drv))
    savings.sort(reverse=True)

    print(f"\n=== Top {top_n} Removals by EXCLUSIVE Cache Storage Freed (uncompressed NAR) ===")
    for sz, cnt, drv in savings[:top_n]:
        print(f"{sz / 1024**2:8.2f} MiB ({cnt:3d} paths)  /nix/store/{drv}")
EOF
}

resolve_built_outputs() {
  local meta_path="$1"
  shift
  "${PY[@]}" - "$meta_path" "$@" <<'EOF'
import json, os, subprocess, sys

meta_path = sys.argv[1]
targets = sys.argv[2:]
meta = json.load(open(meta_path))
boundary_outs = meta.get("boundary_outs") or {}

def norm(p):
    return p.removeprefix("/nix/store/")

candidates = []
seen = set()
keys = [norm(t.split("^", 1)[0]) for t in targets] if targets else list(boundary_outs.keys())
for k in keys:
    for p in boundary_outs.get(k, ()):
        full = "/nix/store/" + norm(p)
        if full not in seen and os.path.exists(full):
            seen.add(full)
            candidates.append(full)

if not candidates:
    sys.exit(0)

valid = set()
for i in range(0, len(candidates), 200):
    chunk = candidates[i:i + 200]
    proc = subprocess.run(
        ["nix", "path-info", "--offline", "--json", "--json-format", "2", *chunk],
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        text=True,
    )
    if not proc.stdout.strip():
        continue
    data = json.loads(proc.stdout)
    if isinstance(data, list):
        for item in data:
            if isinstance(item, dict) and item.get("valid", True) and item.get("path"):
                valid.add("/nix/store/" + norm(item["path"]))
    elif isinstance(data, dict):
        src = data.get("info", data)
        for k, v in src.items():
            if isinstance(v, dict):
                valid.add("/nix/store/" + norm(k))

for p in sorted(valid):
    print(p)
EOF
}

if [[ "${1:-}" == "--summarize" ]]; then
  if [[ $# -lt 3 ]]; then
    echo "Usage: $0 --summarize <meta.json> <pathinfo.json> [top_n]" >&2
    exit 1
  fi
  summarize_cache_storage "$2" "$3" "${4:-10}"
  exit 0
fi

if [[ "${1:-}" == "--built-outputs" ]]; then
  if [[ $# -lt 2 ]]; then
    echo "Usage: $0 --built-outputs <meta.json> [target.drv^out ...]" >&2
    exit 1
  fi
  shift
  resolve_built_outputs "$@"
  exit 0
fi

FLAKE="${1:-.}"
if [[ $# -ge 1 ]]; then
  shift
fi

# Note: "-" (not ":-") so DRY_STORE="" explicitly uses the default /nix/store (recommended in CI).
DRY_STORE="${DRY_STORE-/tmp/nix-dry-run}"
OUT_FILE="${OUT_FILE:-/tmp/drvs-free.txt}"
META_FILE="${META_FILE:-}"
TOP_N="${TOP_N:-10}"
JOBS="${JOBS:-4}"
PRINT_PATHS="${PRINT_PATHS:-1}"
HOSTS="${HOSTS:-all}"
EXCLUDE_HOSTS="${EXCLUDE_HOSTS:-}"

# Optional extra regexes (matched against "<hash>-<name>.drv"):
#   EXTRA_AGG_RE  -> recurse through (don't build, keep uncached inputs below)
#   EXTRA_SKIP_RE -> drop completely (don't build or recurse)
EXTRA_AGG_RE="${EXTRA_AGG_RE:-}"
EXTRA_SKIP_RE="${EXTRA_SKIP_RE:-}"

FLAKE_ABS="$(realpath "$FLAKE")"
STORE_ARGS=()
if [[ -n "$DRY_STORE" ]]; then
  STORE_ARGS=(--store "$DRY_STORE")
fi

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
META_PATH="${META_FILE:-$WORK/meta.json}"

parse_dry_run() {
  awk '
    function mib(v, u) {
      if (u ~ /^G/) return v * 1024
      if (u ~ /^K/) return v / 1024
      if (u == "B") return v / 1048576
      return v
    }
    /this derivation will be built:/ { b = 1 }
    /these [0-9]+ derivations will be built:/ { b = $2 + 0 }
    /this path will be fetched/ { f = 1 }
    /these [0-9]+ paths will be fetched/ { f = $2 + 0 }
    /download,/ {
      line = $0
      sub(/.*\(/, "", line)
      sub(/\).*/, "", line)
      split(line, a, /[ ,]+/)
      dl = mib(a[1] + 0, a[2])
      unp = mib(a[4] + 0, a[5])
    }
    END { printf "%d %d %.2f %.2f\n", b + 0, f + 0, dl + 0, unp + 0 }
  '
}

fmt_size() {
  awk -v m="$1" 'BEGIN {
    if (m >= 1024) printf "%.2f GiB", m / 1024
    else printf "%.2f MiB", m
  }'
}

# Resolve target host list
HOST_LIST=()
if [[ $# -gt 0 ]]; then
  HOST_LIST=("$@")
elif [[ "$HOSTS" == "all" ]]; then
  mapfile -t HOST_LIST < <(
    nix eval "${FLAKE_ABS}#nixosConfigurations" --apply builtins.attrNames --json \
      | "${PY[@]}" -c 'import json,sys; print("\n".join(json.load(sys.stdin)))'
  )
else
  read -r -a HOST_LIST <<< "${HOSTS//,/ }"
fi

if [[ -n "$EXCLUDE_HOSTS" ]]; then
  read -r -a _excl <<< "${EXCLUDE_HOSTS//,/ }"
  _filtered=()
  for h in "${HOST_LIST[@]}"; do
    _skip=0
    for e in "${_excl[@]}"; do
      [[ "$h" == "$e" ]] && _skip=1 && break
    done
    (( !_skip )) && _filtered+=("$h")
  done
  HOST_LIST=("${_filtered[@]}")
fi

if [[ ${#HOST_LIST[@]} -eq 0 ]]; then
  echo "Error: no NixOS hosts found to inspect." >&2
  exit 1
fi

TOPLEVEL_ATTRS=()
for h in "${HOST_LIST[@]}"; do
  TOPLEVEL_ATTRS+=("${FLAKE_ABS}#nixosConfigurations.${h}.config.system.build.toplevel")
done

echo "==> Hosts (${#HOST_LIST[@]}): ${HOST_LIST[*]}" >&2
if [[ -n "$DRY_STORE" ]]; then
  echo "==> Running dry-run against store ($DRY_STORE)..." >&2
else
  echo "==> Running dry-run against default store (/nix/store)..." >&2
fi

dry_run=$(nix build --dry-run --no-link "${STORE_ARGS[@]}" "${TOPLEVEL_ATTRS[@]}" 2>&1) || {
  echo "$dry_run" >&2
  exit 1
}

read -r top_built top_fetched top_dl top_unp < <(printf '%s\n' "$dry_run" | parse_dry_run)

printf '%s\n' "$dry_run" \
  | awk '/will be built:/{f=1; next} /^[^ ]/{f=0} f && /\.drv$/{print $1}' \
  | sort -u > "$WORK/all-drvs.txt"

if [[ ! -s "$WORK/all-drvs.txt" ]]; then
  echo "Everything is already cached across all hosts (${HOST_LIST[*]})."
  : > "$OUT_FILE"
  exit 0
fi

echo "==> Inspecting $(wc -l < "$WORK/all-drvs.txt") uncached derivations..." >&2
xargs -r nix derivation show "${STORE_ARGS[@]}" < "$WORK/all-drvs.txt" > "$WORK/drvs-raw.json"

echo "==> Detecting unfree packages across all hosts..." >&2
: > "$WORK/unfree-raw.txt"
for h in "${HOST_LIST[@]}"; do
  if env -u NIXPKGS_ALLOW_UNFREE FLAKE="$FLAKE_ABS" HOST="$h" nix eval --impure --raw --expr '
    let
      orig = (builtins.getFlake (builtins.getEnv "FLAKE")).nixosConfigurations.${builtins.getEnv "HOST"};
      lib = orig.pkgs.lib;
      traceOverrides = {
        allowUnfree = false;
        allowUnfreePackages = [ ];
        allowUnfreePredicate = pkg:
          let
            full =
              if pkg ? name then toString pkg.name
              else if (pkg ? pname) && (pkg ? version) && (toString pkg.version != "")
                then "${pkg.pname}-${pkg.version}"
              else lib.getName pkg;
            sanitized = lib.strings.sanitizeDerivationName full;
          in builtins.trace "UNFREE:${full}" (
            if sanitized != full then builtins.trace "UNFREE:${sanitized}" true else true
          );
      };
      hmSeparate = (orig.options ? home-manager) && !(orig.config.home-manager.useGlobalPkgs or true);
      cfg = orig.extendModules {
        modules = [
          {
            nixpkgs.config = lib.mkOverride 10 ((orig.config.nixpkgs.config or { }) // traceOverrides);
          }
        ] ++ lib.optional hmSeparate {
          home-manager.users = lib.mapAttrs (_: u: {
            nixpkgs.config = lib.mkOverride 10 ((u.nixpkgs.config or { }) // traceOverrides);
          }) (orig.config.home-manager.users or { });
        };
      };
    in cfg.config.system.build.toplevel.drvPath
  ' > /dev/null 2> "$WORK/unfree-${h}.log"; then
    sed -n 's/^trace: UNFREE://p' "$WORK/unfree-${h}.log" | sort -u > "$WORK/unfree-${h}.txt"
    echo "    ${h}: detected $(wc -l < "$WORK/unfree-${h}.txt") unfree package(s)" >&2
    cat "$WORK/unfree-${h}.txt" >> "$WORK/unfree-raw.txt"
  else
    echo "    Warning: unfree trace failed for host '${h}'; continuing." >&2
    tail -n 10 "$WORK/unfree-${h}.log" >&2
  fi
done
sort -u "$WORK/unfree-raw.txt" > "$WORK/unfree.txt"
echo "    total unique unfree package(s): $(wc -l < "$WORK/unfree.txt")" >&2

echo "==> Filtering derivation graph..." >&2
"${PY[@]}" - "$WORK/drvs-raw.json" "$WORK/unfree.txt" "$OUT_FILE" "$META_PATH" "$EXTRA_AGG_RE" "$EXTRA_SKIP_RE" <<'EOF'
import json, re, sys
from collections import deque

drvs_path, unfree_path, out_file, meta_path, extra_agg, extra_skip = sys.argv[1:7]

def norm(p):
    return p.removeprefix("/nix/store/")

def drv_name(k):
    k = re.sub(r"^[a-z0-9]{32}-", "", k)
    return k[:-4] if k.endswith(".drv") else k

def load_drvs(path):
    text = open(path).read()
    dec = json.JSONDecoder()
    i, n = 0, len(text)
    merged = {}
    while i < n:
        while i < n and text[i].isspace():
            i += 1
        if i >= n:
            break
        obj, i = dec.raw_decode(text, i)
        if isinstance(obj, dict):
            src = obj.get("derivations", obj)
            for k, v in src.items():
                merged[norm(k)] = v
    return merged

def is_local(d):
    env = d.get("env") or {}
    sa = d.get("structuredAttrs")
    if sa is None and env.get("__json"):
        sa = json.loads(env["__json"])
    sa = sa or {}
    return (
        env.get("allowSubstitutes") in ("", "0")
        or env.get("preferLocalBuild") == "1"
        or sa.get("allowSubstitutes") in (False, "", "0")
        or sa.get("preferLocalBuild") in (True, "1")
    )

def is_fod(d):
    return any((o or {}).get("hash") or (o or {}).get("hashAlgo") for o in (d.get("outputs") or {}).values())

def get_input_drvs(d):
    raw = (d.get("inputs") or {}).get("drvs")
    if raw is None:
        raw = d.get("inputDrvs") or {}
    res = {}
    for k, v in raw.items():
        nk = norm(k)
        if isinstance(v, list):
            outs = set(v)
        elif isinstance(v, dict):
            outs = set(v.get("outputs") or [])
        else:
            outs = set()
        res[nk] = outs
    return res

agg_pattern = (
    r"(-fhsenv-rootfs|-initrd-linux-[^/]+|-modules-shrunk|-python3-[^/]+-env|-umu-runtime\.img)\.drv$"
    r"|^[a-z0-9]{32}-(generate-man-cache|pam\.d|portal-files|hm-modules-messages|check-|persistence-)"
    r"|\.(conf(-final)?|json|toml|list|rules|mozlz4)\.drv$"
)
if extra_agg:
    agg_pattern += f"|({extra_agg})"
agg_re = re.compile(agg_pattern)
skip_re = re.compile(extra_skip) if extra_skip else None

drvs = load_drvs(drvs_path)
unfree = {line.strip() for line in open(unfree_path) if line.strip()}

unfree_cache = {}
def has_unfree(start):
    if start in unfree_cache:
        return unfree_cache[start]
    q = deque([start])
    seen = set()
    hit = False
    while q:
        x = q.popleft()
        if x in seen:
            continue
        seen.add(x)
        if drv_name(x) in unfree:
            hit = True
            break
        if x in drvs:
            for dep in get_input_drvs(drvs[x]):
                if dep not in seen:
                    q.append(dep)
    unfree_cache[start] = hit
    return hit

has_parent = set()
for d in drvs.values():
    has_parent.update(get_input_drvs(d).keys())
roots = [k for k in drvs if k not in has_parent]

boundary = {}
expanded = set()
q = deque((r, set()) for r in roots)
while q:
    k, req_outs = q.popleft()
    if k not in drvs:
        continue
    d = drvs[k]
    # Prune directly unfree or explicitly skipped nodes BEFORE expanding local/aggregator wrappers
    # (prevents leaking e.g. osu-lazer-bin-extracted through local bwrap/AppImage wrappers).
    if drv_name(k) in unfree or (skip_re and skip_re.search(k)):
        continue
    if is_local(d) or agg_re.search(k):
        if k not in expanded:
            expanded.add(k)
            for dep, outs in get_input_drvs(d).items():
                if dep in drvs:
                    q.append((dep, outs))
    elif is_fod(d) or has_unfree(k):
        continue
    else:
        boundary.setdefault(k, set()).update(req_outs)

kept_closure = set()
dq = deque(boundary.keys())
while dq:
    k = dq.popleft()
    if k in kept_closure or k not in drvs:
        continue
    kept_closure.add(k)
    for dep in get_input_drvs(drvs[k]):
        if dep in drvs and dep not in kept_closure:
            dq.append(dep)

kept_drvs = [k for k in kept_closure if not is_local(drvs[k]) and not is_fod(drvs[k])]

def drv_outputs_map(d):
    outs = {}
    env = d.get("env") or {}
    for oname, o in (d.get("outputs") or {}).items():
        p = None
        if isinstance(o, dict) and o.get("path"):
            p = norm(o["path"])
        elif isinstance(env.get(oname), str):
            p = norm(env[oname])
        if p:
            outs[oname] = p
    return outs

boundary_outs = {}
with open(out_file, "w") as f:
    for k in sorted(boundary):
        outs = sorted(boundary[k])
        suffix = "^" + ",".join(outs) if outs else "^*"
        f.write(f"/nix/store/{k}{suffix}\n")
        omap = drv_outputs_map(drvs[k])
        sel = [omap[o] for o in outs if o in omap] if outs else list(omap.values())
        boundary_outs[k] = sel

kept_outs = set()
for k in kept_drvs:
    kept_outs.update(drv_outputs_map(drvs[k]).values())

json.dump({
    "unfree_count": len(unfree),
    "boundary_count": len(boundary),
    "boundary_outs": boundary_outs,
    "kept_drvs": kept_drvs,
    "kept_outs": sorted(kept_outs),
}, open(meta_path, "w"))
EOF

if [[ ! -s "$OUT_FILE" ]]; then
  echo "No buildable free derivations left after filtering."
  exit 0
fi

target_count=$(wc -l < "$OUT_FILE")

echo "==> Measuring filtered CI pull size..." >&2
read -r filt_built filt_fetched filt_dl filt_unp < <(
  xargs -r nix build --dry-run --no-link "${STORE_ARGS[@]}" < "$OUT_FILE" 2>&1 | parse_dry_run
)

if (( TOP_N > 0 )); then
  echo "==> Computing top $TOP_N exclusive CI pull removals..." >&2
  STORE_ARG_STR="${DRY_STORE}"
  xargs -P "$JOBS" -I{} sh -c '
    if [ -n "$2" ]; then
      out=$(nix build --dry-run --no-link --store "$2" "$1" 2>&1)
    else
      out=$(nix build --dry-run --no-link "$1" 2>&1)
    fi
    printf "%s\n" "$out" | awk -v d="$1" '\''
      /download,/ {
        sub(/.*\(/, ""); v = $1 + 0
        if ($2 ~ /^G/) v *= 1024
        else if ($2 ~ /^K/) v /= 1024
        else if ($2 == "B") v /= 1048576
        dl = v
      }
      END { printf "%8.2f %s\n", dl + 0, d }
    '\''
  ' _ {} "$STORE_ARG_STR" < "$OUT_FILE" > "$WORK/solo-ci.txt"

  sort -rn "$WORK/solo-ci.txt" | head -n 25 \
    | xargs -P "$JOBS" -n 2 sh -c '
        outf="$1"; store="$2"; bdl="$3"; bunp="$4"; solo="$5"; target="$6"
        if [ -n "$store" ]; then
          out=$( (grep -vxF "$target" "$outf" || true) | xargs -r nix build --dry-run --no-link --store "$store" 2>&1 )
        else
          out=$( (grep -vxF "$target" "$outf" || true) | xargs -r nix build --dry-run --no-link 2>&1 )
        fi
        printf "%s\n" "$out" | awk -v d="$target" -v bdl="$bdl" -v bunp="$bunp" -v solo="$solo" '\''
          function mib(v, u) { return u ~ /^G/ ? v * 1024 : u ~ /^K/ ? v / 1024 : u == "B" ? v / 1048576 : v }
          /download,/ {
            sub(/.*\(/, ""); sub(/\).*/, ""); split($0, a, /[ ,]+/)
            dl = mib(a[1] + 0, a[2]); unp = mib(a[4] + 0, a[5])
          }
          END {
            ddl = bdl - dl; dunp = bunp - unp
            if (ddl < 0) ddl = 0; if (dunp < 0) dunp = 0
            printf "%8.2f MiB dl | %9.2f MiB unpacked | %8.2f MiB solo dl | %s\n", ddl, dunp, solo + 0, d
          }
        '\''
      ' _ "$OUT_FILE" "$STORE_ARG_STR" "$filt_dl" "$filt_unp" \
    | sort -t'|' -k1,1rn -k2,2rn -k3,3rn | head -n "$TOP_N" > "$WORK/top-ci.txt"
fi

if (( PRINT_PATHS )); then
  echo
  echo "=== Collected Targets ($target_count -> $OUT_FILE) ==="
  cat "$OUT_FILE"
fi

echo
echo "=== Whole Sizes ==="
printf "Hosts inspected:                    %s\n" "${HOST_LIST[*]}"
printf "Runner build-input pull (all):      %4d built | %4d fetched | %10s dl | %10s unpacked\n" \
  "$top_built" "$top_fetched" "$(fmt_size "$top_dl")" "$(fmt_size "$top_unp")"
printf "Runner build-input pull (filtered): %4d built | %4d fetched | %10s dl | %10s unpacked  (%d targets -> %s)\n" \
  "$filt_built" "$filt_fetched" "$(fmt_size "$filt_dl")" "$(fmt_size "$filt_unp")" \
  "$target_count" "$OUT_FILE"

# Measure exact binary-cache storage when boundary outputs exist and are valid in local /nix/store
resolve_built_outputs "$META_PATH" > "$WORK/existing-outs.txt"

if [[ -s "$WORK/existing-outs.txt" ]]; then
  echo "==> Measuring local runtime closures of built targets for exact binary-cache storage..." >&2
  if xargs -r nix path-info --json --json-format 2 --recursive < "$WORK/existing-outs.txt" > "$WORK/runtime.json" 2>/dev/null \
     || xargs -r nix path-info --json --recursive < "$WORK/existing-outs.txt" > "$WORK/runtime.json"; then
    summarize_cache_storage "$META_PATH" "$WORK/runtime.json" "$TOP_N"
  fi
else
  echo "Your cache storage: (measured post-build once targets exist in /nix/store)"
fi

if (( TOP_N > 0 )); then
  echo
  echo "=== Top $TOP_N Removals by EXCLUSIVE Runner Build-Input Pull Freed (from cache.nixos.org; >1 GiB rounded to 0.1 GiB) ==="
  cat "$WORK/top-ci.txt"
fi
