#!/usr/bin/env python3
import os
import re
import sys


def read_contentid(lib_path: str) -> str:
    meta = os.path.join(lib_path, "libraryfolder.vdf")
    if os.path.exists(meta):
        try:
            with open(meta, "r", encoding="utf-8") as mf:
                m = re.search(r'"contentid"\s*"(\d+)"', mf.read())
                if m:
                    return m.group(1)
        except OSError:
            pass
    return "0"


def format_entry(idx: int, lib_path: str, cid: str) -> str:
    return (
        f'\t"{idx}"\n'
        f'\t{{\n'
        f'\t\t"path"\t\t"{lib_path}"\n'
        f'\t\t"label"\t\t""\n'
        f'\t\t"contentid"\t\t"{cid}"\n'
        f'\t\t"totalsize"\t\t"0"\n'
        f'\t\t"update_clean_bytes_tally"\t\t"0"\n'
        f'\t\t"time_last_update_verified"\t\t"0"\n'
        f'\t\t"apps"\n'
        f'\t\t{{\n'
        f'\t\t}}\n'
        f'\t}}'
    )


def sync_vdf(vdf_path: str, steam_root: str, extra_libs: list[str], default_doc_target: str | None) -> None:
    modified = False
    if os.path.exists(vdf_path):
        with open(vdf_path, "r", encoding="utf-8") as f:
            content = f.read()
    else:
        content = ""

    if not re.search(r'"libraryfolders"\s*\{', content):
        os.makedirs(os.path.dirname(vdf_path), exist_ok=True)
        content = f'"libraryfolders"\n{{\n{format_entry(0, steam_root, read_contentid(steam_root))}\n}}\n'
        modified = True

    if default_doc_target:
        updated = re.sub(
            r"/run/user/\d+/doc/[^/]+/SteamLibrary",
            default_doc_target,
            content,
        )
        if updated != content:
            content = updated
            modified = True

    indices = [int(m) for m in re.findall(r'"(\d+)"\s*\{', content)]
    next_idx = max(indices, default=-1) + 1

    new_blocks: list[str] = []
    for lib_path in extra_libs:
        if not os.path.exists(os.path.dirname(lib_path)):
            continue
        try:
            os.makedirs(lib_path, exist_ok=True)
        except OSError:
            continue

        if not re.search(rf'"path"\s+"{re.escape(lib_path)}"', content):
            new_blocks.append(format_entry(next_idx, lib_path, read_contentid(lib_path)))
            next_idx += 1

    if new_blocks:
        closing = content.rfind("}")
        prefix = content[:closing].rstrip() if closing != -1 else content.rstrip()
        content = prefix + "\n" + "\n".join(new_blocks) + "\n}\n"
        modified = True

    if modified:
        with open(vdf_path, "w", encoding="utf-8") as f:
            f.write(content)


def main() -> None:
    extra_libs = sys.argv[1:]
    if not extra_libs:
        return

    home = os.path.expanduser("~").rstrip("/") or "/"
    xdg_data = os.environ.get("XDG_DATA_HOME", os.path.join(home, ".local", "share"))
    rel_data = xdg_data.removeprefix(home).lstrip("/") or ".local/share"

    sandbox_steam_dir = os.path.join(
        home, ".nixpak", "com.valvesoftware.Steam", "home", rel_data, "Steam"
    )
    steam_root = os.path.join(home, rel_data, "Steam")
    vdf_paths = [
        os.path.join(sandbox_steam_dir, "config", "libraryfolders.vdf"),
        os.path.join(sandbox_steam_dir, "steamapps", "libraryfolders.vdf"),
    ]

    default_doc_target = next(
        (p for p in extra_libs if os.path.exists(os.path.dirname(p))),
        None,
    )

    for vdf_path in vdf_paths:
        try:
            sync_vdf(vdf_path, steam_root, extra_libs, default_doc_target)
        except Exception as e:
            sys.stderr.write(f"[sync-steam-libraries] Error updating {vdf_path}: {e}\n")


if __name__ == "__main__":
    main()
