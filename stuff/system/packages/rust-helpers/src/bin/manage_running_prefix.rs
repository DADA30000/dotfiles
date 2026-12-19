use gtk4::prelude::*;
use std::env;
use std::fmt::Write as _;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use system_ui_helpers::{RustHelpersConfig, apply_clean_theme};

unsafe extern "C" {
    fn getuid() -> u32;
}

fn runtime_dir() -> String {
    let uid = unsafe { getuid() };
    env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| format!("/run/user/{uid}"))
}

fn systemd_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        if byte == b'/' {
            out.push('-');
        } else if byte.is_ascii_alphanumeric() || matches!(byte, b':' | b'_' | b'.') {
            out.push(byte as char);
        } else {
            let _ = write!(out, "\\x{byte:02x}");
        }
    }
    out
}

fn matches_scope_pattern(unit: &str, pattern: &str) -> bool {
    if let Some((head, tail)) = pattern.split_once('*') {
        unit.len() >= head.len() + tail.len() && unit.starts_with(head) && unit.ends_with(tail)
    } else {
        unit == pattern
    }
}

fn find_running_prefix_scopes(cfg: &RustHelpersConfig, prefix: &str) -> Vec<String> {
    let escaped = systemd_escape(prefix);
    let pattern = cfg.scope_unit_name(&escaped);
    let Ok(output) = Command::new(&cfg.bins.systemctl)
        .args([
            "--user",
            "list-units",
            "--type=scope",
            "--state=active,activating,deactivating",
            "--plain",
            "--no-legend",
        ])
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .filter(|unit| matches_scope_pattern(unit, &pattern))
        .map(str::to_owned)
        .collect()
}

fn sandbox_app_id(prefix: &str) -> String {
    let raw = format!("umu-{prefix}");
    if raw.contains('.') {
        raw
    } else {
        format!("org.nixpak.{raw}")
    }
}

fn sandbox_ipc_sock(prefix: &str) -> PathBuf {
    PathBuf::from(format!(
        "{}/.nixpak/{}/runtime/ipc.sock",
        runtime_dir(),
        sandbox_app_id(prefix)
    ))
}

fn is_sandbox_ipc_alive(prefix: &str) -> bool {
    UnixStream::connect(sandbox_ipc_sock(prefix)).is_ok()
}

fn is_prefix_running(cfg: &RustHelpersConfig, prefix: &str) -> bool {
    if is_sandbox_ipc_alive(prefix) {
        return true;
    }
    if !find_running_prefix_scopes(cfg, prefix).is_empty() {
        return true;
    }

    let pfx_mount = cfg.prefix_mount_path(&runtime_dir(), prefix);
    if let Ok(status) = Command::new(&cfg.bins.mountpoint)
        .arg("-q")
        .arg(&pfx_mount)
        .status()
        && status.success()
    {
        return true;
    }

    false
}

fn stop_prefix(cfg: &RustHelpersConfig, prefix: &str) {
    let units = find_running_prefix_scopes(cfg, prefix);
    if !units.is_empty() {
        Command::new(&cfg.bins.systemctl)
            .args(["--user", "stop"])
            .args(&units)
            .status()
            .ok();
    }

    let pfx_mount = cfg.prefix_mount_path(&runtime_dir(), prefix);
    if let Ok(status) = Command::new(&cfg.bins.mountpoint)
        .arg("-q")
        .arg(&pfx_mount)
        .status()
        && status.success()
    {
        Command::new(&cfg.bins.umount)
            .arg("-l")
            .arg(&pfx_mount)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .ok();
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        eprintln!("Usage: manage-running-prefix <prefix_name>");
        std::process::exit(0);
    }
    let prefix = args[1].clone();
    let cfg = RustHelpersConfig::load_or_exit();

    if !is_prefix_running(&cfg, &prefix) {
        std::process::exit(0);
    }

    gtk4::init().expect("GTK4 init failed");
    apply_clean_theme();
    let main_loop = glib::MainLoop::new(None, false);

    let win = gtk4::Window::builder()
        .title("Префикс уже запущен - UMU")
        .default_width(500)
        .resizable(false)
        .build();

    let vbox = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    vbox.set_margin_top(16);
    vbox.set_margin_bottom(16);
    vbox.set_margin_start(16);
    vbox.set_margin_end(16);
    win.set_child(Some(&vbox));

    let lbl_msg = gtk4::Label::builder()
        .label(format!(
            "<b>Префикс '{prefix}' сейчас работает!</b>\n\nВ данный момент префикс используется другим процессом.\nВы можете завершить его, запустить ещё один процесс в работающем префиксе или прервать запуск."
        ))
        .use_markup(true)
        .xalign(0.0)
        .wrap(true)
        .build();
    vbox.append(&lbl_msg);

    let bbox = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    bbox.set_halign(gtk4::Align::End);
    bbox.set_margin_top(8);

    let btn_launch = gtk4::Button::with_label("Запустить в префиксе");
    let btn_stop = gtk4::Button::with_label("Закрыть префикс");
    btn_stop.add_css_class("destructive-action");
    let btn_cancel = gtk4::Button::with_label("Прервать запуск");

    bbox.append(&btn_cancel);
    bbox.append(&btn_launch);
    bbox.append(&btn_stop);
    vbox.append(&bbox);

    let p_stop = prefix.clone();
    let cfg_stop = cfg;
    btn_stop.connect_clicked(move |_| {
        stop_prefix(&cfg_stop, &p_stop);
        Command::new(&cfg_stop.bins.notify_send)
            .args([
                "Префикс закрыт",
                &format!("Работа префикса '{p_stop}' завершена"),
            ])
            .spawn()
            .ok();
        std::process::exit(0);
    });

    let ml_launch = main_loop.clone();
    let p_launch = prefix;
    btn_launch.connect_clicked(move |_| {
        let code = if is_sandbox_ipc_alive(&p_launch) {
            2
        } else {
            3
        };
        ml_launch.quit();
        std::process::exit(code);
    });

    let ml_cancel = main_loop.clone();
    btn_cancel.connect_clicked(move |_| {
        ml_cancel.quit();
        std::process::exit(1);
    });

    let ml_win = main_loop.clone();
    win.connect_close_request(move |_| {
        ml_win.quit();
        std::process::exit(1);
    });

    win.present();
    main_loop.run();
}
