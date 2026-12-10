#![forbid(unsafe_code)]

use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use system_ui_helpers::{
    RustHelpersConfig, SbRunConfig, UmuShortcutData, extract_default_icon_for_exe,
    load_prefix_settings, read_desktop_prop, save_prefix_settings, save_shortcut_to_desktop,
    shortcut_desktop_filename, shortcut_from_env,
};

#[derive(Debug, Default)]
struct LnkInfo {
    target_path: String,
    relative_path: String,
    arguments: String,
    icon_location: String,
}

fn read_cstr(slice: &[u8]) -> String {
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    String::from_utf8_lossy(&slice[..end]).to_string()
}

fn read_utf16_cstr(slice: &[u8]) -> String {
    let mut units = Vec::new();
    for &[lo, hi] in slice.as_chunks::<2>().0 {
        let val = u16::from_le_bytes([lo, hi]);
        if val == 0 {
            break;
        }
        units.push(val);
    }
    String::from_utf16_lossy(&units)
}

fn join_win_parts(base: &str, suffix: &str) -> String {
    match (base.is_empty(), suffix.is_empty()) {
        (true, true) => String::new(),
        (false, true) => base.to_string(),
        (true, false) => suffix.to_string(),
        (false, false) => {
            if base.ends_with('\\') || base.ends_with('/') {
                format!("{base}{suffix}")
            } else {
                format!("{base}\\{suffix}")
            }
        }
    }
}

fn parse_link_info(data: &[u8], pos: &mut usize) -> String {
    if *pos + 28 > data.len() {
        return String::new();
    }
    let info_start = *pos;
    let info_size = u32::from_le_bytes([
        data[info_start],
        data[info_start + 1],
        data[info_start + 2],
        data[info_start + 3],
    ]) as usize;
    let info_end = info_start.saturating_add(info_size).min(data.len());
    let hdr_size = u32::from_le_bytes([
        data[info_start + 4],
        data[info_start + 5],
        data[info_start + 6],
        data[info_start + 7],
    ]) as usize;
    let local_base_off = u32::from_le_bytes([
        data[info_start + 16],
        data[info_start + 17],
        data[info_start + 18],
        data[info_start + 19],
    ]) as usize;
    let common_suffix_off = u32::from_le_bytes([
        data[info_start + 24],
        data[info_start + 25],
        data[info_start + 26],
        data[info_start + 27],
    ]) as usize;

    let mut base = String::new();
    let mut suffix = String::new();

    if hdr_size >= 0x24 && info_start + 36 <= info_end {
        let uni_base_off = u32::from_le_bytes([
            data[info_start + 28],
            data[info_start + 29],
            data[info_start + 30],
            data[info_start + 31],
        ]) as usize;
        let uni_suffix_off = u32::from_le_bytes([
            data[info_start + 32],
            data[info_start + 33],
            data[info_start + 34],
            data[info_start + 35],
        ]) as usize;
        if uni_base_off > 0 && info_start + uni_base_off < info_end {
            base = read_utf16_cstr(&data[info_start + uni_base_off..info_end]);
        }
        if uni_suffix_off > 0 && info_start + uni_suffix_off < info_end {
            suffix = read_utf16_cstr(&data[info_start + uni_suffix_off..info_end]);
        }
    }

    if base.is_empty() && local_base_off > 0 && info_start + local_base_off < info_end {
        base = read_cstr(&data[info_start + local_base_off..info_end]);
    }
    if suffix.is_empty() && common_suffix_off > 0 && info_start + common_suffix_off < info_end {
        suffix = read_cstr(&data[info_start + common_suffix_off..info_end]);
    }

    *pos = info_end;
    join_win_parts(&base, &suffix)
}

fn read_lnk_string(data: &[u8], pos: &mut usize, is_unicode: bool) -> Option<String> {
    if *pos + 2 > data.len() {
        return None;
    }
    let char_count = u16::from_le_bytes([data[*pos], data[*pos + 1]]) as usize;
    *pos += 2;
    if is_unicode {
        let byte_count = char_count.saturating_mul(2);
        if *pos + byte_count > data.len() {
            return None;
        }
        let units: Vec<u16> = data[*pos..*pos + byte_count]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        *pos += byte_count;
        Some(
            String::from_utf16_lossy(&units)
                .trim_end_matches('\0')
                .to_string(),
        )
    } else {
        if *pos + char_count > data.len() {
            return None;
        }
        let s = String::from_utf8_lossy(&data[*pos..*pos + char_count])
            .trim_end_matches('\0')
            .to_string();
        *pos += char_count;
        Some(s)
    }
}

fn parse_lnk(data: &[u8]) -> Option<LnkInfo> {
    if data.len() < 76 || data[0..4] != [0x4C, 0x00, 0x00, 0x00] {
        return None;
    }
    let flags = u32::from_le_bytes([data[20], data[21], data[22], data[23]]);
    let has_idlist = (flags & 0x01) != 0;
    let has_linkinfo = (flags & 0x02) != 0;
    let has_name = (flags & 0x04) != 0;
    let has_relpath = (flags & 0x08) != 0;
    let has_workdir = (flags & 0x10) != 0;
    let has_args = (flags & 0x20) != 0;
    let has_icon = (flags & 0x40) != 0;
    let is_unicode = (flags & 0x80) != 0;

    let mut pos = 76;
    if has_idlist {
        if pos + 2 > data.len() {
            return None;
        }
        let idlist_size = u16::from_le_bytes([data[pos], data[pos + 1]]) as usize;
        pos = pos.saturating_add(2 + idlist_size);
    }

    let target_path = if has_linkinfo {
        parse_link_info(data, &mut pos)
    } else {
        String::new()
    };

    if has_name {
        let _ = read_lnk_string(data, &mut pos, is_unicode);
    }
    let relative_path = if has_relpath {
        read_lnk_string(data, &mut pos, is_unicode).unwrap_or_default()
    } else {
        String::new()
    };
    if has_workdir {
        let _ = read_lnk_string(data, &mut pos, is_unicode);
    }
    let arguments = if has_args {
        read_lnk_string(data, &mut pos, is_unicode).unwrap_or_default()
    } else {
        String::new()
    };
    let icon_location = if has_icon {
        read_lnk_string(data, &mut pos, is_unicode).unwrap_or_default()
    } else {
        String::new()
    };

    Some(LnkInfo {
        target_path,
        relative_path,
        arguments,
        icon_location,
    })
}

fn resolve_case_insensitive(base: &Path, rel: &str) -> Option<PathBuf> {
    let mut cur = base.to_path_buf();
    for component in rel.split('/') {
        if component.is_empty() || component == "." {
            continue;
        }
        if component == ".." {
            cur.pop();
            continue;
        }
        let exact = cur.join(component);
        if exact.exists() {
            cur = exact;
            continue;
        }
        let mut found = false;
        if let Ok(entries) = fs::read_dir(&cur) {
            for entry in entries.flatten() {
                if let Ok(name) = entry.file_name().into_string()
                    && name.eq_ignore_ascii_case(component)
                {
                    cur = entry.path();
                    found = true;
                    break;
                }
            }
        }
        if !found {
            return None;
        }
    }
    cur.is_file().then_some(cur)
}

fn resolve_actual_exe(prefix: &Path, win_path: &str, lnk_dir: Option<&Path>) -> Option<PathBuf> {
    if win_path.is_empty() || win_path == "-" {
        return None;
    }

    let norm = win_path.replace('\\', "/");
    let (drive, path_no_drive) = if norm.len() >= 2 && norm.as_bytes()[1] == b':' {
        let drive_char = norm.chars().next()?.to_ascii_lowercase();
        (Some(drive_char), &norm[2..])
    } else {
        (None, norm.as_str())
    };
    let path_rel = path_no_drive.trim_start_matches('/');

    if drive == Some('z') {
        let cand = PathBuf::from(format!("/{path_rel}"));
        if cand.is_file() {
            return Some(cand);
        }
        if let Some(ci) = resolve_case_insensitive(Path::new("/"), path_rel) {
            return Some(ci);
        }
    }

    if let Some(d) = drive {
        let dosdevice = prefix.join("dosdevices").join(format!("{d}:"));
        if dosdevice.is_dir() {
            let cand = dosdevice.join(path_rel);
            if cand.is_file() {
                return Some(cand);
            }
            if let Some(ci) = resolve_case_insensitive(&dosdevice, path_rel) {
                return Some(ci);
            }
        }
    }

    if drive.is_none()
        && let Some(dir) = lnk_dir
        && let Some(rel) = resolve_case_insensitive(dir, &norm)
    {
        return Some(rel);
    }

    let direct = PathBuf::from(path_no_drive);
    if direct.is_file() {
        return Some(direct);
    }

    let root = prefix.join("drive_c");
    let cand = root.join(path_rel);
    if cand.is_file() {
        return Some(cand);
    }
    resolve_case_insensitive(&root, path_rel)
}

fn collect_existing_shortcuts(desktop_dir: &Path) -> (HashSet<String>, HashSet<String>) {
    let mut lnk_paths = HashSet::new();
    let mut desktop_files = HashSet::new();
    let Ok(entries) = fs::read_dir(desktop_dir) else {
        return (lnk_paths, desktop_files);
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file()
            && let Some(name) = path.file_name().and_then(|n| n.to_str())
            && name.starts_with("umu-")
            && name.ends_with(".desktop")
        {
            desktop_files.insert(name.to_string());
            let path_str = path.to_string_lossy();
            let lnk = read_desktop_prop(&path_str, "X-UMU-Lnk-Path");
            if !lnk.is_empty() {
                lnk_paths.insert(lnk);
            }
        }
    }
    (lnk_paths, desktop_files)
}

fn scan_dir_for_lnks(dir: &Path, results: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let path = entry.path();
        if ft.is_dir() {
            scan_dir_for_lnks(&path, results);
        } else if ft.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
        {
            results.push(path);
        }
    }
}

fn collect_lnk_search_roots(prefix_upper: &Path) -> Vec<PathBuf> {
    let mut search_roots = Vec::new();
    let drive_c = prefix_upper.join("drive_c");
    if let Ok(entries) = fs::read_dir(drive_c.join("users")) {
        for entry in entries.flatten() {
            let user_dir = entry.path();
            if user_dir.is_dir() {
                let desk = user_dir.join("Desktop");
                if desk.is_dir() {
                    search_roots.push(desk);
                }
                let start_menu =
                    user_dir.join("AppData/Roaming/Microsoft/Windows/Start Menu/Programs");
                if start_menu.is_dir() {
                    search_roots.push(start_menu);
                }
            }
        }
    }
    let pdata = drive_c.join("ProgramData/Microsoft/Windows/Start Menu/Programs");
    if pdata.is_dir() {
        search_roots.push(pdata);
    }
    search_roots
}

fn append_extra_rw_if_outside(data: &mut UmuShortcutData, prefix_dir: &Path, actual_exe: &Path) {
    let Some(exe_parent) = actual_exe.parent() else {
        return;
    };
    if exe_parent.starts_with(prefix_dir) {
        return;
    }
    let parent_str = exe_parent.to_string_lossy();
    let flag = format!("--rw \"{parent_str}\"");
    if data.extra_paths.contains(parent_str.as_ref()) {
        return;
    }
    if data.extra_paths.trim().is_empty() {
        data.extra_paths = flag;
    } else {
        data.extra_paths = format!("{} {flag}", data.extra_paths.trim());
    }
    if let Some(ref mut sb) = data.sandbox {
        sb.extra_paths.clone_from(&data.extra_paths);
    }
}

fn scan_prefix(
    cfg: &RustHelpersConfig,
    prefix_name: &str,
    template: &UmuShortcutData,
    standalone: bool,
    existing_lnks: &mut HashSet<String>,
    existing_desktops: &mut HashSet<String>,
) {
    let prefix_dir = cfg.umu_dir().join(prefix_name);
    let prefix_upper = prefix_dir.join("upper");
    let search_base = if prefix_upper.join("drive_c").is_dir() {
        prefix_upper
    } else if prefix_dir.join("drive_c").is_dir() {
        prefix_dir.clone()
    } else {
        return;
    };

    let search_roots = collect_lnk_search_roots(&search_base);
    if search_roots.is_empty() {
        return;
    }

    let mut lnk_files = Vec::new();
    for root in &search_roots {
        scan_dir_for_lnks(root, &mut lnk_files);
    }

    for lnk in lnk_files {
        let lnk_str = lnk.to_string_lossy().to_string();
        if existing_lnks.contains(&lnk_str) {
            continue;
        }
        let Ok(bytes) = fs::read(&lnk) else {
            continue;
        };
        let Some(info) = parse_lnk(&bytes) else {
            continue;
        };

        let lnk_parent = lnk.parent();
        let actual_exe = resolve_actual_exe(&search_base, &info.target_path, None)
            .or_else(|| resolve_actual_exe(&search_base, &info.relative_path, lnk_parent));
        let Some(actual_exe) = actual_exe else {
            continue;
        };
        let actual_exe_str = actual_exe.to_string_lossy().to_string();
        let desk_file = shortcut_desktop_filename(&actual_exe_str, &info.arguments);
        if existing_desktops.contains(&desk_file) {
            continue;
        }

        let base_name = lnk
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("UMU App")
            .to_string();
        let final_name = if standalone {
            format!("{base_name} (Unknown source)")
        } else {
            base_name
        };

        let icon_src = resolve_actual_exe(&search_base, &info.icon_location, lnk_parent)
            .map(|p| p.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| actual_exe_str.clone());
        let resolved_icon = extract_default_icon_for_exe(cfg, &icon_src, prefix_name)
            .or_else(|| extract_default_icon_for_exe(cfg, &actual_exe_str, prefix_name))
            .unwrap_or_else(|| cfg.shortcut_defaults.icon.clone());

        let mut shortcut = template.clone();
        shortcut.prefix = prefix_name.to_string();
        shortcut.name = final_name;
        shortcut.exe = actual_exe_str;
        shortcut.args = info.arguments;
        shortcut.icon = resolved_icon;
        shortcut.lnk_path.clone_from(&lnk_str);
        append_extra_rw_if_outside(&mut shortcut, &prefix_dir, &actual_exe);

        if save_shortcut_to_desktop(cfg, &shortcut, None).is_ok() {
            existing_lnks.insert(lnk_str);
            existing_desktops.insert(desk_file);
        }
    }
}

struct ScanCli {
    from_env: bool,
    save_only: bool,
    prefix: Option<String>,
}

fn parse_cli() -> ScanCli {
    let args: Vec<String> = env::args().collect();
    let mut cli = ScanCli {
        from_env: false,
        save_only: false,
        prefix: None,
    };
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--from-env" => cli.from_env = true,
            "--save-prefix-settings" => cli.save_only = true,
            "--prefix" if i + 1 < args.len() => {
                cli.prefix = Some(args[i + 1].clone());
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    cli
}

fn discover_prefixes(cfg: &RustHelpersConfig) -> Vec<String> {
    let mut prefixes = Vec::new();
    let Ok(entries) = fs::read_dir(cfg.umu_dir()) else {
        return prefixes;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if path.is_dir()
            && !name.starts_with('.')
            && !cfg.paths.ignored_prefix_dirs.iter().any(|x| x == &name)
        {
            prefixes.push(name);
        }
    }
    prefixes.sort();
    prefixes
}

fn main() {
    let cli = parse_cli();
    let cfg = RustHelpersConfig::load_or_exit();
    let decl = SbRunConfig::load_or_exit();

    if cli.save_only || cli.from_env {
        let prefix_name = cli
            .prefix
            .or_else(|| env::var("UMU_PREFIX_NAME").ok().filter(|s| !s.is_empty()))
            .unwrap_or_else(|| cfg.shortcut_defaults.prefix.clone());
        let base = load_prefix_settings(&cfg, &prefix_name);
        let mut template = shortcut_from_env(&cfg, &decl, base);
        template.prefix.clone_from(&prefix_name);
        let _ = save_prefix_settings(&cfg, &template);
        if cli.save_only {
            return;
        }

        let _ = Command::new("cleanup-desktop-with-umu").status();
        let desktop_dir = cfg.desktop_dir();
        let (mut existing_lnks, mut existing_desktops) = collect_existing_shortcuts(&desktop_dir);
        scan_prefix(
            &cfg,
            &prefix_name,
            &template,
            false,
            &mut existing_lnks,
            &mut existing_desktops,
        );
        return;
    }

    let _ = Command::new("cleanup-desktop-with-umu").status();
    let desktop_dir = cfg.desktop_dir();
    let (mut existing_lnks, mut existing_desktops) = collect_existing_shortcuts(&desktop_dir);

    let target_prefixes = cli
        .prefix
        .map_or_else(|| discover_prefixes(&cfg), |p| vec![p]);
    for prefix_name in target_prefixes {
        let mut template = load_prefix_settings(&cfg, &prefix_name)
            .unwrap_or_else(|| UmuShortcutData::from_defaults(&cfg));
        template.prefix.clone_from(&prefix_name);
        scan_prefix(
            &cfg,
            &prefix_name,
            &template,
            true,
            &mut existing_lnks,
            &mut existing_desktops,
        );
    }
}
