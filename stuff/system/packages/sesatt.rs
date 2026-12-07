use std::collections::BTreeMap;
use std::env;
use std::ffi::CString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::Shutdown;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

type CInt = i32;
type CLong = i64;
type CChar = i8;
type CVoid = std::ffi::c_void;

#[repr(C)]
#[derive(Copy, Clone, Default)]
struct Termios {
    iflag: u32,
    oflag: u32,
    cflag: u32,
    lflag: u32,
    line: u8,
    cc: [u8; 32],
    ispeed: u32,
    ospeed: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
struct Winsize {
    row: u16,
    col: u16,
    xpixel: u16,
    ypixel: u16,
}

impl Winsize {
    fn to_bytes(self) -> [u8; 8] {
        let mut b = [0u8; 8];
        b[0..2].copy_from_slice(&self.row.to_ne_bytes());
        b[2..4].copy_from_slice(&self.col.to_ne_bytes());
        b[4..6].copy_from_slice(&self.xpixel.to_ne_bytes());
        b[6..8].copy_from_slice(&self.ypixel.to_ne_bytes());
        b
    }

    const fn from_bytes(b: [u8; 8]) -> Self {
        Self {
            row: u16::from_ne_bytes([b[0], b[1]]),
            col: u16::from_ne_bytes([b[2], b[3]]),
            xpixel: u16::from_ne_bytes([b[4], b[5]]),
            ypixel: u16::from_ne_bytes([b[6], b[7]]),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SigSet([u64; 16]);

#[repr(C)]
struct PollFd {
    fd: CInt,
    events: i16,
    revents: i16,
}

#[link(name = "util")]
unsafe extern "C" {
    fn openpty(
        amaster: *mut CInt,
        aslave: *mut CInt,
        name: *mut CChar,
        termp: *const CVoid,
        winp: *const Winsize,
    ) -> CInt;
    fn login_tty(fd: CInt) -> CInt;
    fn fork() -> CInt;
    fn setsid() -> CInt;
    fn getpid() -> CInt;
    fn tcsetpgrp(fd: CInt, pgrp: CInt) -> CInt;
    fn _exit(status: CInt) -> !;
    fn read(fd: CInt, buf: *mut CVoid, count: usize) -> isize;
    fn write(fd: CInt, buf: *const CVoid, count: usize) -> isize;
    fn close(fd: CInt) -> CInt;
    fn tcgetattr(fd: CInt, termios_p: *mut Termios) -> CInt;
    fn tcsetattr(fd: CInt, optional_actions: CInt, termios_p: *const Termios) -> CInt;
    fn cfmakeraw(termios_p: *mut Termios);
    fn ioctl(fd: CInt, request: CLong, ...) -> CInt;
    fn signal(sig: CInt, handler: usize) -> CVoid;
    fn open(path: *const CChar, flags: CInt, ...) -> CInt;
    fn dup2(oldfd: CInt, newfd: CInt) -> CInt;
    fn isatty(fd: CInt) -> CInt;
    fn poll(fds: *mut PollFd, nfds: usize, timeout: CInt) -> CInt;
    fn inotify_init1(flags: CInt) -> CInt;
    fn inotify_add_watch(fd: CInt, pathname: *const CChar, mask: u32) -> CInt;
    fn sigemptyset(set: *mut SigSet) -> CInt;
    fn sigaddset(set: *mut SigSet, signum: CInt) -> CInt;
    fn sigprocmask(how: CInt, set: *const SigSet, oldset: *mut SigSet) -> CInt;
    fn signalfd(fd: CInt, mask: *const SigSet, flags: CInt) -> CInt;
    fn waitpid(pid: CInt, status: *mut CInt, options: CInt) -> CInt;
    fn syscall(number: CLong, ...) -> CLong;
}

const TCSANOW: CInt = 0;
const TIOCGWINSZ: CLong = 0x5413;
const TIOCSWINSZ: CLong = 0x5414;
const SIGHUP: CInt = 1;
const SIGINT: CInt = 2;
const SIGTERM: CInt = 15;
const SIGWINCH: CInt = 28;
const SIG_IGN: usize = 1;
const SIG_BLOCK: CInt = 0;
const SIG_UNBLOCK: CInt = 1;
const SIG_SETMASK: CInt = 2;
const SFD_NONBLOCK: CInt = 0x800;
const SFD_CLOEXEC: CInt = 0x8_0000;
const IN_NONBLOCK: CInt = 0x800;
const IN_CLOEXEC: CInt = 0x8_0000;
const IN_CREATE: u32 = 0x0000_0100;
const IN_MOVED_TO: u32 = 0x0000_0080;
const POLLIN: i16 = 0x0001;
const POLLERR: i16 = 0x0008;
const POLLHUP: i16 = 0x0010;
const WNOHANG: CInt = 1;
const EINTR: CInt = 4;
const O_RDWR: CInt = 2;
const SYS_PIDFD_OPEN: CLong = 434;

struct SigMaskGuard(SigSet);

impl Drop for SigMaskGuard {
    fn drop(&mut self) {
        unsafe { sigprocmask(SIG_SETMASK, &raw const self.0, std::ptr::null_mut()) };
    }
}

fn ffi_get_terminal_size() -> Winsize {
    let mut ws = Winsize::default();
    let res = unsafe { ioctl(0, TIOCGWINSZ, &raw mut ws) };
    if res == 0 && ws.col > 0 && ws.row > 0 {
        ws
    } else {
        Winsize {
            row: 24,
            col: 80,
            xpixel: 0,
            ypixel: 0,
        }
    }
}

fn ffi_set_raw_mode() -> io::Result<Termios> {
    let mut orig = Termios::default();
    if unsafe { isatty(0) } == 0 {
        return Ok(orig);
    }
    if unsafe { tcgetattr(0, &raw mut orig) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let mut raw = orig;
    unsafe { cfmakeraw(&raw mut raw) };
    if unsafe { tcsetattr(0, TCSANOW, &raw const raw) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(orig)
}

fn ffi_reset_mode(orig: &Termios) {
    if unsafe { isatty(0) } != 0 {
        unsafe {
            tcsetattr(0, TCSANOW, orig);
        }
    }
}

fn ffi_daemonize_server() {
    unsafe {
        setsid();
        signal(SIGHUP, SIG_IGN);
        let devnull = open(c"/dev/null".as_ptr(), O_RDWR);
        if devnull >= 0 {
            dup2(devnull, 0);
            dup2(devnull, 1);
            dup2(devnull, 2);
            if devnull > 2 {
                close(devnull);
            }
        }
    }
}

fn get_xdg_runtime_dir() -> PathBuf {
    match env::var("XDG_RUNTIME_DIR") {
        Ok(val) if !val.is_empty() => PathBuf::from(val),
        _ => {
            eprintln!("Error: 'XDG_RUNTIME_DIR' environment variable is not set.");
            std::process::exit(1);
        }
    }
}

fn get_sesatt_dir() -> PathBuf {
    let dir = get_xdg_runtime_dir().join("sesatt");
    if let Err(e) = fs::create_dir_all(&dir) {
        eprintln!(
            "Error: Failed to create sesatt runtime directory '{}': {}",
            dir.display(),
            e
        );
        std::process::exit(1);
    }
    dir
}

fn is_sandbox_running(app_id: &str) -> bool {
    let runtime_dir = get_xdg_runtime_dir();
    let candidates = [
        runtime_dir
            .join(".nixpak")
            .join(app_id)
            .join("runtime")
            .join("ipc.sock"),
        runtime_dir.join(".nixpak").join(app_id).join("ipc.sock"),
        runtime_dir.join("sb-run").join(app_id).join("ipc.sock"),
    ];
    for sock in &candidates {
        if sock.exists() {
            if UnixStream::connect(sock).is_ok() {
                return true;
            }
            let _ = fs::remove_file(sock);
        }
    }
    false
}

fn validate_session_name(session: &str) {
    if session.is_empty()
        || session.contains('/')
        || session.contains('\\')
        || session.contains("..")
        || session.contains('*')
        || session.contains('?')
        || session.contains('[')
        || session.contains(']')
        || session.contains(' ')
    {
        eprintln!("Error: Invalid session name. Avoid spaces and special characters.");
        std::process::exit(1);
    }
}

fn get_session_dir(session: &str) -> PathBuf {
    get_sesatt_dir().join(session)
}

fn get_sock_path(session: &str) -> PathBuf {
    get_session_dir(session).join("sesatt.sock")
}

fn get_log_path(session: &str) -> PathBuf {
    get_session_dir(session).join("sesatt.log")
}

fn pidfd_open(pid: u32) -> Option<OwnedFd> {
    let res = unsafe { syscall(SYS_PIDFD_OPEN, CLong::from(pid), 0 as CLong) };
    let fd = CInt::try_from(res).ok()?;
    (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) })
}

fn connect_with_inotify(sock_path: &Path, daemon_pid: Option<u32>) -> io::Result<UnixStream> {
    if let Ok(s) = UnixStream::connect(sock_path) {
        return Ok(s);
    }
    let Some(parent) = sock_path.parent() else {
        return UnixStream::connect(sock_path);
    };
    let Ok(c_dir) = CString::new(parent.as_os_str().as_bytes()) else {
        return UnixStream::connect(sock_path);
    };
    let ifd_raw = unsafe { inotify_init1(IN_CLOEXEC | IN_NONBLOCK) };
    if ifd_raw < 0 {
        return UnixStream::connect(sock_path);
    }
    let ifd = unsafe { OwnedFd::from_raw_fd(ifd_raw) };
    let wd = unsafe { inotify_add_watch(ifd.as_raw_fd(), c_dir.as_ptr(), IN_CREATE | IN_MOVED_TO) };
    if wd < 0 {
        return UnixStream::connect(sock_path);
    }
    let pidfd = daemon_pid.and_then(pidfd_open);

    loop {
        match UnixStream::connect(sock_path) {
            Ok(s) => return Ok(s),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }

        let mut pfds = [
            PollFd {
                fd: ifd.as_raw_fd(),
                events: POLLIN,
                revents: 0,
            },
            PollFd {
                fd: pidfd.as_ref().map_or(-1, AsRawFd::as_raw_fd),
                events: POLLIN,
                revents: 0,
            },
        ];
        let nfds = if pidfd.is_some() { 2 } else { 1 };
        let res = unsafe { poll(pfds.as_mut_ptr(), nfds, -1) };
        if res < 0 {
            if io::Error::last_os_error().raw_os_error() == Some(EINTR) {
                continue;
            }
            return UnixStream::connect(sock_path);
        }
        if (pfds[0].revents & POLLIN) != 0 {
            let mut buf = [0u8; 1024];
            while unsafe { read(ifd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) } > 0 {}
            if let Ok(s) = UnixStream::connect(sock_path) {
                return Ok(s);
            }
        }
        if pidfd.is_some() && (pfds[1].revents & (POLLIN | POLLERR | POLLHUP)) != 0 {
            return UnixStream::connect(sock_path);
        }
    }
}

fn has_active_scope(session: &str) -> bool {
    let pattern1 = format!("app-sesatt-{session}-*.scope");
    let pattern2 = format!("app-*sesatt*{session}-*.scope");

    if let Ok(output) = Command::new("systemctl")
        .args([
            "--user",
            "list-units",
            "--plain",
            "--no-legend",
            "--state=active",
            &pattern1,
            &pattern2,
        ])
        .output()
    {
        !output.stdout.is_empty()
    } else {
        false
    }
}

fn handle_internal_daemon(args: &[String]) -> bool {
    if args.len() >= 4 && args[1] == "--daemon" {
        let session = &args[2];
        validate_session_name(session);
        let cmd_args = &args[3..];
        let sock_path = get_sock_path(session);
        let log_path = get_log_path(session);
        let ws = ffi_get_terminal_size();
        run_daemon_server(session, sock_path, &log_path, cmd_args, ws);
        return true;
    }
    false
}

fn handle_get_nvim(args: &[String]) -> bool {
    if args.len() >= 3 && args[1] == "--get-nvim" {
        let session = &args[2];
        validate_session_name(session);
        let sock_path = get_sock_path(session);
        if let Ok(mut stream) = UnixStream::connect(&sock_path) {
            let _ = stream.write_all(&[0x03]);
            let mut buf = Vec::new();
            let _ = (&mut stream).take(4096).read_to_end(&mut buf);
            if !buf.is_empty() {
                let nvim_str = String::from_utf8_lossy(&buf);
                print!("{nvim_str}");
            }
        }
        return true;
    }
    false
}

fn handle_editor_mode(args: &[String]) {
    if !args.is_empty()
        && (args[0].ends_with("sesatt-editor") || (args.len() >= 2 && args[1] == "--editor"))
    {
        let editor_args: &[String] = if args.len() >= 2 && args[1] == "--editor" {
            &args[2..]
        } else {
            &args[1..]
        };

        let target_nvim = if env::var("INSIDE_SESATT").as_deref() == Ok("1") {
            env::var("SESATT_SESSION").map_or_else(
                |_| env::var("NVIM").unwrap_or_default(),
                |session| {
                    validate_session_name(&session);
                    let sock_path = get_sock_path(&session);
                    UnixStream::connect(&sock_path).map_or_else(
                        |_| env::var("NVIM").unwrap_or_default(),
                        |mut stream| {
                            let _ = stream.write_all(&[0x03]);
                            let mut buf = Vec::new();
                            let _ = (&mut stream).take(4096).read_to_end(&mut buf);
                            if buf.is_empty() {
                                env::var("NVIM").unwrap_or_default()
                            } else {
                                String::from_utf8_lossy(&buf).to_string()
                            }
                        },
                    )
                },
            )
        } else {
            env::var("NVIM").unwrap_or_default()
        };

        let mut cmd = if target_nvim.is_empty() {
            Command::new("nvim")
        } else {
            let mut c = Command::new("nvr");
            c.arg("--servername").arg(&target_nvim);
            c.arg("--remote-tab-wait");
            c.arg("+setlocal bufhidden=wipe");
            c
        };
        for a in editor_args {
            cmd.arg(a);
        }
        let err = cmd.exec();
        eprintln!("Error launching editor: {err}");
        std::process::exit(1);
    }
}

fn forward_to_sandbox(
    session: &str,
    cmd_args: &[String],
    detach_mode: bool,
    sock_path: &Path,
    log_path: &Path,
) -> io::Result<()> {
    let mut sb_cmd = Command::new("sb-run");
    sb_cmd.arg("--id").arg(session);
    sb_cmd.arg("--");
    sb_cmd.arg("sesatt");
    sb_cmd.arg("-d");
    sb_cmd.arg(session);
    for arg in cmd_args {
        sb_cmd.arg(arg);
    }

    let status = sb_cmd.status()?;
    if !status.success() {
        eprintln!("Error: Failed to launch sesatt inside sandbox '{session}'.");
        std::process::exit(1);
    }

    if detach_mode {
        println!("Started session '{session}' in sandbox in detached mode.");
        return Ok(());
    }

    attach_session(sock_path, log_path, None)
}

fn resolve_daemon_args(args: &[String], session_idx: usize) -> Vec<String> {
    if args.len() > session_idx + 1 {
        args[session_idx + 1..].to_vec()
    } else {
        match env::var("SHELL") {
            Ok(s) if !s.is_empty() => vec![s],
            _ => {
                eprintln!("Error: 'SHELL' environment variable is not set.");
                std::process::exit(1);
            }
        }
    }
}

fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().collect();

    if handle_internal_daemon(&args) {
        return Ok(());
    }

    if handle_get_nvim(&args) {
        return Ok(());
    }

    handle_editor_mode(&args);

    if args.len() < 2 {
        print_help();
        return Ok(());
    }

    match args[1].as_str() {
        "-h" | "--help" => {
            print_help();
            return Ok(());
        }
        "-l" | "--list" => {
            list_sessions();
            return Ok(());
        }
        "-c" | "--clean" | "--prune" => {
            clean_dead_sessions();
            return Ok(());
        }
        "-k" | "--kill" => {
            if args.len() < 3 {
                eprintln!("Error: Missing session name to kill.");
                std::process::exit(1);
            }
            kill_session(&args[2]);
            return Ok(());
        }
        _ => {}
    }

    let mut detach_mode = false;
    let mut session_idx = 1;

    if args[1] == "-d" || args[1] == "--detach" {
        detach_mode = true;
        session_idx = 2;
        if args.len() <= session_idx {
            eprintln!("Error: Missing session name after {}.", args[1]);
            std::process::exit(1);
        }
    }

    let session = &args[session_idx];
    validate_session_name(session);

    let sock_path = get_sock_path(session);
    let log_path = get_log_path(session);

    if sock_path.exists() {
        if UnixStream::connect(&sock_path).is_ok() {
            if detach_mode {
                println!("Session '{session}' already exists and is active.");
                return Ok(());
            }
            return attach_session(&sock_path, &log_path, None);
        }
        let _ = fs::remove_file(&sock_path);
    }

    let is_sandbox = is_sandbox_running(session);

    if is_sandbox {
        let cmd_args = if args.len() > session_idx + 1 {
            args[session_idx + 1..].to_vec()
        } else {
            vec!["/run/current-system/sw/bin/zsh".to_string()]
        };

        return forward_to_sandbox(session, &cmd_args, detach_mode, &sock_path, &log_path);
    }

    if log_path.exists() && args.len() == session_idx + 1 && !detach_mode {
        dump_scrollback(&log_path)?;
        println!("\n--- Process finished. Log preserved above. ---");
        return Ok(());
    }

    let daemon_args = resolve_daemon_args(&args, session_idx);

    let daemon_pid = spawn_daemon(session, &daemon_args);

    if detach_mode {
        if connect_with_inotify(&sock_path, Some(daemon_pid)).is_err()
            && let Ok(pid_i32) = CInt::try_from(daemon_pid)
        {
            let mut status: CInt = 0;
            if unsafe { waitpid(pid_i32, &raw mut status, WNOHANG) } == pid_i32 && status != 0 {
                eprintln!("Error: Failed to start session '{session}'.");
                std::process::exit(1);
            }
        }
        println!("Started session '{session}' in detached mode.");
        return Ok(());
    }

    attach_session(&sock_path, &log_path, Some(daemon_pid))
}

fn print_help() {
    println!("sesatt - Lightweight native-scroll background session manager\n");
    println!("USAGE:");
    println!("  sesatt [OPTION] <SESSION_NAME> [COMMAND...]");
    println!("  sesatt [OPTION]\n");
    println!("ARGUMENTS:");
    println!("  <SESSION_NAME>       Name of the session to create or attach to");
    println!("  [COMMAND...]         Command to execute in a new session (defaults to $SHELL)\n");
    println!("OPTIONS:");
    println!("  -d, --detach         Start session in detached mode (do not attach)");
    println!("  -l, --list           List all background sessions (active and dead)");
    println!("  -c, --clean          Remove log and socket files for all dead sessions");
    println!("  -k, --kill <SESSION> Terminate specified session and its systemd scope");
    println!("  -h, --help           Print help information\n");
    println!("DETACH KEY:");
    println!(
        "  Ctrl + \\             Detach from session (leaves command running in background)\n"
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SessionStatus {
    Active,
    SandboxOnDemand,
    Dead,
}

fn get_all_sessions() -> Vec<(String, SessionStatus)> {
    let dir = get_sesatt_dir();
    let mut sessions_map = BTreeMap::new();

    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir()
                && let Some(name) = path.file_name().and_then(|s| s.to_str())
            {
                let sock_path = path.join("sesatt.sock");
                let status = if sock_path.exists() && UnixStream::connect(&sock_path).is_ok() {
                    SessionStatus::Active
                } else {
                    SessionStatus::Dead
                };
                sessions_map.insert(name.to_string(), status);
            }
        }
    }

    let runtime_dir = get_xdg_runtime_dir();
    for base_dir in &[runtime_dir.join(".nixpak"), runtime_dir.join("sb-run")] {
        if let Ok(entries) = fs::read_dir(base_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir()
                    && let Some(name) = path.file_name().and_then(|s| s.to_str())
                {
                    match sessions_map.get(name) {
                        Some(SessionStatus::Active) => {}
                        _ => {
                            if is_sandbox_running(name) {
                                sessions_map
                                    .insert(name.to_string(), SessionStatus::SandboxOnDemand);
                            }
                        }
                    }
                }
            }
        }
    }

    sessions_map.into_iter().collect()
}

fn list_sessions() {
    let sessions = get_all_sessions();
    if sessions.is_empty() {
        println!("No sesatt sessions found.");
        return;
    }

    for (name, status) in sessions {
        match status {
            SessionStatus::Active => println!("• {name} (active)"),
            SessionStatus::SandboxOnDemand => println!("• {name} (sandbox, on-demand)"),
            SessionStatus::Dead => println!("• {name} (dead)"),
        }
    }
}

fn clean_dead_sessions() {
    let sessions = get_all_sessions();
    let mut cleaned_count = 0;

    for (name, status) in sessions {
        if status == SessionStatus::Dead {
            let _ = fs::remove_file(get_sock_path(&name));
            let _ = fs::remove_file(get_log_path(&name));
            if !is_sandbox_running(&name) {
                let _ = fs::remove_dir_all(get_session_dir(&name));
            }
            println!("Cleaned dead session '{name}'.");
            cleaned_count += 1;
        }
    }

    if cleaned_count == 0 {
        println!("No dead sessions found to clean.");
    }
}

fn kill_session(session: &str) {
    validate_session_name(session);
    let session_dir = get_session_dir(session);

    let dir_exists = session_dir.exists();
    let scope_active = has_active_scope(session);

    if !dir_exists && !scope_active {
        eprintln!("Error: Session '{session}' does not exist.");
        std::process::exit(1);
    }

    let pattern1 = format!("app-sesatt-{session}-*.scope");
    let pattern2 = format!("app-*sesatt*{session}-*.scope");

    let _ = Command::new("systemctl")
        .args(["--user", "stop", &pattern1, &pattern2])
        .stderr(Stdio::null())
        .status();

    let _ = fs::remove_file(get_sock_path(session));
    let _ = fs::remove_file(get_log_path(session));
    if !is_sandbox_running(session) {
        let _ = fs::remove_dir_all(&session_dir);
    }
    println!("Session '{session}' terminated.");
}

fn send_resize_pkt(stream: &mut UnixStream, ws: Winsize) -> io::Result<()> {
    let mut pkt = Vec::with_capacity(9);
    pkt.push(0x01);
    pkt.extend_from_slice(&ws.to_bytes());
    stream.write_all(&pkt)
}

fn send_nvim_pkt(stream: &mut UnixStream) -> io::Result<()> {
    if let Ok(nvim) = env::var("NVIM")
        && !nvim.is_empty()
    {
        let bytes = nvim.as_bytes();
        let len = u16::try_from(bytes.len().min(usize::from(u16::MAX))).unwrap_or(0);
        let mut pkt = Vec::with_capacity(3 + usize::from(len));
        pkt.push(0x02);
        pkt.extend_from_slice(&len.to_be_bytes());
        pkt.extend_from_slice(&bytes[..len as usize]);
        return stream.write_all(&pkt);
    }
    Ok(())
}

fn spawn_winch_watcher(mut stream_winch: UnixStream, initial_ws: Winsize) -> Option<SigMaskGuard> {
    let mut mask = SigSet([0u64; 16]);
    let mut old_mask = SigSet([0u64; 16]);
    unsafe {
        sigemptyset(&raw mut mask);
        sigaddset(&raw mut mask, SIGWINCH);
        if sigprocmask(SIG_BLOCK, &raw const mask, &raw mut old_mask) != 0 {
            return None;
        }
    }
    let guard = SigMaskGuard(old_mask);
    let sfd_raw = unsafe { signalfd(-1, &raw const mask, SFD_CLOEXEC) };
    if sfd_raw < 0 {
        return Some(guard);
    }
    let sig_fd = unsafe { OwnedFd::from_raw_fd(sfd_raw) };

    thread::spawn(move || {
        let mut last_ws = initial_ws;
        let mut buf = [0u8; 128];
        loop {
            let n = unsafe { read(sig_fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                if n < 0 && io::Error::last_os_error().raw_os_error() == Some(EINTR) {
                    continue;
                }
                break;
            }
            let cur_ws = ffi_get_terminal_size();
            if cur_ws != last_ws {
                last_ws = cur_ws;
                if send_resize_pkt(&mut stream_winch, cur_ws).is_err() {
                    break;
                }
            }
        }
    });

    Some(guard)
}

fn attach_session(sock_path: &Path, log_path: &Path, daemon_pid: Option<u32>) -> io::Result<()> {
    let mut stream = match connect_with_inotify(sock_path, daemon_pid) {
        Ok(s) => s,
        Err(e) => {
            if log_path.exists() {
                let _ = dump_scrollback(log_path);
            }
            eprintln!("\nError: Could not connect to session socket: {e}");
            std::process::exit(1);
        }
    };

    let ws = ffi_get_terminal_size();
    send_resize_pkt(&mut stream, ws)?;
    send_nvim_pkt(&mut stream)?;

    let mut stream_stdin = stream.try_clone()?;
    let stream_winch = stream.try_clone()?;

    let orig_termios = ffi_set_raw_mode()?;
    let _winch_guard = spawn_winch_watcher(stream_winch, ws);

    thread::spawn(move || {
        let mut stdin = io::stdin();
        let mut buf = [0u8; 1024];
        loop {
            let n = match stdin.read(&mut buf) {
                Ok(n) if n > 0 => n,
                _ => break,
            };
            let chunk = &buf[..n];

            if chunk.contains(&0x1c) {
                ffi_reset_mode(&orig_termios);
                println!("\n[sesatt: detached session]");
                std::process::exit(0);
            }

            let Ok(len) = u16::try_from(chunk.len()) else {
                continue;
            };
            let mut pkt = Vec::with_capacity(3 + chunk.len());
            pkt.push(0x00);
            pkt.extend_from_slice(&len.to_be_bytes());
            pkt.extend_from_slice(chunk);

            if stream_stdin.write_all(&pkt).is_err() {
                break;
            }
        }
    });

    let mut buf = [0u8; 4096];
    let mut stdout = io::stdout();
    loop {
        let n = stream.read(&mut buf)?;
        if n == 0 {
            break;
        }
        stdout.write_all(&buf[..n])?;
        stdout.flush()?;
    }

    ffi_reset_mode(&orig_termios);
    println!("\n[sesatt: session finished]");
    Ok(())
}

fn get_tail_bytes(path: &Path, max_bytes: u64, max_lines: usize) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let start = len.saturating_sub(max_bytes);
    file.seek(SeekFrom::Start(start))?;

    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;

    if bytes.is_empty() {
        return Ok(bytes);
    }

    let mut lines_count = 0;
    let mut start_idx = 0;

    for (i, &b) in bytes.iter().enumerate().rev() {
        if b == b'\n' {
            lines_count += 1;
            if lines_count == max_lines {
                start_idx = i + 1;
                break;
            }
        }
    }
    Ok(bytes[start_idx..].to_vec())
}

fn dump_scrollback(log_path: &Path) -> io::Result<()> {
    if log_path.exists()
        && let Ok(bytes) = get_tail_bytes(log_path, 256 * 1024, 3000)
        && !bytes.is_empty()
    {
        io::stdout().write_all(&bytes)?;
        io::stdout().flush()?;
    }
    Ok(())
}

fn spawn_daemon(session: &str, cmd_args: &[String]) -> u32 {
    let session_dir = get_session_dir(session);
    if let Err(e) = fs::create_dir_all(&session_dir) {
        eprintln!("Error: Failed to create session directory: {e}");
        std::process::exit(1);
    }

    let sock_path = get_sock_path(session);
    let log_path = get_log_path(session);

    let _ = fs::remove_file(&sock_path);
    let _ = File::create(&log_path);

    let exe = match env::current_exe() {
        Ok(path) => path,
        Err(e) => {
            eprintln!("Error: Failed to resolve current executable path: {e}");
            std::process::exit(1);
        }
    };

    // Probe if app2unit can connect to systemd bus in this environment
    let app2unit_works = Command::new("app2unit")
        .arg("true")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());

    let mut app = if app2unit_works {
        let mut cmd = Command::new("app2unit");
        cmd.arg("-t").arg("scope");
        cmd.arg("-x");
        cmd.arg("-a").arg(format!("sesatt-{session}"));
        cmd.arg("--");
        cmd.arg(&exe);
        cmd
    } else {
        Command::new(&exe)
    };

    app.arg("--daemon");
    app.arg(session);
    for arg in cmd_args {
        app.arg(arg);
    }

    match app.spawn() {
        Ok(child) => child.id(),
        Err(e) => {
            eprintln!("Error: Failed to spawn daemon process: {e}");
            std::process::exit(1);
        }
    }
}

fn handle_daemon_client(
    mut s: UnixStream,
    master_fd: CInt,
    clients: &Arc<Mutex<Vec<UnixStream>>>,
    latest_nvim: &Arc<Mutex<String>>,
    log_path: &Path,
) {
    let mut tag = [0u8; 1];
    if s.read_exact(&mut tag).is_err() {
        return;
    }

    if tag[0] == 0x03 {
        if let Ok(guard) = latest_nvim.lock() {
            let _ = s.write_all(guard.as_bytes());
            let _ = s.flush();
        }
        let _ = s.shutdown(Shutdown::Both);
        return;
    }

    if let Ok(bytes) = get_tail_bytes(log_path, 256 * 1024, 3000)
        && !bytes.is_empty()
    {
        let _ = s.write_all(&bytes);
        let _ = s.flush();
    }

    let Ok(s_clone) = s.try_clone() else {
        return;
    };

    if let Ok(mut guard) = clients.lock() {
        guard.push(s_clone);
    }

    let mut my_nvim = String::new();
    let mut current_tag = tag[0];
    loop {
        match current_tag {
            0x00 => {
                let mut len_buf = [0u8; 2];
                if s.read_exact(&mut len_buf).is_err() {
                    break;
                }
                let len = usize::from(u16::from_be_bytes(len_buf));
                let mut data_buf = vec![0u8; len];
                if s.read_exact(&mut data_buf).is_err() {
                    break;
                }

                if !my_nvim.is_empty()
                    && let Ok(mut guard) = latest_nvim.lock()
                {
                    (*guard).clone_from(&my_nvim);
                }

                unsafe {
                    write(master_fd, data_buf.as_ptr().cast::<CVoid>(), len);
                }
            }
            0x01 => {
                let mut ws_buf = [0u8; 8];
                if s.read_exact(&mut ws_buf).is_err() {
                    break;
                }
                let client_ws = Winsize::from_bytes(ws_buf);
                unsafe {
                    ioctl(master_fd, TIOCSWINSZ, &raw const client_ws);
                }
            }
            0x02 => {
                let mut len_buf = [0u8; 2];
                if s.read_exact(&mut len_buf).is_err() {
                    break;
                }
                let len = usize::from(u16::from_be_bytes(len_buf));
                let mut str_buf = vec![0u8; len];
                if s.read_exact(&mut str_buf).is_err() {
                    break;
                }
                if let Ok(nvim_str) = String::from_utf8(str_buf) {
                    my_nvim.clone_from(&nvim_str);
                    if let Ok(mut guard) = latest_nvim.lock() {
                        *guard = nvim_str;
                    }
                }
            }
            _ => break,
        }

        let mut next_tag = [0u8; 1];
        if s.read_exact(&mut next_tag).is_err() {
            break;
        }
        current_tag = next_tag[0];
    }
}

fn setup_daemon_signalfd() -> (SigSet, Option<OwnedFd>) {
    let mut mask = SigSet([0u64; 16]);
    unsafe {
        sigemptyset(&raw mut mask);
        sigaddset(&raw mut mask, SIGTERM);
        sigaddset(&raw mut mask, SIGINT);
        if sigprocmask(SIG_BLOCK, &raw const mask, std::ptr::null_mut()) != 0 {
            return (mask, None);
        }
        let fd = signalfd(-1, &raw const mask, SFD_CLOEXEC | SFD_NONBLOCK);
        if fd < 0 {
            return (mask, None);
        }
        (mask, Some(OwnedFd::from_raw_fd(fd)))
    }
}

fn run_daemon_server(
    session: &str,
    sock_path: PathBuf,
    log_path: &Path,
    cmd_args: &[String],
    ws: Winsize,
) {
    ffi_daemonize_server();

    let (sig_mask, sig_fd) = setup_daemon_signalfd();
    let tmp_sock = sock_path.with_extension(format!("sock.tmp.{}", std::process::id()));
    let _ = fs::remove_file(&tmp_sock);
    let Ok(listener) = UnixListener::bind(&tmp_sock) else {
        std::process::exit(1);
    };
    if fs::rename(&tmp_sock, &sock_path).is_err() {
        let _ = fs::remove_file(&tmp_sock);
        std::process::exit(1);
    }
    let Ok(opened_log) = OpenOptions::new().create(true).append(true).open(log_path) else {
        let _ = fs::remove_file(&sock_path);
        std::process::exit(1);
    };
    let log_file = Arc::new(opened_log);

    let mut master_fd: CInt = -1;
    let mut slave_fd: CInt = -1;
    if unsafe {
        openpty(
            &raw mut master_fd,
            &raw mut slave_fd,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &raw const ws,
        )
    } != 0
    {
        let _ = fs::remove_file(&sock_path);
        std::process::exit(1);
    }

    let pid = unsafe { fork() };
    if pid < 0 {
        unsafe {
            close(master_fd);
            close(slave_fd);
        }
        let _ = fs::remove_file(&sock_path);
        std::process::exit(1);
    }
    if pid == 0 {
        unsafe {
            sigprocmask(SIG_UNBLOCK, &raw const sig_mask, std::ptr::null_mut());
            close(master_fd);
            login_tty(slave_fd);

            let pgrp = getpid();
            tcsetpgrp(0, pgrp);
        }

        let mut child_cmd = Command::new(&cmd_args[0]);
        if cmd_args.len() > 1 {
            child_cmd.args(&cmd_args[1..]);
        }

        child_cmd.env("INSIDE_SESATT", "1");
        child_cmd.env("SESATT_SESSION", session);

        let err = child_cmd.exec();
        eprintln!("Error executing command: {err}");
        unsafe {
            _exit(1);
        }
    }

    unsafe {
        close(slave_fd);
    }

    let clients: Arc<Mutex<Vec<UnixStream>>> = Arc::new(Mutex::new(Vec::new()));
    let latest_nvim: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));

    let clients_clone = Arc::clone(&clients);
    let log_path_buf = log_path.to_path_buf();

    thread::spawn(move || {
        for s in listener.incoming().flatten() {
            let latest_nvim_inner = Arc::clone(&latest_nvim);
            let clients_inner = Arc::clone(&clients_clone);
            let log_path_inner = log_path_buf.clone();

            thread::spawn(move || {
                handle_daemon_client(
                    s,
                    master_fd,
                    &clients_inner,
                    &latest_nvim_inner,
                    &log_path_inner,
                );
            });
        }
    });

    let sig_raw = sig_fd.as_ref().map_or(-1, AsRawFd::as_raw_fd);
    let got_signal = pump_daemon_pty(master_fd, sig_raw, &log_file, &clients);

    unsafe {
        close(master_fd);
        let mut status: CInt = 0;
        waitpid(pid, &raw mut status, if got_signal { WNOHANG } else { 0 });
    }
    let _ = fs::remove_file(sock_path);
}

fn pump_daemon_pty(
    master_fd: CInt,
    sig_raw: CInt,
    log_file: &File,
    clients: &Mutex<Vec<UnixStream>>,
) -> bool {
    let mut buf = [0u8; 4096];
    loop {
        let mut pfds = [
            PollFd {
                fd: master_fd,
                events: POLLIN,
                revents: 0,
            },
            PollFd {
                fd: sig_raw,
                events: POLLIN,
                revents: 0,
            },
        ];
        let res = unsafe { poll(pfds.as_mut_ptr(), pfds.len(), -1) };
        if res < 0 {
            if io::Error::last_os_error().raw_os_error() == Some(EINTR) {
                continue;
            }
            return false;
        }
        if sig_raw >= 0 && (pfds[1].revents & POLLIN) != 0 {
            let mut sbuf = [0u8; 128];
            while unsafe { read(sig_raw, sbuf.as_mut_ptr().cast(), sbuf.len()) } > 0 {}
            return true;
        }
        if (pfds[0].revents & POLLIN) != 0 {
            let n = unsafe { read(master_fd, buf.as_mut_ptr().cast::<CVoid>(), buf.len()) };
            if n <= 0 {
                return false;
            }
            let chunk = &buf[..n.cast_unsigned()];

            let _ = (&*log_file).write_all(chunk);

            if let Ok(mut guard) = clients.lock() {
                guard.retain_mut(|c| c.write_all(chunk).is_ok());
            }
        } else if (pfds[0].revents & (POLLHUP | POLLERR)) != 0 {
            return false;
        }
    }
}
