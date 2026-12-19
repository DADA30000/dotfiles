use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::env;
use std::ffi::{CString, c_void};
use std::fmt::Write as _;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::io::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd, RawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio, exit};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

macro_rules! safe_println {
    ($($arg:tt)*) => {{
        let _ = writeln!(std::io::stdout().lock(), $($arg)*);
    }};
}

macro_rules! safe_eprintln {
    ($($arg:tt)*) => {{
        let _ = writeln!(std::io::stderr().lock(), $($arg)*);
    }};
}

const IPC_MAGIC: [u8; 4] = *b"SBEX";
const IPC_VERSION: u16 = 1;

const MSG_EXEC_REQUEST: u16 = 1;
const MSG_WINSIZE: u16 = 2;
const MSG_SIGNAL: u16 = 3;
const MSG_EXIT_RESPONSE: u16 = 4;

const FLAG_WAIT_EXIT: u32 = 1 << 0;
const FLAG_IS_TTY: u32 = 1 << 1;
const FLAG_HELPER: u32 = 1 << 2;
const FLAG_SECCOMP: u32 = 1 << 3;

const SOL_SOCKET: i32 = 1;
const SCM_RIGHTS: i32 = 1;

const SUBSYS_GPU: u32 = 1 << 0;
const SUBSYS_GAMEPAD: u32 = 1 << 1;

const CFG_TMPFS: u32 = 1 << 0;
const CFG_DBUS: u32 = 1 << 1;
const CFG_SHARE_PID: u32 = 1 << 2;
const CFG_IS_CLI: u32 = 1 << 3;
const CFG_LANDLOCK: u32 = 1 << 4;
const CFG_SHARE_IPC: u32 = 1 << 5;
const CFG_PORTALS: u32 = 1 << 6;
const CFG_USE_VPNIFY: u32 = 1 << 7;
const CFG_SYSTEM_DBUS: u32 = 1 << 8;
const CFG_FLATPAK_INFO: u32 = 1 << 9;
const CFG_SECCOMP: u32 = 1 << 11;
const CFG_EDIT_SINGBOX: u32 = 1 << 12;
const CFG_SECCOMP_LIST: u32 = 1 << 13;
const CFG_EDIT_SECCOMP: u32 = 1 << 14;
const CFG_HELPER_REQ: u32 = 1 << 15;
const CFG_VERBOSE: u32 = 1 << 16;
const CFG_FLATPAK_PORTAL: u32 = 1 << 17;

const CLI_ENV_WAYLAND: u8 = 1 << 0;
const CLI_ENV_X11: u8 = 1 << 1;
const CLI_ENV_DBUS: u8 = 1 << 2;
const CLI_ENV_SYS_DBUS: u8 = 1 << 3;

const CLONE_NEWIPC: i32 = 0x0800_0000;
const CLONE_NEWNET: i32 = 0x4000_0000;
const CLONE_NEWUSER: i32 = 0x1000_0000;
const MFD_CLOEXEC: u32 = 1;
const MSG_CMSG_CLOEXEC: i32 = 0x4000_0000;
const O_RDONLY: i32 = 0;
const O_RDWR: i32 = 2;
const O_NONBLOCK: i32 = 0x800;
const O_NOFOLLOW: i32 = 0x2_0000;
const O_CLOEXEC: i32 = 0x8_0000;
const O_PATH: i32 = 0x20_0000;
const F_DUPFD_CLOEXEC: i32 = 1030;
const F_SETFD: i32 = 2;
const F_GETFL: i32 = 3;
const F_SETFL: i32 = 4;
const FD_CLOEXEC: i32 = 1;
const PR_SET_NAME: i32 = 15;
const WNOHANG: i32 = 1;
const RLIMIT_CORE: i32 = 4;
const WATCHDOG_DISARM_BYTE: u8 = b'D';

const TIOCGWINSZ: usize = 0x5413;
const SYS_PIDFD_OPEN: i64 = 434;
const SYS_CLOSE_RANGE: i64 = 436;
const SO_PEERCRED: i32 = 17;
const EPOLL_CTL_ADD: i32 = 1;
const EPOLL_CTL_DEL: i32 = 2;
const EPOLL_CTL_MOD: i32 = 3;
const EPOLLIN: u32 = 1;
const EPOLLPRI: u32 = 0x0002;
const EPOLLOUT: u32 = 0x0004;
const EPOLLERR: u32 = 0x0008;
const EPOLLHUP: u32 = 0x0010;
const EPOLLRDHUP: u32 = 0x2000;
const MSG_DONTWAIT: i32 = 0x40;
const MSG_NOSIGNAL: i32 = 0x4000;
const EAGAIN_ERR: i32 = 11;

const AUDIT_ARCH_I386: u32 = 0x4000_0003;
const AUDIT_ARCH_X86_64: u32 = 0xC000_003E;

const BPF_LD: u16 = 0x00;
const BPF_JMP: u16 = 0x05;
const BPF_RET: u16 = 0x06;
const BPF_W: u16 = 0x00;
const BPF_ABS: u16 = 0x20;
const BPF_K: u16 = 0x00;
const BPF_JA: u16 = 0x00;
const BPF_JEQ: u16 = 0x10;
const BPF_JGT: u16 = 0x20;
const BPF_JGE: u16 = 0x30;
const BPF_JSET: u16 = 0x40;

const SECCOMP_RET_KILL_PROCESS: u32 = 0x8000_0000;
const SECCOMP_RET_TRAP: u32 = 0x0003_0000;
const SECCOMP_RET_ERRNO: u32 = 0x0005_0000;
const SECCOMP_RET_USER_NOTIF: u32 = 0x7FC0_0000;
const SECCOMP_RET_ALLOW: u32 = 0x7FFF_0000;

const SECCOMP_IOCTL_NOTIF_RECV: usize = 0xC050_2100;
const SECCOMP_IOCTL_NOTIF_SEND: usize = 0xC018_2101;

const EFD_CLOEXEC: i32 = 0x8_0000;
const EFD_NONBLOCK: i32 = 0x800;
const SFD_CLOEXEC: i32 = 0x8_0000;
const SFD_NONBLOCK: i32 = 0x800;
const SIG_BLOCK: i32 = 0;
const SIG_UNBLOCK: i32 = 1;
const SIG_SETMASK: i32 = 2;
const SIGHUP: i32 = 1;
const SIGINT: i32 = 2;
const SIGQUIT: i32 = 3;
const SIGILL: i32 = 4;
const SIGTRAP: i32 = 5;
const SIGABRT: i32 = 6;
const SIGBUS: i32 = 7;
const SIGFPE: i32 = 8;
const SIGKILL: i32 = 9;
const SIGUSR1: i32 = 10;
const SIGSEGV: i32 = 11;
const SIGUSR2: i32 = 12;
const SIGPIPE: i32 = 13;
const SIGALRM: i32 = 14;
const SIGTERM: i32 = 15;
const SIGSTKFLT: i32 = 16;
const SIGCHLD: i32 = 17;
const SIGXCPU: i32 = 24;
const SIGXFSZ: i32 = 25;
const SIGVTALRM: i32 = 26;
const SIGPROF: i32 = 27;
const SIGWINCH: i32 = 28;
const SIGIO: i32 = 29;
const SIGPWR: i32 = 30;
const SIGSYS: i32 = 31;
const SIG_DFL: usize = 0;
const SIG_IGN: usize = 1;
const SA_RESETHAND: i32 = 0x8000_0000_u32.cast_signed();
const SYS_RT_SIGPROCMASK: i64 = 14;
const SYS_CLONE: i64 = 56;
const SYS_EXECVE: i64 = 59;
const SYS_EXIT: i64 = 60;
const POLLIN: i16 = 0x0001;
const EINTR: i32 = 4;

const ASYNC_TERM_SIGNALS: &[i32] = &[
    SIGHUP, SIGINT, SIGQUIT, SIGUSR1, SIGUSR2, SIGALRM, SIGTERM, SIGSTKFLT, SIGXCPU, SIGXFSZ,
    SIGVTALRM, SIGPROF, SIGIO, SIGPWR,
];
const FAULT_SIGNALS: &[i32] = &[SIGILL, SIGTRAP, SIGABRT, SIGBUS, SIGFPE, SIGSEGV, SIGSYS];

#[repr(C)]
#[derive(Clone, Copy)]
struct SigSet([u64; 16]);

#[repr(C)]
#[derive(Clone, Copy)]
struct SigAction {
    handler: usize,
    mask: SigSet,
    flags: i32,
    restorer: usize,
}

const _: () = assert!(size_of::<SigAction>() == 152);

static ORIG_SIGMASK_WORDS: [AtomicU64; 16] = [const { AtomicU64::new(0) }; 16];
static HAS_ORIG_SIGMASK: AtomicBool = AtomicBool::new(false);
static CRASH_STOP_ARGV: AtomicPtr<*const i8> = AtomicPtr::new(std::ptr::null_mut());
static CRASH_STOP_ENVP: AtomicPtr<*const i8> = AtomicPtr::new(std::ptr::null_mut());

extern "C" fn crash_teardown_handler(sig: i32) {
    let argv = CRASH_STOP_ARGV.load(Ordering::Acquire);
    let envp = CRASH_STOP_ENVP.load(Ordering::Acquire);
    if !argv.is_null() && !envp.is_null() {
        let pid = unsafe { syscall(SYS_CLONE, i64::from(SIGCHLD), 0i64, 0i64, 0i64, 0i64) };
        if pid == 0 {
            if HAS_ORIG_SIGMASK.load(Ordering::Relaxed) {
                let mut orig_word0 = ORIG_SIGMASK_WORDS[0].load(Ordering::Relaxed);
                if let Ok(bit) = u32::try_from(SIGHUP - 1)
                    && bit < 64
                {
                    orig_word0 |= 1u64 << bit;
                }
                unsafe {
                    syscall(
                        SYS_RT_SIGPROCMASK,
                        i64::from(SIG_SETMASK),
                        &raw const orig_word0,
                        0i64,
                        8i64,
                    );
                }
            }
            let devnull = unsafe { open(c"/dev/null".as_ptr(), 2) };
            if devnull >= 0 {
                unsafe {
                    libc_dup2(devnull, 0);
                    libc_dup2(devnull, 1);
                    libc_dup2(devnull, 2);
                    if devnull > 2 {
                        close(devnull);
                    }
                }
            }
            unsafe {
                let exe = *argv;
                syscall(SYS_EXECVE, exe, argv, envp);
                syscall(SYS_EXIT, 127i64);
            }
        } else if let Ok(pid_i32) = i32::try_from(pid)
            && pid_i32 > 0
        {
            let mut status = 0i32;
            while unsafe { waitpid(pid_i32, &raw mut status, 0) } < 0 {
                if std::io::Error::last_os_error().raw_os_error() != Some(EINTR) {
                    break;
                }
            }
        }
    }
    if let Ok(bit) = u32::try_from(sig - 1)
        && bit < 64
    {
        let word: u64 = 1u64 << bit;
        unsafe {
            syscall(
                SYS_RT_SIGPROCMASK,
                i64::from(SIG_UNBLOCK),
                &raw const word,
                0i64,
                8i64,
            );
        }
    }
    unsafe { raise(sig) };
}

fn set_signal_disposition(sig: i32, handler: usize, flags: i32) {
    let mut act = SigAction {
        handler,
        mask: SigSet([0u64; 16]),
        flags,
        restorer: 0,
    };
    unsafe {
        sigemptyset(&raw mut act.mask);
        sigaction(sig, &raw const act, std::ptr::null_mut());
    }
}

fn fill_termination_sigset(mask: &mut SigSet) {
    unsafe {
        sigemptyset(mask);
        for &sig in ASYNC_TERM_SIGNALS {
            sigaddset(mask, sig);
        }
        // Signals 32..=34 are reserved by musl for internal timer/cancel/setxid.
        for sig in 35..=64 {
            sigaddset(mask, sig);
        }
    }
}

fn restore_child_signals_pre_exec() {
    if HAS_ORIG_SIGMASK.load(Ordering::Acquire) {
        let mut orig = SigSet([0u64; 16]);
        for (dst, src) in orig.0.iter_mut().zip(ORIG_SIGMASK_WORDS.iter()) {
            *dst = src.load(Ordering::Relaxed);
        }
        unsafe { sigprocmask(SIG_SETMASK, &raw const orig, std::ptr::null_mut()) };
    }
    set_signal_disposition(SIGPIPE, SIG_DFL, 0);
    for &sig in FAULT_SIGNALS {
        set_signal_disposition(sig, SIG_DFL, 0);
    }
}

fn fail_exit(msg: &str) -> ! {
    safe_eprintln!("[sb-run] Error: {msg}");
    exit(1);
}

// ---------------------------------------------------------------------------
// Minimal Zero-Dependency JSON Parser & Merger
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum JsonValue {
    Null,
    Bool(bool),
    Int(i64),
    Str(String),
    Array(Vec<Self>),
    Object(BTreeMap<String, Self>),
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    const fn new(src: &'a str) -> Self {
        Self {
            bytes: src.as_bytes(),
            pos: 0,
        }
    }

    const fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.bytes.get(self.pos).copied()
    }

    fn expect(&mut self, ch: u8) -> Result<(), String> {
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&ch) {
            self.pos += 1;
            Ok(())
        } else {
            Err(format!("expected '{}' at offset {}", ch as char, self.pos))
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            self.pos += 1;
            if b == b'"' {
                return Ok(out);
            }
            if b == b'\\' {
                let esc = *self
                    .bytes
                    .get(self.pos)
                    .ok_or_else(|| "unterminated escape".to_string())?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000c}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        if self.pos + 4 > self.bytes.len() {
                            return Err("short unicode escape".into());
                        }
                        let hex = std::str::from_utf8(&self.bytes[self.pos..self.pos + 4])
                            .map_err(|_| "invalid utf8 in escape".to_string())?;
                        let code = u32::from_str_radix(hex, 16)
                            .map_err(|_| "invalid hex in escape".to_string())?;
                        let ch = char::from_u32(code).unwrap_or('\u{FFFD}');
                        out.push(ch);
                        self.pos += 4;
                    }
                    other => out.push(other as char),
                }
            } else {
                let start = self.pos - 1;
                while self.pos < self.bytes.len()
                    && self.bytes[self.pos] != b'"'
                    && self.bytes[self.pos] != b'\\'
                {
                    self.pos += 1;
                }
                let seg = std::str::from_utf8(&self.bytes[start..self.pos])
                    .map_err(|_| "invalid utf8 in json string".to_string())?;
                out.push_str(seg);
            }
        }
        Err("unterminated string".into())
    }

    fn parse_number(&mut self) -> Result<JsonValue, String> {
        self.skip_ws();
        let start = self.pos;
        if self.bytes.get(self.pos) == Some(&b'-') {
            self.pos += 1;
        }
        while self.pos < self.bytes.len()
            && (self.bytes[self.pos].is_ascii_digit()
                || matches!(self.bytes[self.pos], b'.' | b'e' | b'E' | b'+' | b'-'))
        {
            self.pos += 1;
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| "invalid number".to_string())?;
        s.parse::<i64>().map_or_else(
            |_| {
                if s.parse::<f64>().is_ok() {
                    Ok(JsonValue::Int(0))
                } else {
                    Err(format!("invalid number '{s}'"))
                }
            },
            |n| Ok(JsonValue::Int(n)),
        )
    }

    fn parse_value(&mut self) -> Result<JsonValue, String> {
        match self.peek() {
            Some(b'{') => self.parse_object(),
            Some(b'[') => self.parse_array(),
            Some(b'"') => self.parse_string().map(JsonValue::Str),
            Some(b't') if self.bytes[self.pos..].starts_with(b"true") => {
                self.pos += 4;
                Ok(JsonValue::Bool(true))
            }
            Some(b'f') if self.bytes[self.pos..].starts_with(b"false") => {
                self.pos += 5;
                Ok(JsonValue::Bool(false))
            }
            Some(b'n') if self.bytes[self.pos..].starts_with(b"null") => {
                self.pos += 4;
                Ok(JsonValue::Null)
            }
            Some(b'-' | b'0'..=b'9') => self.parse_number(),
            Some(c) => Err(format!("unexpected char '{}' at {}", c as char, self.pos)),
            None => Err("unexpected end of JSON".into()),
        }
    }

    fn parse_array(&mut self) -> Result<JsonValue, String> {
        self.expect(b'[')?;
        let mut arr = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonValue::Array(arr));
        }
        loop {
            arr.push(self.parse_value()?);
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonValue::Array(arr));
                }
                _ => return Err("expected ',' or ']' in array".into()),
            }
        }
    }

    fn parse_object(&mut self) -> Result<JsonValue, String> {
        self.expect(b'{')?;
        let mut map = BTreeMap::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonValue::Object(map));
        }
        loop {
            let key = self.parse_string()?;
            self.expect(b':')?;
            let val = self.parse_value()?;
            map.insert(key, val);
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonValue::Object(map));
                }
                _ => return Err("expected ',' or '}' in object".into()),
            }
        }
    }
}

fn parse_json(src: &str) -> Result<JsonValue, String> {
    let mut p = JsonParser::new(src);
    let val = p.parse_value()?;
    if p.peek().is_some() {
        return Err(format!("trailing bytes at offset {}", p.pos));
    }
    Ok(val)
}

impl JsonValue {
    fn as_obj(&self, ctx: &str) -> &BTreeMap<String, Self> {
        match self {
            Self::Object(m) => m,
            _ => fail_exit(&format!("config field '{ctx}' must be an object")),
        }
    }

    fn get_req(&self, key: &str, ctx: &str) -> &Self {
        self.as_obj(ctx)
            .get(key)
            .unwrap_or_else(|| fail_exit(&format!("missing required config key '{ctx}.{key}'")))
    }

    fn opt_str(&self, key: &str, ctx: &str) -> Option<String> {
        self.as_obj(ctx).get(key).and_then(|v| match v {
            Self::Null => None,
            Self::Str(s) => Some(s.clone()),
            _ => fail_exit(&format!(
                "config field '{ctx}.{key}' must be a string or null"
            )),
        })
    }

    fn opt_bool(&self, key: &str, ctx: &str) -> Option<bool> {
        self.as_obj(ctx).get(key).map(|v| match v {
            Self::Bool(b) => *b,
            _ => fail_exit(&format!("config field '{ctx}.{key}' must be a boolean")),
        })
    }

    fn opt_u64(&self, key: &str, ctx: &str) -> Option<u64> {
        self.as_obj(ctx).get(key).map(|v| match v {
            Self::Int(n) if *n >= 0 => (*n).cast_unsigned(),
            _ => fail_exit(&format!(
                "config field '{ctx}.{key}' must be a non-negative integer"
            )),
        })
    }

    fn opt_str_list(&self, key: &str, ctx: &str) -> Vec<String> {
        self.as_obj(ctx)
            .get(key)
            .map_or_else(Vec::new, |v| match v {
                Self::Array(arr) => arr
                    .iter()
                    .map(|item| match item {
                        Self::Str(s) => s.clone(),
                        _ => fail_exit(&format!("non-string item in '{ctx}.{key}'")),
                    })
                    .collect(),
                _ => fail_exit(&format!("config field '{ctx}.{key}' must be an array")),
            })
    }
}

// ---------------------------------------------------------------------------
// Configuration Modes, Seccomp Policy Types & Single-Source Loader
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WebcamMode {
    Off,
    Portal,
    Auto,
}

impl WebcamMode {
    fn parse(s: &str) -> Self {
        match s {
            "auto" => Self::Auto,
            "portal" => Self::Portal,
            "off" => Self::Off,
            other => fail_exit(&format!(
                "invalid webcam mode '{other}' (expected: off, portal, auto)"
            )),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AudioGateMode {
    Off,
    Portal,
    Allow,
}

impl AudioGateMode {
    fn parse(field: &str, s: &str) -> Self {
        match s {
            "off" => Self::Off,
            "portal" => Self::Portal,
            "allow" => Self::Allow,
            other => fail_exit(&format!(
                "invalid {field} mode '{other}' (expected: off, portal, allow)"
            )),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum SeccompAction {
    Eperm,
    Enosys,
    Eacces,
    Einval,
    Enotsup,
    Kill,
    Trap,
}

impl SeccompAction {
    fn parse(s: &str) -> Self {
        match s {
            "eperm" => Self::Eperm,
            "enosys" => Self::Enosys,
            "eacces" => Self::Eacces,
            "einval" => Self::Einval,
            "enotsup" => Self::Enotsup,
            "kill" => Self::Kill,
            "trap" => Self::Trap,
            other => fail_exit(&format!(
                "invalid seccomp action '{other}' (expected: eperm, enosys, eacces, einval, enotsup, kill, trap)"
            )),
        }
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::Eperm => "eperm",
            Self::Enosys => "enosys",
            Self::Eacces => "eacces",
            Self::Einval => "einval",
            Self::Enotsup => "enotsup",
            Self::Kill => "kill",
            Self::Trap => "trap",
        }
    }

    const fn errno(self) -> Option<i32> {
        match self {
            Self::Eperm => Some(1),
            Self::Eacces => Some(13),
            Self::Einval => Some(22),
            Self::Enosys => Some(38),
            Self::Enotsup => Some(95),
            Self::Kill | Self::Trap => None,
        }
    }

    const fn bpf_ret(self) -> u32 {
        match self {
            Self::Eperm => SECCOMP_RET_ERRNO | 0x0001,
            Self::Eacces => SECCOMP_RET_ERRNO | 0x000d,
            Self::Einval => SECCOMP_RET_ERRNO | 0x0016,
            Self::Enosys => SECCOMP_RET_ERRNO | 0x0026,
            Self::Enotsup => SECCOMP_RET_ERRNO | 0x005f,
            Self::Kill => SECCOMP_RET_KILL_PROCESS,
            Self::Trap => SECCOMP_RET_TRAP,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum SeccompNotify {
    None,
    Log,
    Notify,
    NotifyLog,
}

impl SeccompNotify {
    fn parse(s: &str) -> Self {
        match s {
            "none" => Self::None,
            "log" => Self::Log,
            "notify" => Self::Notify,
            "notify_log" => Self::NotifyLog,
            other => fail_exit(&format!(
                "invalid seccomp notify '{other}' (expected: none, log, notify, notify_log)"
            )),
        }
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Log => "log",
            Self::Notify => "notify",
            Self::NotifyLog => "notify_log",
        }
    }

    const fn logs(self) -> bool {
        matches!(self, Self::Log | Self::NotifyLog)
    }

    const fn notifies(self) -> bool {
        matches!(self, Self::Notify | Self::NotifyLog)
    }
}

const SECCOMP_FIELD_TIMESTAMP: u32 = 1 << 0;
const SECCOMP_FIELD_APP_ID: u32 = 1 << 1;
const SECCOMP_FIELD_PID: u32 = 1 << 2;
const SECCOMP_FIELD_COMM: u32 = 1 << 3;
const SECCOMP_FIELD_EXE: u32 = 1 << 4;
const SECCOMP_FIELD_ARCH: u32 = 1 << 5;
const SECCOMP_FIELD_NR: u32 = 1 << 6;
const SECCOMP_FIELD_ACTION: u32 = 1 << 7;
const SECCOMP_FIELD_COUNT: u32 = 1 << 8;
const SECCOMP_FIELD_IP: u32 = 1 << 9;
const SECCOMP_FIELD_IP_LOCATION: u32 = 1 << 10;
const SECCOMP_FIELD_ARGS: u32 = 1 << 11;
const SECCOMP_FIELDS_ALL: u32 = (1 << 12) - 1;

const SECCOMP_FIELD_SPECS: &[(&str, u32)] = &[
    ("timestamp", SECCOMP_FIELD_TIMESTAMP),
    ("app_id", SECCOMP_FIELD_APP_ID),
    ("pid", SECCOMP_FIELD_PID),
    ("comm", SECCOMP_FIELD_COMM),
    ("exe", SECCOMP_FIELD_EXE),
    ("arch", SECCOMP_FIELD_ARCH),
    ("nr", SECCOMP_FIELD_NR),
    ("action", SECCOMP_FIELD_ACTION),
    ("count", SECCOMP_FIELD_COUNT),
    ("ip", SECCOMP_FIELD_IP),
    ("ip_location", SECCOMP_FIELD_IP_LOCATION),
    ("args", SECCOMP_FIELD_ARGS),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SeccompReportFields(u32);

impl SeccompReportFields {
    const fn all() -> Self {
        Self(SECCOMP_FIELDS_ALL)
    }

    const fn has(self, bit: u32) -> bool {
        (self.0 & bit) != 0
    }

    const fn set_bit(&mut self, bit: u32, enabled: bool) {
        if enabled {
            self.0 |= bit;
        } else {
            self.0 &= !bit;
        }
    }

    fn apply_cli_spec(&mut self, spec: &str) {
        let mut saw_bare = false;
        for raw in spec.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            match raw {
                "all" => self.0 = SECCOMP_FIELDS_ALL,
                "none" => self.0 = 0,
                _ if raw.starts_with('+') || raw.starts_with('-') => {
                    let enabled = raw.starts_with('+');
                    let name = &raw[1..];
                    let Some(&(_, bit)) = SECCOMP_FIELD_SPECS.iter().find(|&&(k, _)| k == name)
                    else {
                        fail_exit(&format!("unknown seccomp field '{name}'"));
                    };
                    self.set_bit(bit, enabled);
                }
                _ => {
                    let Some(&(_, bit)) = SECCOMP_FIELD_SPECS.iter().find(|&&(k, _)| k == raw)
                    else {
                        fail_exit(&format!("unknown seccomp field '{raw}'"));
                    };
                    if !saw_bare {
                        self.0 = 0;
                        saw_bare = true;
                    }
                    self.set_bit(bit, true);
                }
            }
        }
    }

    fn format_enabled(self) -> Vec<&'static str> {
        SECCOMP_FIELD_SPECS
            .iter()
            .filter_map(|&(name, bit)| self.has(bit).then_some(name))
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SeccompOp {
    Eq,
    Ne,
    MaskNonZero,
    MaskZero,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SeccompCond {
    arg_idx: u8,
    u32_only: bool,
    op: SeccompOp,
    val: u64,
}

impl SeccompCond {
    const fn matches(self, args: [u64; 6], is_64bit: bool) -> bool {
        let raw = args[self.arg_idx as usize];
        let a = if is_64bit && !self.u32_only {
            raw
        } else {
            raw & 0xFFFF_FFFF
        };
        let v = self.val;
        match self.op {
            SeccompOp::Eq => a == v,
            SeccompOp::Ne => a != v,
            SeccompOp::MaskNonZero => (a & v) != 0,
            SeccompOp::MaskZero => (a & v) == 0,
            SeccompOp::Lt => a < v,
            SeccompOp::Le => a <= v,
            SeccompOp::Gt => a > v,
            SeccompOp::Ge => a >= v,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SeccompVerdict {
    Allow,
    Deny {
        notify: SeccompNotify,
        action: SeccompAction,
    },
}

impl SeccompVerdict {
    const fn bpf_ret(self) -> u32 {
        match self {
            Self::Allow => SECCOMP_RET_ALLOW,
            Self::Deny {
                notify: SeccompNotify::None,
                action,
            } => action.bpf_ret(),
            Self::Deny {
                notify: SeccompNotify::Log | SeccompNotify::Notify | SeccompNotify::NotifyLog,
                ..
            } => SECCOMP_RET_USER_NOTIF,
        }
    }
}

#[derive(Clone, Debug)]
struct SeccompRule {
    priority: i32,
    syscall: String,
    conds: Vec<SeccompCond>,
    verdict: SeccompVerdict,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum SeccompArch {
    X86_64,
    X86,
}

impl SeccompArch {
    const ALL: [Self; 2] = [Self::X86_64, Self::X86];

    const fn as_str(self) -> &'static str {
        match self {
            Self::X86_64 => "x86_64",
            Self::X86 => "x86",
        }
    }

    fn parse(s: &str) -> Self {
        match s {
            "x86_64" => Self::X86_64,
            "x86" => Self::X86,
            other => fail_exit(&format!(
                "invalid seccomp architecture '{other}' (expected: x86_64, x86)"
            )),
        }
    }

    const fn from_audit_arch(arch: u32) -> Option<Self> {
        if arch == AUDIT_ARCH_X86_64 {
            Some(Self::X86_64)
        } else if arch == AUDIT_ARCH_I386 {
            Some(Self::X86)
        } else {
            None
        }
    }

    const fn audit_arch(self) -> u32 {
        match self {
            Self::X86_64 => AUDIT_ARCH_X86_64,
            Self::X86 => AUDIT_ARCH_I386,
        }
    }

    const fn is_64bit(self) -> bool {
        matches!(self, Self::X86_64)
    }
}

#[derive(Clone)]
struct SeccompArchConfig {
    enable: bool,
    action: SeccompAction,
    notify: SeccompNotify,
    allow: Vec<String>,
    deny: BTreeMap<(SeccompNotify, SeccompAction), Vec<String>>,
}

impl SeccompArchConfig {
    const fn defaults(arch: SeccompArch) -> Self {
        Self {
            enable: matches!(arch, SeccompArch::X86_64),
            action: SeccompAction::Eperm,
            notify: SeccompNotify::Notify,
            allow: Vec::new(),
            deny: BTreeMap::new(),
        }
    }
}

fn default_seccomp_arches() -> BTreeMap<SeccompArch, SeccompArchConfig> {
    SeccompArch::ALL
        .into_iter()
        .map(|arch| (arch, SeccompArchConfig::defaults(arch)))
        .collect()
}

#[derive(Clone, Debug)]
struct SeccompCliOp {
    arch: Option<SeccompArch>,
    kind: SeccompCliOpKind,
}

#[derive(Clone, Debug)]
enum SeccompCliOpKind {
    Clear,
    File(PathBuf),
    Allow(String),
    Block(String),
    Deny(SeccompNotify, SeccompAction, String),
}

fn find_explicit_config_flag() -> Option<String> {
    let args: Vec<String> = env::args().collect();
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--" {
            break;
        }
        if args[i] == "--config" && i + 1 < args.len() {
            return Some(args[i + 1].clone());
        }
        if let Some(val) = args[i].strip_prefix("--config=") {
            return Some(val.to_string());
        }
        i += 1;
    }
    None
}

fn read_and_parse_json_file(path: &Path) -> JsonValue {
    let raw = fs::read_to_string(path)
        .unwrap_or_else(|e| fail_exit(&format!("failed to read '{}': {e}", path.display())));
    parse_json(&raw)
        .unwrap_or_else(|e| fail_exit(&format!("invalid JSON in '{}': {e}", path.display())))
}

fn xdg_config_path(env_key: &str, fallback_rel: &str, home: &str) -> Option<PathBuf> {
    env::var(env_key)
        .ok()
        .filter(|s| !s.is_empty())
        .map_or_else(
            || {
                if home.is_empty() {
                    None
                } else {
                    Some(PathBuf::from(home).join(fallback_rel))
                }
            },
            |d| Some(PathBuf::from(d).join("sb-run/config.json")),
        )
}

fn load_single_source_config_json() -> (Option<JsonValue>, bool) {
    let explicit_flag = find_explicit_config_flag();
    let explicit_env = env::var("SB_RUN_CONFIG").ok().filter(|s| !s.is_empty());

    if let Some(spec) = explicit_flag.or(explicit_env) {
        if spec == "none" {
            return (None, false);
        }
        let path = PathBuf::from(&spec);
        if !path.is_file() {
            fail_exit(&format!("config path '{}' does not exist", path.display()));
        }
        return (Some(read_and_parse_json_file(&path)), true);
    }

    let home = env::var("HOME").unwrap_or_default();
    let candidates = [
        xdg_config_path("XDG_CONFIG_HOME", ".config/sb-run/config.json", &home),
        xdg_config_path("XDG_DATA_HOME", ".local/share/sb-run/config.json", &home),
    ];

    for path in candidates.into_iter().flatten() {
        if path.is_file() {
            return (Some(read_and_parse_json_file(&path)), false);
        }
    }
    (None, false)
}

// ---------------------------------------------------------------------------
// IPC & Libc Primitives
// ---------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct WinSizePayload {
    row: u16,
    col: u16,
    xpixel: u16,
    ypixel: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct IpcHeader {
    magic: [u8; 4],
    version: u16,
    msg_type: u16,
    payload_len: u32,
    flags: u32,
    extra: [u8; 16],
}

impl IpcHeader {
    const fn new(msg_type: u16, payload_len: u32, flags: u32) -> Self {
        Self {
            magic: IPC_MAGIC,
            version: IPC_VERSION,
            msg_type,
            payload_len,
            flags,
            extra: [0; 16],
        }
    }

    fn to_bytes(self) -> [u8; 32] {
        let mut b = [0u8; 32];
        b[0..4].copy_from_slice(&self.magic);
        b[4..6].copy_from_slice(&self.version.to_le_bytes());
        b[6..8].copy_from_slice(&self.msg_type.to_le_bytes());
        b[8..12].copy_from_slice(&self.payload_len.to_le_bytes());
        b[12..16].copy_from_slice(&self.flags.to_le_bytes());
        b[16..32].copy_from_slice(&self.extra);
        b
    }

    fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 32 {
            return None;
        }
        let magic: [u8; 4] = bytes[0..4].try_into().ok()?;
        let version = u16::from_le_bytes(bytes[4..6].try_into().ok()?);
        let msg_type = u16::from_le_bytes(bytes[6..8].try_into().ok()?);
        let payload_len = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
        let flags = u32::from_le_bytes(bytes[12..16].try_into().ok()?);
        let extra: [u8; 16] = bytes[16..32].try_into().ok()?;

        if magic == IPC_MAGIC && version == IPC_VERSION {
            Some(Self {
                magic,
                version,
                msg_type,
                payload_len,
                flags,
                extra,
            })
        } else {
            None
        }
    }
}

#[repr(C)]
struct LibcIovec {
    iov_base: *mut c_void,
    iov_len: usize,
}

#[repr(C)]
struct LibcMsghdr {
    name: *mut c_void,
    namelen: u32,
    _pad1: u32,
    iov: *mut LibcIovec,
    iovlen: usize,
    control: *mut c_void,
    controllen: usize,
    flags: i32,
    _pad2: i32,
}

#[repr(C)]
struct LibcCmsghdr {
    len: usize,
    level: i32,
    type_: i32,
}

#[repr(C, align(8))]
struct CmsgBuffer([u8; 128]);

fn send_header_with_fds(
    sock: &UnixStream,
    header: &IpcHeader,
    fds: &[RawFd],
) -> std::io::Result<()> {
    let header_bytes = header.to_bytes();
    let mut iov = LibcIovec {
        iov_base: header_bytes.as_ptr().cast::<c_void>().cast_mut(),
        iov_len: header_bytes.len(),
    };

    let mut cmsg_buf = CmsgBuffer([0u8; 128]);
    let raw_len = if fds.is_empty() {
        0
    } else {
        size_of::<LibcCmsghdr>() + std::mem::size_of_val(fds)
    };
    let control_space = (raw_len + 7) & !7;

    let msg = LibcMsghdr {
        name: std::ptr::null_mut(),
        namelen: 0,
        _pad1: 0,
        iov: &raw mut iov,
        iovlen: 1,
        control: if fds.is_empty() {
            std::ptr::null_mut()
        } else {
            cmsg_buf.0.as_mut_ptr().cast()
        },
        controllen: control_space,
        flags: 0,
        _pad2: 0,
    };

    if !fds.is_empty() {
        let cmsghdr_ptr = msg.control.cast::<LibcCmsghdr>();
        unsafe {
            (*cmsghdr_ptr).len = raw_len;
            (*cmsghdr_ptr).level = SOL_SOCKET;
            (*cmsghdr_ptr).type_ = SCM_RIGHTS;
            let data_ptr = cmsghdr_ptr.add(1).cast::<RawFd>();
            for (i, &fd) in fds.iter().enumerate() {
                *data_ptr.add(i) = fd;
            }
        }
    }

    let n = unsafe { sendmsg(sock.as_raw_fd(), &raw const msg, 0) };
    if n < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

fn recv_byte_with_fd(sock: &UnixStream) -> std::io::Result<OwnedFd> {
    let mut byte = [0u8; 1];
    let mut iov = LibcIovec {
        iov_base: byte.as_mut_ptr().cast(),
        iov_len: 1,
    };
    let mut cmsg_buf = CmsgBuffer([0u8; 128]);
    let mut msg = LibcMsghdr {
        name: std::ptr::null_mut(),
        namelen: 0,
        _pad1: 0,
        iov: &raw mut iov,
        iovlen: 1,
        control: cmsg_buf.0.as_mut_ptr().cast(),
        controllen: cmsg_buf.0.len(),
        flags: 0,
        _pad2: 0,
    };
    let n = unsafe { recvmsg(sock.as_raw_fd(), &raw mut msg, 0) };
    if n <= 0 {
        return Err(std::io::Error::last_os_error());
    }
    if msg.controllen >= size_of::<LibcCmsghdr>() {
        let cmsghdr_ptr = msg.control.cast::<LibcCmsghdr>();
        unsafe {
            if !cmsghdr_ptr.is_null()
                && (*cmsghdr_ptr).len >= size_of::<LibcCmsghdr>() + size_of::<RawFd>()
                && (*cmsghdr_ptr).len <= msg.controllen
                && (*cmsghdr_ptr).level == SOL_SOCKET
                && (*cmsghdr_ptr).type_ == SCM_RIGHTS
            {
                let fd = *cmsghdr_ptr.add(1).cast::<RawFd>();
                if fd >= 0 {
                    return Ok(OwnedFd::from_raw_fd(fd));
                }
            }
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        "missing seccomp notif fd",
    ))
}

fn build_exec_payload(
    cwd: &str,
    args: &[String],
    env_vars: &[String],
    seccomp_bpf: Option<&[u8]>,
) -> Vec<u8> {
    let mut buf = Vec::new();
    let write_str = |b: &mut Vec<u8>, s: &str| {
        let bytes = s.as_bytes();
        let len = u32::try_from(bytes.len()).unwrap_or(0);
        b.extend_from_slice(&len.to_le_bytes());
        b.extend_from_slice(bytes);
    };

    write_str(&mut buf, cwd);
    let arg_count = u32::try_from(args.len()).unwrap_or(0);
    buf.extend_from_slice(&arg_count.to_le_bytes());
    for arg in args {
        write_str(&mut buf, arg);
    }

    let env_count = u32::try_from(env_vars.len()).unwrap_or(0);
    buf.extend_from_slice(&env_count.to_le_bytes());
    for item in env_vars {
        write_str(&mut buf, item);
    }

    if let Some(bpf) = seccomp_bpf {
        let bpf_len = u32::try_from(bpf.len()).unwrap_or(0);
        buf.extend_from_slice(&bpf_len.to_le_bytes());
        buf.extend_from_slice(bpf);
    }
    buf
}

// ---------------------------------------------------------------------------
// Configuration & CLI Argument Parsing
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
enum BridgeDirection {
    FromSandbox,
    ToSandbox,
}

#[derive(Clone, Debug)]
struct BridgeRule {
    direction: BridgeDirection,
    address: String,
    ports: String,
}

#[derive(Clone, Debug)]
struct FhsEnvSpec {
    rootfs: PathBuf,
    container_init: PathBuf,
    real_init: PathBuf,
    bwrap_scripts: Vec<String>,
    glibc_dirs: Vec<PathBuf>,
    etc_binds: Vec<String>,
    ld_so_conf: String,
    zoneinfo: bool,
}

impl FhsEnvSpec {
    fn load(path: &Path) -> Self {
        let json = read_and_parse_json_file(path);
        let rootfs = PathBuf::from(
            json.opt_str("rootfs", "fhs_env")
                .unwrap_or_else(|| fail_exit("fhs_env missing 'rootfs'")),
        );
        let container_init = PathBuf::from(
            json.opt_str("container_init", "fhs_env")
                .unwrap_or_else(|| fail_exit("fhs_env missing 'container_init'")),
        );
        let real_init = PathBuf::from(
            json.opt_str("real_init", "fhs_env")
                .unwrap_or_else(|| fail_exit("fhs_env missing 'real_init'")),
        );
        let bwrap_scripts = json.opt_str_list("bwrap_scripts", "fhs_env");
        let glibc_dirs = json
            .opt_str_list("glibc_dirs", "fhs_env")
            .into_iter()
            .map(PathBuf::from)
            .collect();
        let etc_binds = json.opt_str_list("etc_binds", "fhs_env");
        let ld_so_conf = json.opt_str("ld_so_conf", "fhs_env").unwrap_or_default();
        let zoneinfo = json.opt_bool("zoneinfo", "fhs_env").unwrap_or(false);
        Self {
            rootfs,
            container_init,
            real_init,
            bwrap_scripts,
            glibc_dirs,
            etc_binds,
            ld_so_conf,
            zoneinfo,
        }
    }
}

#[derive(Clone, Debug)]
struct NotifySettings {
    urgency: String,
    timeout_ms: u64,
    sound: bool,
}

impl NotifySettings {
    fn seccomp_defaults() -> Self {
        Self {
            urgency: "critical".into(),
            timeout_ms: 0,
            sound: true,
        }
    }

    fn clipboard_defaults() -> Self {
        Self {
            urgency: "low".into(),
            timeout_ms: 2000,
            sound: false,
        }
    }

    fn apply_json(&mut self, obj: &JsonValue, ctx: &str) {
        if let Some(u) = obj.opt_str("urgency", ctx) {
            self.urgency = u;
        }
        if let Some(t) = obj.opt_u64("timeout_ms", ctx) {
            self.timeout_ms = t;
        }
        if let Some(s) = obj.opt_bool("sound", ctx) {
            self.sound = s;
        }
    }
}

const CLIP_NOTIFY_EXTERNAL: u8 = 1 << 0;
const CLIP_NOTIFY_BLOCKED: u8 = 1 << 1;
const CLIP_NOTIFY_PORTAL: u8 = 1 << 2;
const CLIP_NOTIFY_KEY_COMBO: u8 = 1 << 3;
const CLIP_NOTIFY_SELF: u8 = 1 << 4;

#[derive(Clone, Debug)]
struct ClipboardNotifyConfig {
    enable: bool,
    settings: NotifySettings,
    categories: u8,
}

impl ClipboardNotifyConfig {
    fn defaults() -> Self {
        Self {
            enable: true,
            settings: NotifySettings::clipboard_defaults(),
            categories: CLIP_NOTIFY_EXTERNAL | CLIP_NOTIFY_BLOCKED,
        }
    }

    const fn set_cat(&mut self, bit: u8, enabled: bool) {
        if enabled {
            self.categories |= bit;
        } else {
            self.categories &= !bit;
        }
    }

    const fn has_cat(&self, bit: u8) -> bool {
        (self.categories & bit) != 0
    }
}

#[derive(Clone, Debug)]
struct ClipboardPortalConfig {
    enable: bool,
    timeout_ms: u64,
}

#[derive(Clone, Debug)]
struct ClipboardKeyComboConfig {
    enable: bool,
    combos: Vec<String>,
    timeout_ms: u64,
}

#[derive(Clone, Debug)]
struct ClipboardSelfConfig {
    enable: bool,
    portal: ClipboardPortalConfig,
    key_combo: ClipboardKeyComboConfig,
}

#[derive(Clone, Debug)]
struct ClipboardFilterConfig {
    enable: bool,
    notify: ClipboardNotifyConfig,
    self_cfg: ClipboardSelfConfig,
}

impl ClipboardFilterConfig {
    fn defaults() -> Self {
        Self {
            enable: true,
            notify: ClipboardNotifyConfig::defaults(),
            self_cfg: ClipboardSelfConfig {
                enable: true,
                portal: ClipboardPortalConfig {
                    enable: true,
                    timeout_ms: 5000,
                },
                key_combo: ClipboardKeyComboConfig {
                    enable: true,
                    combos: vec!["Ctrl + V".into()],
                    timeout_ms: 5000,
                },
            },
        }
    }
}

#[derive(Clone)]
struct SandboxConfig {
    app_id: String,
    custom_dir: Option<PathBuf>,
    network: String,
    wayland_mode: String,
    clipboard_filter: ClipboardFilterConfig,
    x11_mode: String,
    x11_dir: Option<PathBuf>,
    pulse_mode: String,
    pipewire_mode: String,
    microphone: AudioGateMode,
    stream_audio: AudioGateMode,
    dbus_mode: String,
    shm_mode: String,
    shm_dir: Option<PathBuf>,
    tmp_mode: String,
    tmp_dir: Option<PathBuf>,
    bridges: Vec<BridgeRule>,
    subsystems: u32,
    flags: u32,
    webcam: WebcamMode,
    pw_v4l2_bin: PathBuf,
    executor_path: PathBuf,
    dbus_talk: Vec<String>,
    dbus_own: Vec<String>,
    dbus_see: Vec<String>,
    dbus_calls: Vec<String>,
    dbus_extra_args: Vec<String>,
    system_dbus_talk: Vec<String>,
    system_dbus_own: Vec<String>,
    system_dbus_see: Vec<String>,
    system_dbus_calls: Vec<String>,
    system_dbus_extra_args: Vec<String>,
    rw_binds: Vec<String>,
    ro_binds: Vec<String>,
    dev_binds: Vec<String>,
    mkdir_dirs: Vec<String>,
    bwrap_extra_args: Vec<String>,
    env_overrides: BTreeMap<String, Option<String>>,
    cli_env_overrides: BTreeMap<String, Option<String>>,
    has_explicit_config: bool,
    cli_attach_env_mask: u8,
    singbox_bin: PathBuf,
    singbox_config: PathBuf,
    singbox_json: Option<String>,
    dbus_proxy_bin: PathBuf,
    pasta_bin: PathBuf,
    xwayland_satellite_bin: PathBuf,
    bwrap_bin: PathBuf,
    rust_bridge_bin: PathBuf,
    app2unit_bin: PathBuf,
    systemctl_bin: PathBuf,
    vpnify_bin: PathBuf,
    notify_send_bin: PathBuf,
    gdbus_bin: PathBuf,
    syscalls_file: PathBuf,
    wayland_protocols_file: PathBuf,
    seccomp_notify_settings: NotifySettings,
    seccomp_fields: SeccompReportFields,
    seccomp_arch: BTreeMap<SeccompArch, SeccompArchConfig>,
    cli_seccomp_arch: Option<SeccompArch>,
    seccomp_cli_ops: Vec<SeccompCliOp>,
    pasta_args: Vec<String>,
    pasta_dns: String,
    singbox_bridge: String,
    ro_system_paths: Vec<String>,
    user_theme_subpaths: Vec<String>,
    xdg_config_subpaths: Vec<String>,
    xdg_data_subpaths: Vec<String>,
    nvidia_nodes: Vec<String>,
    gpu_dev_nodes: Vec<String>,
    gpu_ro_paths: Vec<String>,
    gamepad_dev_nodes: Vec<String>,
    webcam_sys_path: String,
    portal_etc_paths: Vec<String>,
    extra_runtime_ro_binds: Vec<String>,
    custom_uid: Option<u32>,
    custom_gid: Option<u32>,
    fhs_env: Option<FhsEnvSpec>,
    inside_init: Vec<String>,
    command: Vec<String>,
}

impl SandboxConfig {
    fn defaults() -> Self {
        let mut flags = CFG_DBUS | CFG_LANDLOCK | CFG_SECCOMP | CFG_PORTALS | CFG_FLATPAK_INFO;
        if env::var("SB_RUN_VERBOSE").as_deref() == Ok("1") {
            flags |= CFG_VERBOSE;
        }

        Self {
            app_id: String::new(),
            custom_dir: None,
            network: "sandboxed".into(),
            wayland_mode: "sandboxed".into(),
            clipboard_filter: ClipboardFilterConfig::defaults(),
            x11_mode: "off".into(),
            x11_dir: None,
            pulse_mode: "sandboxed".into(),
            pipewire_mode: "sandboxed".into(),
            microphone: AudioGateMode::Off,
            stream_audio: AudioGateMode::Off,
            dbus_mode: "sandboxed".into(),
            shm_mode: "sandboxed".into(),
            shm_dir: None,
            tmp_mode: "sandboxed".into(),
            tmp_dir: None,
            bridges: Vec::new(),
            subsystems: 0,
            flags,
            webcam: WebcamMode::Off,
            pw_v4l2_bin: PathBuf::new(),
            executor_path: PathBuf::new(),
            dbus_talk: Vec::new(),
            dbus_own: Vec::new(),
            dbus_see: Vec::new(),
            dbus_calls: Vec::new(),
            dbus_extra_args: Vec::new(),
            system_dbus_talk: Vec::new(),
            system_dbus_own: Vec::new(),
            system_dbus_see: Vec::new(),
            system_dbus_calls: Vec::new(),
            system_dbus_extra_args: Vec::new(),
            rw_binds: Vec::new(),
            ro_binds: Vec::new(),
            dev_binds: Vec::new(),
            mkdir_dirs: Vec::new(),
            bwrap_extra_args: Vec::new(),
            env_overrides: BTreeMap::new(),
            cli_env_overrides: BTreeMap::new(),
            has_explicit_config: false,
            cli_attach_env_mask: 0,
            singbox_bin: PathBuf::new(),
            singbox_config: PathBuf::new(),
            singbox_json: None,
            dbus_proxy_bin: PathBuf::new(),
            pasta_bin: PathBuf::new(),
            xwayland_satellite_bin: PathBuf::new(),
            bwrap_bin: PathBuf::new(),
            rust_bridge_bin: PathBuf::new(),
            app2unit_bin: PathBuf::new(),
            systemctl_bin: PathBuf::new(),
            vpnify_bin: PathBuf::new(),
            notify_send_bin: PathBuf::new(),
            gdbus_bin: PathBuf::new(),
            syscalls_file: PathBuf::new(),
            wayland_protocols_file: PathBuf::new(),
            seccomp_notify_settings: NotifySettings::seccomp_defaults(),
            seccomp_fields: SeccompReportFields::all(),
            seccomp_arch: default_seccomp_arches(),
            cli_seccomp_arch: None,
            seccomp_cli_ops: Vec::new(),
            pasta_args: Vec::new(),
            pasta_dns: String::new(),
            singbox_bridge: String::new(),
            ro_system_paths: Vec::new(),
            user_theme_subpaths: Vec::new(),
            xdg_config_subpaths: Vec::new(),
            xdg_data_subpaths: Vec::new(),
            nvidia_nodes: Vec::new(),
            gpu_dev_nodes: Vec::new(),
            gpu_ro_paths: Vec::new(),
            gamepad_dev_nodes: Vec::new(),
            webcam_sys_path: String::new(),
            portal_etc_paths: Vec::new(),
            extra_runtime_ro_binds: Vec::new(),
            custom_uid: None,
            custom_gid: None,
            fhs_env: None,
            inside_init: Vec::new(),
            command: Vec::new(),
        }
    }

    fn apply_json_bools(&mut self, root: &JsonValue) {
        let mut set_flag = |key: &str, bit: u32| {
            if let Some(b) = root.opt_bool(key, "config") {
                if b {
                    self.flags |= bit;
                } else {
                    self.flags &= !bit;
                }
            }
        };
        set_flag("landlock", CFG_LANDLOCK);
        set_flag("portals", CFG_PORTALS);
        set_flag("tmpfs", CFG_TMPFS);
        set_flag("share_pid", CFG_SHARE_PID);
        set_flag("share_ipc", CFG_SHARE_IPC);
        set_flag("vpnify", CFG_USE_VPNIFY);
        set_flag("flatpak_info", CFG_FLATPAK_INFO);
        set_flag("flatpak_portal", CFG_FLATPAK_PORTAL);
        set_flag("cli", CFG_IS_CLI);

        if let Some(b) = root.opt_bool("gpu", "config") {
            if b {
                self.subsystems |= SUBSYS_GPU;
            } else {
                self.subsystems &= !SUBSYS_GPU;
            }
        }
        if let Some(b) = root.opt_bool("gamepad", "config") {
            if b {
                self.subsystems |= SUBSYS_GAMEPAD;
            } else {
                self.subsystems &= !SUBSYS_GAMEPAD;
            }
        }
    }

    fn apply_json_dbus(&mut self, root: &JsonValue) {
        if let Some(dbus_v) = root.as_obj("config").get("dbus") {
            if let Some(mode) = dbus_v.opt_str("mode", "dbus") {
                self.dbus_mode = mode;
                if self.dbus_mode == "off" {
                    self.flags &= !CFG_DBUS;
                } else {
                    self.flags |= CFG_DBUS;
                }
            }
            self.dbus_talk.extend(dbus_v.opt_str_list("talks", "dbus"));
            self.dbus_own.extend(dbus_v.opt_str_list("owns", "dbus"));
            self.dbus_see.extend(dbus_v.opt_str_list("sees", "dbus"));
            self.dbus_calls.extend(dbus_v.opt_str_list("calls", "dbus"));
            self.dbus_extra_args
                .extend(dbus_v.opt_str_list("extra_args", "dbus"));
        }

        if let Some(sys_v) = root.as_obj("config").get("system_dbus") {
            if let Some(en) = sys_v.opt_bool("enable", "system_dbus") {
                if en {
                    self.flags |= CFG_SYSTEM_DBUS;
                } else {
                    self.flags &= !CFG_SYSTEM_DBUS;
                }
            }
            self.system_dbus_talk
                .extend(sys_v.opt_str_list("talks", "system_dbus"));
            self.system_dbus_own
                .extend(sys_v.opt_str_list("owns", "system_dbus"));
            self.system_dbus_see
                .extend(sys_v.opt_str_list("sees", "system_dbus"));
            self.system_dbus_calls
                .extend(sys_v.opt_str_list("calls", "system_dbus"));
            self.system_dbus_extra_args
                .extend(sys_v.opt_str_list("extra_args", "system_dbus"));
        }
    }

    fn apply_json_seccomp(&mut self, root: &JsonValue) {
        let Some(sec_v) = root.as_obj("config").get("seccomp") else {
            return;
        };
        if let Some(en) = sec_v.opt_bool("enable", "seccomp") {
            if en {
                self.flags |= CFG_SECCOMP;
            } else {
                self.flags &= !CFG_SECCOMP;
            }
        }
        if let Some(ns_v) = sec_v.as_obj("seccomp").get("notify_settings") {
            self.seccomp_notify_settings
                .apply_json(ns_v, "seccomp.notify_settings");
        }
        if let Some(fields_v) = sec_v.as_obj("seccomp").get("fields") {
            for (k, v) in fields_v.as_obj("seccomp.fields") {
                let JsonValue::Bool(enabled) = v else {
                    fail_exit(&format!("config field 'seccomp.fields.{k}' must be a bool"));
                };
                let Some(&(_, bit)) = SECCOMP_FIELD_SPECS
                    .iter()
                    .find(|&&(name, _)| name == k.as_str())
                else {
                    fail_exit(&format!("unknown config field 'seccomp.fields.{k}'"));
                };
                self.seccomp_fields.set_bit(bit, *enabled);
            }
        }
        if let Some(arch_map_v) = sec_v.as_obj("seccomp").get("arch") {
            for (arch_key, arch_v) in arch_map_v.as_obj("seccomp.arch") {
                let arch = SeccompArch::parse(arch_key);
                let arch_ctx = format!("seccomp.arch.{arch_key}");
                let entry = self
                    .seccomp_arch
                    .entry(arch)
                    .or_insert_with(|| SeccompArchConfig::defaults(arch));
                if let Some(en) = arch_v.opt_bool("enable", &arch_ctx) {
                    entry.enable = en;
                }
                if let Some(act) = arch_v.opt_str("action", &arch_ctx) {
                    entry.action = SeccompAction::parse(&act);
                }
                if let Some(not) = arch_v.opt_str("notify", &arch_ctx) {
                    entry.notify = SeccompNotify::parse(&not);
                }
                entry.allow.extend(arch_v.opt_str_list("allow", &arch_ctx));
                if let Some(deny_v) = arch_v.as_obj(&arch_ctx).get("deny") {
                    let deny_ctx = format!("{arch_ctx}.deny");
                    for (notify_key, actions_v) in deny_v.as_obj(&deny_ctx) {
                        let notify = SeccompNotify::parse(notify_key);
                        let ctx = format!("{deny_ctx}.{notify_key}");
                        for (action_key, rules_v) in actions_v.as_obj(&ctx) {
                            let action = SeccompAction::parse(action_key);
                            let list = match rules_v {
                                JsonValue::Array(arr) => arr
                                    .iter()
                                    .map(|item| match item {
                                        JsonValue::Str(s) => s.clone(),
                                        _ => fail_exit(&format!(
                                            "non-string item in '{ctx}.{action_key}'"
                                        )),
                                    })
                                    .collect::<Vec<_>>(),
                                _ => fail_exit(&format!("'{ctx}.{action_key}' must be an array")),
                            };
                            if !list.is_empty() {
                                entry.deny.entry((notify, action)).or_default().extend(list);
                            }
                        }
                    }
                }
            }
        }
    }

    fn apply_json_bins_and_paths(&mut self, root: &JsonValue) {
        if let Some(paths_v) = root.as_obj("config").get("paths") {
            self.ro_system_paths = paths_v.opt_str_list("ro_system_paths", "paths");
            self.user_theme_subpaths = paths_v.opt_str_list("user_theme_subpaths", "paths");
            self.xdg_config_subpaths = paths_v.opt_str_list("xdg_config_subpaths", "paths");
            self.xdg_data_subpaths = paths_v.opt_str_list("xdg_data_subpaths", "paths");
            self.nvidia_nodes = paths_v.opt_str_list("nvidia_nodes", "paths");
            self.gpu_dev_nodes = paths_v.opt_str_list("gpu_dev_nodes", "paths");
            self.gpu_ro_paths = paths_v.opt_str_list("gpu_ro_paths", "paths");
            self.gamepad_dev_nodes = paths_v.opt_str_list("gamepad_dev_nodes", "paths");
            self.webcam_sys_path = paths_v
                .opt_str("webcam_sys_path", "paths")
                .unwrap_or_default();
            self.portal_etc_paths = paths_v.opt_str_list("portal_etc_paths", "paths");
            self.extra_runtime_ro_binds = paths_v.opt_str_list("extra_runtime_ro_binds", "paths");
        }

        if let Some(binds_v) = root.as_obj("config").get("binds") {
            let expand = |raw: Vec<String>| -> Vec<String> {
                raw.into_iter().map(|p| expand_env_path(&p)).collect()
            };
            self.rw_binds
                .extend(expand(binds_v.opt_str_list("rw", "binds")));
            self.ro_binds
                .extend(expand(binds_v.opt_str_list("ro", "binds")));
            self.dev_binds
                .extend(expand(binds_v.opt_str_list("dev", "binds")));
            self.mkdir_dirs
                .extend(expand(binds_v.opt_str_list("mkdir", "binds")));
        }

        if let Some(env_v) = root.as_obj("config").get("env") {
            for (k, v) in env_v.as_obj("env") {
                match v {
                    JsonValue::Str(s) => {
                        self.env_overrides
                            .insert(k.clone(), Some(expand_env_path(s)));
                    }
                    JsonValue::Null => {
                        self.env_overrides.insert(k.clone(), None);
                    }
                    _ => fail_exit(&format!("config field 'env.{k}' must be a string or null")),
                }
            }
        }

        if let Some(bins_v) = root.as_obj("config").get("bins") {
            for (k, v) in bins_v.as_obj("bins") {
                let JsonValue::Str(s) = v else {
                    fail_exit(&format!("binary path 'bins.{k}' must be a string"));
                };
                let pb = PathBuf::from(s);
                match k.as_str() {
                    "bwrap" => self.bwrap_bin = pb,
                    "sb_executor" => self.executor_path = pb,
                    "dbus_proxy" => self.dbus_proxy_bin = pb,
                    "pasta" => self.pasta_bin = pb,
                    "xwayland_satellite" => self.xwayland_satellite_bin = pb,
                    "singbox" => self.singbox_bin = pb,
                    "rust_bridge" => self.rust_bridge_bin = pb,
                    "app2unit" => self.app2unit_bin = pb,
                    "systemctl" => self.systemctl_bin = pb,
                    "vpnify" => self.vpnify_bin = pb,
                    "notify_send" => self.notify_send_bin = pb,
                    "gdbus" => self.gdbus_bin = pb,
                    "pw_v4l2" => self.pw_v4l2_bin = pb,
                    _ => {}
                }
            }
        }
    }

    fn apply_json_wayland(&mut self, root: &JsonValue) {
        let Some(wl_v) = root.as_obj("config").get("wayland") else {
            return;
        };
        if let Some(mode) = wl_v.opt_str("mode", "wayland") {
            self.wayland_mode = mode;
        }
        let Some(cf_v) = wl_v.as_obj("wayland").get("clipboard_filter") else {
            return;
        };
        if let Some(en) = cf_v.opt_bool("enable", "wayland.clipboard_filter") {
            self.clipboard_filter.enable = en;
        }
        if let Some(nv) = cf_v.as_obj("wayland.clipboard_filter").get("notify") {
            let ctx = "wayland.clipboard_filter.notify";
            if let Some(en) = nv.opt_bool("enable", ctx) {
                self.clipboard_filter.notify.enable = en;
            }
            self.clipboard_filter.notify.settings.apply_json(nv, ctx);
            if let Some(b) = nv.opt_bool("external", ctx) {
                self.clipboard_filter
                    .notify
                    .set_cat(CLIP_NOTIFY_EXTERNAL, b);
            }
            if let Some(b) = nv.opt_bool("blocked", ctx) {
                self.clipboard_filter.notify.set_cat(CLIP_NOTIFY_BLOCKED, b);
            }
            if let Some(b) = nv.opt_bool("portal", ctx) {
                self.clipboard_filter.notify.set_cat(CLIP_NOTIFY_PORTAL, b);
            }
            if let Some(b) = nv.opt_bool("key_combo", ctx) {
                self.clipboard_filter
                    .notify
                    .set_cat(CLIP_NOTIFY_KEY_COMBO, b);
            }
            if let Some(b) = nv.opt_bool("self", ctx) {
                self.clipboard_filter.notify.set_cat(CLIP_NOTIFY_SELF, b);
            }
        }
        if let Some(sv) = cf_v.as_obj("wayland.clipboard_filter").get("self") {
            let ctx = "wayland.clipboard_filter.self";
            if let Some(en) = sv.opt_bool("enable", ctx) {
                self.clipboard_filter.self_cfg.enable = en;
            }
            if let Some(pv) = sv.as_obj(ctx).get("portal") {
                let pctx = "wayland.clipboard_filter.self.portal";
                if let Some(en) = pv.opt_bool("enable", pctx) {
                    self.clipboard_filter.self_cfg.portal.enable = en;
                }
                if let Some(ms) = pv.opt_u64("timeout_ms", pctx) {
                    self.clipboard_filter.self_cfg.portal.timeout_ms = ms;
                }
            }
            if let Some(kv) = sv.as_obj(ctx).get("key_combo") {
                let kctx = "wayland.clipboard_filter.self.key_combo";
                if let Some(en) = kv.opt_bool("enable", kctx) {
                    self.clipboard_filter.self_cfg.key_combo.enable = en;
                }
                if kv.as_obj(kctx).contains_key("combos") {
                    self.clipboard_filter.self_cfg.key_combo.combos =
                        kv.opt_str_list("combos", kctx);
                }
                if let Some(ms) = kv.opt_u64("timeout_ms", kctx) {
                    self.clipboard_filter.self_cfg.key_combo.timeout_ms = ms;
                }
            }
        }
    }

    fn expand_config_paths(&mut self, root: &JsonValue) {
        let expand = |p: &Path| -> PathBuf {
            let raw = p.to_string_lossy();
            if raw.is_empty() {
                return p.to_path_buf();
            }
            PathBuf::from(expand_env_path(&raw))
        };
        self.singbox_config = expand(&self.singbox_config);
        self.syscalls_file = expand(&self.syscalls_file);
        self.wayland_protocols_file = expand(&self.wayland_protocols_file);
        for (key, dir_slot, mode_slot) in [
            ("x11_dir", &mut self.x11_dir, &mut self.x11_mode),
            ("shm_dir", &mut self.shm_dir, &mut self.shm_mode),
            ("tmp_dir", &mut self.tmp_dir, &mut self.tmp_mode),
        ] {
            *dir_slot = root
                .opt_str(key, "config")
                .map(|v| v.trim().to_string())
                .filter(|t| !t.is_empty())
                .map(|t| expand(Path::new(&t)));
            if dir_slot.is_some() {
                *mode_slot = "dir".into();
            }
        }
    }

    fn from_optional_json(opt: Option<&JsonValue>) -> Self {
        let mut cfg = Self::defaults();
        let Some(root) = opt else {
            return cfg;
        };

        if let Some(v) = root.opt_str("network", "config") {
            cfg.network = v;
        }
        if let Some(v) = root.opt_str("x11", "config") {
            cfg.x11_mode = v;
        }
        if let Some(v) = root.opt_str("pulse", "config") {
            cfg.pulse_mode = v;
        }
        if let Some(v) = root.opt_str("pipewire", "config") {
            cfg.pipewire_mode = v;
        }
        if let Some(v) = root.opt_str("microphone", "config") {
            cfg.microphone = AudioGateMode::parse("microphone", &v);
        }
        if let Some(v) = root.opt_str("stream_audio", "config") {
            cfg.stream_audio = AudioGateMode::parse("stream_audio", &v);
        }
        if let Some(v) = root.opt_str("webcam", "config") {
            cfg.webcam = WebcamMode::parse(&v);
        }
        if let Some(v) = root.opt_str("shm", "config") {
            cfg.shm_mode = v;
        }
        if let Some(v) = root.opt_str("tmp", "config") {
            cfg.tmp_mode = v;
        }
        if let Some(v) = root.opt_str("singbox_config", "config") {
            cfg.singbox_config = PathBuf::from(v);
        }
        if let Some(v) = root.opt_str("syscalls_file", "config") {
            cfg.syscalls_file = PathBuf::from(v);
        }
        if let Some(v) = root.opt_str("wayland_protocols_file", "config") {
            cfg.wayland_protocols_file = PathBuf::from(v);
        }
        if let Some(v) = root.opt_str("fhs_env", "config") {
            let expanded = expand_env_path(&v);
            cfg.fhs_env = Some(FhsEnvSpec::load(Path::new(&expanded)));
        }

        cfg.apply_json_bools(root);
        cfg.apply_json_wayland(root);
        cfg.apply_json_dbus(root);
        cfg.apply_json_seccomp(root);
        cfg.apply_json_bins_and_paths(root);

        cfg.expand_config_paths(root);

        for raw in root.opt_str_list("bridges", "config") {
            if let Some(rule) = parse_bridge_arg(&raw) {
                cfg.bridges.push(rule);
            } else {
                fail_exit(&format!("invalid bridge specification '{raw}' in config"));
            }
        }
        cfg.bwrap_extra_args
            .extend(root.opt_str_list("bwrap_args", "config"));
        cfg.pasta_args
            .extend(root.opt_str_list("pasta_args", "config"));
        if let Some(v) = root.opt_str("pasta_dns", "config") {
            cfg.pasta_dns = v;
        }
        if let Some(v) = root.opt_str("singbox_bridge", "config") {
            cfg.singbox_bridge = v;
        }

        cfg
    }
}

struct DbusProxyHandle {
    child: Child,
    _sync_r: OwnedFd,
}

#[derive(Default)]
struct HelperProcesses {
    wayland_proxy: Option<WaylandProxyHandle>,
    xwayland_satellite: Option<Child>,
    dbus_proxy: Option<DbusProxyHandle>,
    system_dbus_proxy: Option<DbusProxyHandle>,
    singbox_bridge: Option<Child>,
    pasta: Option<Child>,
    bridges: Vec<Child>,
}

fn parse_bridge_arg(arg: &str) -> Option<BridgeRule> {
    let parts: Vec<&str> = arg.splitn(3, ':').collect();
    if parts.len() < 2 {
        return None;
    }
    let direction = match parts[0].to_lowercase().as_str() {
        "from" | "from-sandbox" | "out" => BridgeDirection::FromSandbox,
        "to" | "to-sandbox" | "in" => BridgeDirection::ToSandbox,
        _ => return None,
    };

    let (address, raw_ports) = if parts.len() == 2 {
        ("127.0.0.1".to_string(), parts[1].to_string())
    } else {
        (parts[1].to_string(), parts[2].to_string())
    };
    let clean_ports = raw_ports.trim_matches(|c| c == '[' || c == ']').to_string();
    if clean_ports.is_empty() {
        return None;
    }

    Some(BridgeRule {
        direction,
        address,
        ports: clean_ports,
    })
}

const fn is_var_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

const fn is_var_cont(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn expand_env_path(path_str: &str) -> String {
    let mut input = path_str.to_string();
    if input.starts_with("~/")
        && let Ok(home) = env::var("HOME")
    {
        input = format!("{home}/{}", &input[2..]);
    }
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut idx = 0;
    while idx < bytes.len() {
        if bytes[idx] != b'$' {
            let ch_start = idx;
            idx += 1;
            while idx < bytes.len() && bytes[idx] != b'$' {
                idx += 1;
            }
            out.push_str(&input[ch_start..idx]);
            continue;
        }
        if idx + 1 < bytes.len() && bytes[idx + 1] == b'{' {
            let name_start = idx + 2;
            let mut pos = name_start;
            if pos < bytes.len() && is_var_start(bytes[pos]) {
                pos += 1;
                while pos < bytes.len() && is_var_cont(bytes[pos]) {
                    pos += 1;
                }
                let name = &input[name_start..pos];
                if pos < bytes.len() && bytes[pos] == b'}' {
                    if let Ok(val) = env::var(name) {
                        out.push_str(&val);
                    } else {
                        out.push_str(&input[idx..=pos]);
                    }
                    idx = pos + 1;
                    continue;
                }
                if pos + 1 < bytes.len()
                    && bytes[pos] == b':'
                    && bytes[pos + 1] == b'-'
                    && let Some(rel_end) = input[pos + 2..].find('}')
                {
                    let end = pos + 2 + rel_end;
                    let fallback = &input[pos + 2..end];
                    match env::var(name) {
                        Ok(val) if !val.is_empty() => out.push_str(&val),
                        _ => out.push_str(fallback),
                    }
                    idx = end + 1;
                    continue;
                }
            }
        } else if idx + 1 < bytes.len() && is_var_start(bytes[idx + 1]) {
            let name_start = idx + 1;
            let mut pos = name_start + 1;
            while pos < bytes.len() && is_var_cont(bytes[pos]) {
                pos += 1;
            }
            let name = &input[name_start..pos];
            if let Ok(val) = env::var(name) {
                out.push_str(&val);
            } else {
                out.push_str(&input[idx..pos]);
            }
            idx = pos;
            continue;
        }
        out.push('$');
        idx += 1;
    }
    out
}

fn parse_subsystem_flag(args: &[String], i: &mut usize, subs: &mut u32) -> bool {
    match args[*i].as_str() {
        "--gpu" => {
            *subs |= SUBSYS_GPU;
            *i += 1;
            true
        }
        "--no-gpu" => {
            *subs &= !SUBSYS_GPU;
            *i += 1;
            true
        }
        "--gamepad" => {
            *subs |= SUBSYS_GAMEPAD;
            *i += 1;
            true
        }
        "--no-gamepad" => {
            *subs &= !SUBSYS_GAMEPAD;
            *i += 1;
            true
        }
        _ => false,
    }
}

fn parse_dbus_arg(cfg: &mut SandboxConfig, args: &[String], i: &mut usize) -> bool {
    let arg = &args[*i];
    let has_next = *i + 1 < args.len();
    if let Some(talk) = arg.strip_prefix("--system-dbus-talk=") {
        cfg.system_dbus_talk.push(talk.into());
        cfg.flags |= CFG_SYSTEM_DBUS;
        *i += 1;
    } else if let Some(own) = arg.strip_prefix("--system-dbus-own=") {
        cfg.system_dbus_own.push(own.into());
        cfg.flags |= CFG_SYSTEM_DBUS;
        *i += 1;
    } else if let Some(see) = arg.strip_prefix("--system-dbus-see=") {
        cfg.system_dbus_see.push(see.into());
        cfg.flags |= CFG_SYSTEM_DBUS;
        *i += 1;
    } else if let Some(call) = arg.strip_prefix("--system-dbus-call=") {
        cfg.system_dbus_calls.push(call.into());
        cfg.flags |= CFG_SYSTEM_DBUS;
        *i += 1;
    } else if arg == "--system-dbus-talk" && has_next {
        cfg.system_dbus_talk.push(args[*i + 1].clone());
        cfg.flags |= CFG_SYSTEM_DBUS;
        *i += 2;
    } else if arg == "--system-dbus-own" && has_next {
        cfg.system_dbus_own.push(args[*i + 1].clone());
        cfg.flags |= CFG_SYSTEM_DBUS;
        *i += 2;
    } else if arg == "--system-dbus-see" && has_next {
        cfg.system_dbus_see.push(args[*i + 1].clone());
        cfg.flags |= CFG_SYSTEM_DBUS;
        *i += 2;
    } else if arg == "--system-dbus-call" && has_next {
        cfg.system_dbus_calls.push(args[*i + 1].clone());
        cfg.flags |= CFG_SYSTEM_DBUS;
        *i += 2;
    } else if arg == "--system-dbus-arg" && has_next {
        cfg.system_dbus_extra_args.push(args[*i + 1].clone());
        cfg.flags |= CFG_SYSTEM_DBUS;
        *i += 2;
    } else if let Some(talk) = arg.strip_prefix("--dbus-talk=") {
        cfg.dbus_talk.push(talk.into());
        *i += 1;
    } else if let Some(own) = arg.strip_prefix("--dbus-own=") {
        cfg.dbus_own.push(own.into());
        *i += 1;
    } else if let Some(see) = arg.strip_prefix("--dbus-see=") {
        cfg.dbus_see.push(see.into());
        *i += 1;
    } else if let Some(call) = arg.strip_prefix("--dbus-call=") {
        cfg.dbus_calls.push(call.into());
        *i += 1;
    } else if (arg == "--talk" || arg == "--dbus-talk") && has_next {
        cfg.dbus_talk.push(args[*i + 1].clone());
        *i += 2;
    } else if (arg == "--own" || arg == "--dbus-own") && has_next {
        cfg.dbus_own.push(args[*i + 1].clone());
        *i += 2;
    } else if (arg == "--see" || arg == "--dbus-see") && has_next {
        cfg.dbus_see.push(args[*i + 1].clone());
        *i += 2;
    } else if (arg == "--call" || arg == "--dbus-call") && has_next {
        cfg.dbus_calls.push(args[*i + 1].clone());
        *i += 2;
    } else if arg == "--dbus-arg" && has_next {
        cfg.dbus_extra_args.push(args[*i + 1].clone());
        *i += 2;
    } else {
        return false;
    }
    true
}

fn parse_audio_display_arg(cfg: &mut SandboxConfig, args: &[String], i: &mut usize) -> bool {
    let has_next = *i + 1 < args.len();
    match args[*i].as_str() {
        "--pulse" if has_next => {
            cfg.pulse_mode.clone_from(&args[*i + 1]);
            *i += 2;
        }
        "--pipewire" if has_next => {
            cfg.pipewire_mode.clone_from(&args[*i + 1]);
            *i += 2;
        }
        "--microphone" if has_next => {
            cfg.microphone = AudioGateMode::parse("microphone", &args[*i + 1]);
            *i += 2;
        }
        "--stream-audio" if has_next => {
            cfg.stream_audio = AudioGateMode::parse("stream_audio", &args[*i + 1]);
            *i += 2;
        }
        "--audio" => {
            cfg.pulse_mode = "sandboxed".into();
            cfg.pipewire_mode = "sandboxed".into();
            *i += 1;
        }
        "--no-audio" => {
            cfg.pulse_mode = "off".into();
            cfg.pipewire_mode = "off".into();
            *i += 1;
        }
        "--no-pulse" => {
            cfg.pulse_mode = "off".into();
            *i += 1;
        }
        "--no-pipewire" => {
            cfg.pipewire_mode = "off".into();
            *i += 1;
        }
        "--wayland" => {
            if has_next && !args[*i + 1].starts_with('-') {
                cfg.wayland_mode.clone_from(&args[*i + 1]);
                *i += 2;
            } else {
                cfg.wayland_mode = "sandboxed".into();
                *i += 1;
            }
            cfg.cli_attach_env_mask |= CLI_ENV_WAYLAND;
        }
        "--no-wayland" => {
            cfg.wayland_mode = "off".into();
            cfg.cli_attach_env_mask |= CLI_ENV_WAYLAND;
            *i += 1;
        }
        "--x11" => {
            cfg.x11_dir = None;
            if has_next && !args[*i + 1].starts_with('-') {
                cfg.x11_mode.clone_from(&args[*i + 1]);
                *i += 2;
            } else {
                cfg.x11_mode = "sandboxed".into();
                *i += 1;
            }
            cfg.cli_attach_env_mask |= CLI_ENV_X11;
        }
        "--no-x11" => {
            cfg.x11_dir = None;
            cfg.x11_mode = "off".into();
            cfg.cli_attach_env_mask |= CLI_ENV_X11;
            *i += 1;
        }
        "--x11-dir" if has_next => {
            set_dir_override(&mut cfg.x11_dir, &args[*i + 1], i);
            cfg.x11_mode = if cfg.x11_dir.is_some() {
                "dir".into()
            } else {
                "off".into()
            };
            cfg.cli_attach_env_mask |= CLI_ENV_X11;
        }
        _ => return false,
    }
    true
}

fn parse_seccomp_notify_arg(cfg: &mut SandboxConfig, args: &[String], i: &mut usize) -> bool {
    let has_next = *i + 1 < args.len();
    match args[*i].as_str() {
        "--seccomp-notify" if has_next => {
            let notify = SeccompNotify::parse(&args[*i + 1]);
            match cfg.cli_seccomp_arch {
                Some(arch) => {
                    if let Some(ac) = cfg.seccomp_arch.get_mut(&arch) {
                        ac.notify = notify;
                    }
                }
                None => {
                    for ac in cfg.seccomp_arch.values_mut() {
                        ac.notify = notify;
                    }
                }
            }
            *i += 2;
        }
        "--seccomp-notify-urgency" if has_next => {
            cfg.seccomp_notify_settings
                .urgency
                .clone_from(&args[*i + 1]);
            *i += 2;
        }
        "--seccomp-notify-timeout" if has_next => {
            cfg.seccomp_notify_settings.timeout_ms =
                parse_cli_u64(&args[*i + 1], "--seccomp-notify-timeout");
            *i += 2;
        }
        "--seccomp-notify-sound" => {
            cfg.seccomp_notify_settings.sound = true;
            *i += 1;
        }
        "--no-seccomp-notify-sound" => {
            cfg.seccomp_notify_settings.sound = false;
            *i += 1;
        }
        _ => return false,
    }
    true
}

fn parse_seccomp_rule_cli_arg(cfg: &mut SandboxConfig, args: &[String], i: &mut usize) -> bool {
    let has_next = *i + 1 < args.len();
    match args[*i].as_str() {
        "--seccomp-fields" if has_next => {
            cfg.seccomp_fields.apply_cli_spec(&args[*i + 1]);
            *i += 2;
        }
        "--seccomp-clear" => {
            cfg.seccomp_cli_ops.push(SeccompCliOp {
                arch: cfg.cli_seccomp_arch,
                kind: SeccompCliOpKind::Clear,
            });
            *i += 1;
        }
        "--seccomp-allow" if has_next => {
            for item in args[*i + 1]
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                cfg.seccomp_cli_ops.push(SeccompCliOp {
                    arch: cfg.cli_seccomp_arch,
                    kind: SeccompCliOpKind::Allow(item.to_string()),
                });
            }
            *i += 2;
        }
        "--seccomp-block" if has_next => {
            for item in args[*i + 1]
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                cfg.seccomp_cli_ops.push(SeccompCliOp {
                    arch: cfg.cli_seccomp_arch,
                    kind: SeccompCliOpKind::Block(item.to_string()),
                });
            }
            *i += 2;
        }
        "--seccomp-deny" if has_next => {
            let mut parts = args[*i + 1].splitn(3, ':');
            let (Some(n_str), Some(a_str), Some(csv)) = (parts.next(), parts.next(), parts.next())
            else {
                fail_exit("--seccomp-deny requires <notify>:<action>:<CSV_RULES>");
            };
            let notify = SeccompNotify::parse(n_str.trim());
            let action = SeccompAction::parse(a_str.trim());
            for item in csv.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                cfg.seccomp_cli_ops.push(SeccompCliOp {
                    arch: cfg.cli_seccomp_arch,
                    kind: SeccompCliOpKind::Deny(notify, action, item.to_string()),
                });
            }
            *i += 2;
        }
        "--seccomp-file" if has_next => {
            let path = PathBuf::from(expand_env_path(&args[*i + 1]));
            cfg.seccomp_cli_ops.push(SeccompCliOp {
                arch: cfg.cli_seccomp_arch,
                kind: SeccompCliOpKind::File(path),
            });
            cfg.flags |= CFG_SECCOMP;
            *i += 2;
        }
        "--seccomp-list" => {
            cfg.flags |= CFG_SECCOMP_LIST;
            *i += 1;
        }
        "--edit-seccomp" => {
            cfg.flags |= CFG_EDIT_SECCOMP | CFG_SECCOMP;
            *i += 1;
        }
        _ => return false,
    }
    true
}

fn parse_seccomp_arg(cfg: &mut SandboxConfig, args: &[String], i: &mut usize) -> bool {
    if parse_seccomp_notify_arg(cfg, args, i) || parse_seccomp_rule_cli_arg(cfg, args, i) {
        return true;
    }
    let has_next = *i + 1 < args.len();
    match args[*i].as_str() {
        "--seccomp-arch" if has_next => {
            let raw = args[*i + 1].trim();
            cfg.cli_seccomp_arch = if raw == "all" {
                None
            } else {
                Some(SeccompArch::parse(raw))
            };
            *i += 2;
        }
        "--seccomp" => {
            cfg.flags |= CFG_SECCOMP;
            if let Some(arch) = cfg.cli_seccomp_arch
                && let Some(ac) = cfg.seccomp_arch.get_mut(&arch)
            {
                ac.enable = true;
            }
            *i += 1;
        }
        "--no-seccomp" => {
            if let Some(arch) = cfg.cli_seccomp_arch {
                if let Some(ac) = cfg.seccomp_arch.get_mut(&arch) {
                    ac.enable = false;
                }
            } else {
                cfg.flags &= !CFG_SECCOMP;
            }
            *i += 1;
        }
        "--seccomp-action" if has_next => {
            let action = SeccompAction::parse(&args[*i + 1]);
            match cfg.cli_seccomp_arch {
                Some(arch) => {
                    if let Some(ac) = cfg.seccomp_arch.get_mut(&arch) {
                        ac.action = action;
                    }
                }
                None => {
                    for ac in cfg.seccomp_arch.values_mut() {
                        ac.action = action;
                    }
                }
            }
            *i += 2;
        }
        _ => return false,
    }
    true
}

fn parse_runtime_dir_arg(cfg: &mut SandboxConfig, args: &[String], i: &mut usize) -> bool {
    let has_next = *i + 1 < args.len();
    if !has_next {
        return false;
    }
    match args[*i].as_str() {
        "--shm" => {
            cfg.shm_dir = None;
            cfg.shm_mode.clone_from(&args[*i + 1]);
            *i += 2;
        }
        "--tmp" => {
            cfg.tmp_dir = None;
            cfg.tmp_mode.clone_from(&args[*i + 1]);
            *i += 2;
        }
        "--shm-dir" => {
            set_dir_override(&mut cfg.shm_dir, &args[*i + 1], i);
            cfg.shm_mode = if cfg.shm_dir.is_some() {
                "dir".into()
            } else {
                "sandboxed".into()
            };
        }
        "--tmp-dir" => {
            set_dir_override(&mut cfg.tmp_dir, &args[*i + 1], i);
            cfg.tmp_mode = if cfg.tmp_dir.is_some() {
                "dir".into()
            } else {
                "sandboxed".into()
            };
        }
        _ => return false,
    }
    true
}

fn parse_system_state_arg(cfg: &mut SandboxConfig, args: &[String], i: &mut usize) -> bool {
    if parse_runtime_dir_arg(cfg, args, i) {
        return true;
    }
    let has_next = *i + 1 < args.len();
    match args[*i].as_str() {
        "--dbus" => {
            if has_next && !args[*i + 1].starts_with('-') {
                cfg.dbus_mode.clone_from(&args[*i + 1]);
                if cfg.dbus_mode == "off" {
                    cfg.flags &= !CFG_DBUS;
                } else {
                    cfg.flags |= CFG_DBUS;
                }
                *i += 2;
            } else {
                cfg.dbus_mode = "sandboxed".into();
                cfg.flags |= CFG_DBUS;
                *i += 1;
            }
            cfg.cli_attach_env_mask |= CLI_ENV_DBUS;
        }
        "--no-dbus" => {
            cfg.dbus_mode = "off".into();
            cfg.flags &= !CFG_DBUS;
            cfg.cli_attach_env_mask |= CLI_ENV_DBUS;
            *i += 1;
        }
        "--system-dbus" => {
            cfg.flags |= CFG_SYSTEM_DBUS;
            cfg.cli_attach_env_mask |= CLI_ENV_SYS_DBUS;
            *i += 1;
        }
        "--no-system-dbus" => {
            cfg.flags &= !CFG_SYSTEM_DBUS;
            cfg.cli_attach_env_mask |= CLI_ENV_SYS_DBUS;
            *i += 1;
        }
        "--share-ipc" => {
            cfg.flags |= CFG_SHARE_IPC;
            *i += 1;
        }
        "--unshare-ipc" => {
            cfg.flags &= !CFG_SHARE_IPC;
            *i += 1;
        }
        "--portals" => {
            cfg.flags |= CFG_PORTALS;
            *i += 1;
        }
        "--no-portals" => {
            cfg.flags &= !CFG_PORTALS;
            *i += 1;
        }
        "--flatpak-info" => {
            cfg.flags |= CFG_FLATPAK_INFO;
            *i += 1;
        }
        "--tmpfs" => {
            cfg.flags |= CFG_TMPFS;
            *i += 1;
        }
        "--no-tmpfs" => {
            cfg.flags &= !CFG_TMPFS;
            *i += 1;
        }
        "--share-pid" => {
            cfg.flags |= CFG_SHARE_PID;
            *i += 1;
        }
        "--unshare-pid" => {
            cfg.flags &= !CFG_SHARE_PID;
            *i += 1;
        }
        "--landlock" => {
            cfg.flags |= CFG_LANDLOCK;
            *i += 1;
        }
        "--no-landlock" => {
            cfg.flags &= !CFG_LANDLOCK;
            *i += 1;
        }
        _ => return false,
    }
    true
}

fn set_dir_override(slot: &mut Option<PathBuf>, raw: &str, i: &mut usize) {
    let expanded = expand_env_path(raw.trim());
    *slot = (!expanded.is_empty()).then(|| PathBuf::from(expanded));
    *i += 2;
}

fn parse_bind_arg(cfg: &mut SandboxConfig, args: &[String], i: &mut usize) -> bool {
    let arg = &args[*i];
    let has_next = *i + 1 < args.len();
    if let Some(val) = arg.strip_prefix("--rw=") {
        cfg.rw_binds.push(expand_env_path(val));
        *i += 1;
    } else if let Some(val) = arg.strip_prefix("--ro=") {
        cfg.ro_binds.push(expand_env_path(val));
        *i += 1;
    } else if let Some(val) = arg.strip_prefix("--dev=") {
        cfg.dev_binds.push(expand_env_path(val));
        *i += 1;
    } else if let Some(val) = arg.strip_prefix("--mkdir=") {
        cfg.mkdir_dirs.push(expand_env_path(val));
        *i += 1;
    } else if (arg == "--rw" || arg == "--bind-rw") && has_next {
        cfg.rw_binds.push(expand_env_path(&args[*i + 1]));
        *i += 2;
    } else if (arg == "--ro" || arg == "--bind-ro") && has_next {
        cfg.ro_binds.push(expand_env_path(&args[*i + 1]));
        *i += 2;
    } else if (arg == "--dev" || arg == "--bind-dev") && has_next {
        cfg.dev_binds.push(expand_env_path(&args[*i + 1]));
        *i += 2;
    } else if arg == "--mkdir" && has_next {
        cfg.mkdir_dirs.push(expand_env_path(&args[*i + 1]));
        *i += 2;
    } else {
        return false;
    }
    true
}

fn parse_bins_and_net_arg(cfg: &mut SandboxConfig, args: &[String], i: &mut usize) -> bool {
    let has_next = *i + 1 < args.len();
    let expand = |s: &str| PathBuf::from(expand_env_path(s));
    match args[*i].as_str() {
        "--config" if has_next => *i += 2,
        s if s.starts_with("--config=") => *i += 1,
        "--singbox-bin" if has_next => {
            cfg.singbox_bin = expand(&args[*i + 1]);
            *i += 2;
        }
        "--singbox-config" if has_next => {
            cfg.singbox_config = expand(&args[*i + 1]);
            *i += 2;
        }
        "--singbox-json" if has_next => {
            cfg.singbox_json = Some(args[*i + 1].clone());
            *i += 2;
        }
        "--edit-singbox" => {
            cfg.flags |= CFG_EDIT_SINGBOX;
            *i += 1;
        }
        "--dbus-proxy-bin" if has_next => {
            cfg.dbus_proxy_bin = expand(&args[*i + 1]);
            *i += 2;
        }
        "--gdbus-bin" if has_next => {
            cfg.gdbus_bin = expand(&args[*i + 1]);
            *i += 2;
        }
        "--pasta-bin" if has_next => {
            cfg.pasta_bin = expand(&args[*i + 1]);
            *i += 2;
        }
        "--pasta-arg" if has_next => {
            cfg.pasta_args.push(args[*i + 1].clone());
            *i += 2;
        }
        "--xwayland-satellite-bin" if has_next => {
            cfg.xwayland_satellite_bin = expand(&args[*i + 1]);
            *i += 2;
        }
        "--executor-bin" if has_next => {
            cfg.executor_path = expand(&args[*i + 1]);
            *i += 2;
        }
        "--bwrap-bin" if has_next => {
            cfg.bwrap_bin = expand(&args[*i + 1]);
            *i += 2;
        }
        "--rust-bridge-bin" if has_next => {
            cfg.rust_bridge_bin = expand(&args[*i + 1]);
            *i += 2;
        }
        "--app2unit-bin" if has_next => {
            cfg.app2unit_bin = expand(&args[*i + 1]);
            *i += 2;
        }
        "--systemctl-bin" if has_next => {
            cfg.systemctl_bin = expand(&args[*i + 1]);
            *i += 2;
        }
        "--vpnify-bin" if has_next => {
            cfg.vpnify_bin = expand(&args[*i + 1]);
            *i += 2;
        }
        "--notify-send-bin" if has_next => {
            cfg.notify_send_bin = expand(&args[*i + 1]);
            *i += 2;
        }
        "--pw-v4l2-bin" if has_next => {
            cfg.pw_v4l2_bin = expand(&args[*i + 1]);
            *i += 2;
        }
        "--syscalls-file" if has_next => {
            cfg.syscalls_file = expand(&args[*i + 1]);
            *i += 2;
        }
        "--wayland-protocols-file" if has_next => {
            cfg.wayland_protocols_file = expand(&args[*i + 1]);
            *i += 2;
        }
        "--net" if has_next => {
            cfg.network.clone_from(&args[*i + 1]);
            *i += 2;
        }
        "--no-net" => {
            cfg.network = "off".into();
            *i += 1;
        }
        _ => return false,
    }
    true
}

fn apply_cli_env_flag(cfg: &mut SandboxConfig, flag: &str, val: &str) {
    match flag {
        "--env" => {
            if let Some((k, v)) = val.split_once('=')
                && !k.is_empty()
            {
                cfg.env_overrides.insert(k.to_string(), Some(v.to_string()));
                cfg.cli_env_overrides
                    .insert(k.to_string(), Some(v.to_string()));
            } else {
                fail_exit(&format!("invalid --env '{val}', expected KEY=VAL"));
            }
        }
        "--unsetenv" => {
            if val.is_empty() || val.contains('=') {
                fail_exit(&format!("invalid --unsetenv '{val}'"));
            }
            cfg.env_overrides.insert(val.to_string(), None);
            cfg.cli_env_overrides.insert(val.to_string(), None);
        }
        _ => {}
    }
}

fn parse_misc_arg(cfg: &mut SandboxConfig, args: &[String], i: &mut usize) -> bool {
    let has_next = *i + 1 < args.len();
    match args[*i].as_str() {
        "-h" | "--help" => print_help_and_exit(),
        "--bwrap-arg" if has_next => {
            cfg.bwrap_extra_args.push(args[*i + 1].clone());
            *i += 2;
        }
        "-v" | "--verbose" => {
            cfg.flags |= CFG_VERBOSE;
            unsafe { env::set_var("SB_RUN_VERBOSE", "1") };
            *i += 1;
        }
        "--cli" => {
            cfg.flags |= CFG_IS_CLI;
            *i += 1;
        }
        "--gui" => {
            cfg.flags &= !CFG_IS_CLI;
            *i += 1;
        }
        "--vpnify" => {
            cfg.flags |= CFG_USE_VPNIFY;
            *i += 1;
        }
        "--flatpak-portal" => {
            cfg.flags |= CFG_FLATPAK_PORTAL;
            *i += 1;
        }
        "--no-flatpak-portal" => {
            cfg.flags &= !CFG_FLATPAK_PORTAL;
            *i += 1;
        }
        "--bridge" if has_next => {
            if let Some(rule) = parse_bridge_arg(&args[*i + 1]) {
                cfg.bridges.push(rule);
            } else {
                fail_exit(&format!("invalid bridge specification '{}'", args[*i + 1]));
            }
            *i += 2;
        }
        "--inside-init" if has_next => {
            cfg.inside_init.push(args[*i + 1].clone());
            *i += 2;
        }
        "--env" | "--unsetenv" if has_next => {
            apply_cli_env_flag(cfg, args[*i].as_str(), &args[*i + 1]);
            *i += 2;
        }
        "--uid" if has_next => {
            cfg.custom_uid = Some(
                args[*i + 1]
                    .parse()
                    .unwrap_or_else(|_| fail_exit(&format!("invalid --uid '{}'", args[*i + 1]))),
            );
            *i += 2;
        }
        "--gid" if has_next => {
            cfg.custom_gid = Some(
                args[*i + 1]
                    .parse()
                    .unwrap_or_else(|_| fail_exit(&format!("invalid --gid '{}'", args[*i + 1]))),
            );
            *i += 2;
        }
        "--id" if has_next => {
            cfg.app_id.clone_from(&args[*i + 1]);
            *i += 2;
        }
        "--dir" if has_next => {
            cfg.custom_dir = Some(PathBuf::from(expand_env_path(&args[*i + 1])));
            *i += 2;
        }
        "--webcam" if has_next => {
            cfg.webcam = WebcamMode::parse(&args[*i + 1]);
            *i += 2;
        }
        "--fhs-env" if has_next => {
            let expanded = expand_env_path(&args[*i + 1]);
            cfg.fhs_env = Some(FhsEnvSpec::load(Path::new(&expanded)));
            *i += 2;
        }
        _ => return false,
    }
    true
}

fn parse_cli_u64(raw: &str, flag: &str) -> u64 {
    raw.parse::<u64>()
        .unwrap_or_else(|_| fail_exit(&format!("invalid {flag} value '{raw}'")))
}

fn parse_clipboard_filter_arg(cfg: &mut SandboxConfig, args: &[String], i: &mut usize) -> bool {
    let has_next = *i + 1 < args.len();
    let cf = &mut cfg.clipboard_filter;
    match args[*i].as_str() {
        "--clipboard-filter" => cf.enable = true,
        "--no-clipboard-filter" => cf.enable = false,
        "--clipboard-self" => cf.self_cfg.enable = true,
        "--no-clipboard-self" => cf.self_cfg.enable = false,
        "--clipboard-portal" => cf.self_cfg.portal.enable = true,
        "--no-clipboard-portal" => cf.self_cfg.portal.enable = false,
        "--clipboard-portal-timeout" if has_next => {
            cf.self_cfg.portal.timeout_ms =
                parse_cli_u64(&args[*i + 1], "--clipboard-portal-timeout");
            *i += 2;
            return true;
        }
        "--clipboard-combo" => cf.self_cfg.key_combo.enable = true,
        "--no-clipboard-combo" => cf.self_cfg.key_combo.enable = false,
        "--clipboard-combos" if has_next => {
            cf.self_cfg.key_combo.combos = args[*i + 1]
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect();
            *i += 2;
            return true;
        }
        "--clipboard-combo-timeout" if has_next => {
            cf.self_cfg.key_combo.timeout_ms =
                parse_cli_u64(&args[*i + 1], "--clipboard-combo-timeout");
            *i += 2;
            return true;
        }
        "--clipboard-notify" => cf.notify.enable = true,
        "--no-clipboard-notify" => cf.notify.enable = false,
        "--clipboard-notify-urgency" if has_next => {
            cf.notify.settings.urgency.clone_from(&args[*i + 1]);
            *i += 2;
            return true;
        }
        "--clipboard-notify-timeout" if has_next => {
            cf.notify.settings.timeout_ms =
                parse_cli_u64(&args[*i + 1], "--clipboard-notify-timeout");
            *i += 2;
            return true;
        }
        "--clipboard-notify-sound" => cf.notify.settings.sound = true,
        "--no-clipboard-notify-sound" => cf.notify.settings.sound = false,
        "--clipboard-notify-external" => cf.notify.set_cat(CLIP_NOTIFY_EXTERNAL, true),
        "--no-clipboard-notify-external" => cf.notify.set_cat(CLIP_NOTIFY_EXTERNAL, false),
        "--clipboard-notify-blocked" => cf.notify.set_cat(CLIP_NOTIFY_BLOCKED, true),
        "--no-clipboard-notify-blocked" => cf.notify.set_cat(CLIP_NOTIFY_BLOCKED, false),
        "--clipboard-notify-portal" => cf.notify.set_cat(CLIP_NOTIFY_PORTAL, true),
        "--no-clipboard-notify-portal" => cf.notify.set_cat(CLIP_NOTIFY_PORTAL, false),
        "--clipboard-notify-combo" => cf.notify.set_cat(CLIP_NOTIFY_KEY_COMBO, true),
        "--no-clipboard-notify-combo" => cf.notify.set_cat(CLIP_NOTIFY_KEY_COMBO, false),
        "--clipboard-notify-self" => cf.notify.set_cat(CLIP_NOTIFY_SELF, true),
        "--no-clipboard-notify-self" => cf.notify.set_cat(CLIP_NOTIFY_SELF, false),
        _ => return false,
    }
    *i += 1;
    true
}

fn validate_subsystem_modes(cfg: &SandboxConfig) {
    let check_mode = |name: &str, val: &str, allowed: &[&str]| {
        if !allowed.contains(&val) {
            fail_exit(&format!(
                "invalid {name} mode '{val}'; allowed: {allowed:?}"
            ));
        }
    };
    check_mode(
        "network",
        &cfg.network,
        &["sandboxed", "singbox", "passthrough", "off"],
    );
    check_mode(
        "wayland",
        &cfg.wayland_mode,
        &["sandboxed", "passthrough", "off"],
    );
    check_mode(
        "x11",
        &cfg.x11_mode,
        &["sandboxed", "passthrough", "dir", "off"],
    );
    check_mode(
        "pulse",
        &cfg.pulse_mode,
        &["sandboxed", "passthrough", "off"],
    );
    check_mode(
        "pipewire",
        &cfg.pipewire_mode,
        &["sandboxed", "passthrough", "off"],
    );
    check_mode("dbus", &cfg.dbus_mode, &["sandboxed", "passthrough", "off"]);
    check_mode(
        "shm",
        &cfg.shm_mode,
        &["sandboxed", "tmpfs", "passthrough", "dir"],
    );
    check_mode(
        "tmp",
        &cfg.tmp_mode,
        &["sandboxed", "tmpfs", "passthrough", "dir"],
    );
    if cfg.x11_mode == "dir" && cfg.x11_dir.is_none() {
        fail_exit("x11 == \"dir\" requires --x11-dir <PATH>");
    }
    if cfg.shm_mode == "dir" && cfg.shm_dir.is_none() {
        fail_exit("shm == \"dir\" requires --shm-dir <PATH>");
    }
    if cfg.tmp_mode == "dir" && cfg.tmp_dir.is_none() {
        fail_exit("tmp == \"dir\" requires --tmp-dir <PATH>");
    }
    check_mode(
        "seccomp.notify_settings.urgency",
        &cfg.seccomp_notify_settings.urgency,
        &["low", "normal", "critical"],
    );
    check_mode(
        "wayland.clipboard_filter.notify.urgency",
        &cfg.clipboard_filter.notify.settings.urgency,
        &["low", "normal", "critical"],
    );
    if (cfg.wayland_mode == "sandboxed"
        || (cfg.wayland_mode == "off" && cfg.x11_mode == "sandboxed"))
        && cfg.clipboard_filter.enable
        && cfg.clipboard_filter.self_cfg.enable
        && cfg.clipboard_filter.self_cfg.key_combo.enable
        && let Err(e) = parse_combo_list(&cfg.clipboard_filter.self_cfg.key_combo.combos)
    {
        fail_exit(&format!("invalid clipboard combo config: {e}"));
    }
}

fn rule_syscall_name(raw: &str) -> &str {
    let after_prio = raw
        .strip_prefix('@')
        .and_then(|s| s.split_once(':'))
        .map_or(raw, |(_, rest)| rest);
    after_prio
        .split_once(':')
        .map_or(after_prio, |(name, _)| name)
}

fn apply_seccomp_cli_ops(cfg: &mut SandboxConfig) {
    let ops = std::mem::take(&mut cfg.seccomp_cli_ops);
    for op in ops {
        let targets: Vec<SeccompArch> = op
            .arch
            .map_or_else(|| SeccompArch::ALL.to_vec(), |a| vec![a]);
        if let SeccompCliOpKind::File(ref path) = op.kind {
            let loaded = load_seccomp_file(path);
            for arch in targets {
                let Some(ac) = cfg.seccomp_arch.get_mut(&arch) else {
                    continue;
                };
                match &loaded {
                    LoadedSeccompFile::List(list) => ac.allow.clone_from(list),
                    LoadedSeccompFile::PerArch(map) => {
                        if let Some(list) = map.get(&arch) {
                            ac.allow.clone_from(list);
                        }
                    }
                }
            }
            continue;
        }
        for arch in targets {
            let Some(ac) = cfg.seccomp_arch.get_mut(&arch) else {
                continue;
            };
            match &op.kind {
                SeccompCliOpKind::Clear => ac.allow.clear(),
                SeccompCliOpKind::File(_) => {}
                SeccompCliOpKind::Allow(rule) => {
                    if !ac.allow.contains(rule) {
                        ac.allow.push(rule.clone());
                    }
                }
                SeccompCliOpKind::Block(rule) => {
                    let is_plain = !rule.starts_with('@') && !rule.contains(':');
                    if is_plain && !ac.allow.is_empty() {
                        ac.allow.retain(|entry| rule_syscall_name(entry) != rule);
                    } else {
                        ac.deny
                            .entry((ac.notify, ac.action))
                            .or_default()
                            .push(rule.clone());
                    }
                }
                SeccompCliOpKind::Deny(notify, action, rule) => {
                    ac.deny
                        .entry((*notify, *action))
                        .or_default()
                        .push(rule.clone());
                }
            }
        }
    }
}

fn parse_cli_args(json_cfg: Option<&JsonValue>, has_explicit_config: bool) -> SandboxConfig {
    let args: Vec<String> = env::args().collect();
    let mut cfg = SandboxConfig::from_optional_json(json_cfg);
    cfg.has_explicit_config = has_explicit_config;
    let mut i = 1;
    while i < args.len() {
        let handled = parse_subsystem_flag(&args, &mut i, &mut cfg.subsystems)
            || parse_audio_display_arg(&mut cfg, &args, &mut i)
            || parse_clipboard_filter_arg(&mut cfg, &args, &mut i)
            || parse_seccomp_arg(&mut cfg, &args, &mut i)
            || parse_system_state_arg(&mut cfg, &args, &mut i)
            || parse_dbus_arg(&mut cfg, &args, &mut i)
            || parse_bind_arg(&mut cfg, &args, &mut i)
            || parse_bins_and_net_arg(&mut cfg, &args, &mut i)
            || parse_misc_arg(&mut cfg, &args, &mut i);
        if handled {
            continue;
        }
        if args[i] == "--" {
            cfg.command = args[i + 1..].to_vec();
            break;
        }
        if !args[i].starts_with('-') {
            cfg.command = args[i..].to_vec();
            break;
        }
        fail_exit(&format!("unrecognized option '{}'", args[i]));
    }

    apply_seccomp_cli_ops(&mut cfg);

    if cfg.app_id.is_empty() {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let raw_name = cfg.command.first().map_or("app", |s| {
            Path::new(s)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("app")
        });
        let safe_name: String = raw_name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        cfg.app_id = format!("org.nixpak.{safe_name}_{ts:x}");
    } else if !cfg.app_id.contains('.') {
        cfg.app_id = format!("org.nixpak.{}", cfg.app_id);
    }

    validate_subsystem_modes(&cfg);
    cfg
}

fn require_binary(path: &Path, label: &str) {
    let s = path.to_string_lossy();
    if s.is_empty() {
        fail_exit(&format!("missing required {label} binary"));
    }
    if s.contains('/') {
        if !path.is_file() {
            fail_exit(&format!(
                "required {label} binary '{}' does not exist",
                path.display()
            ));
        }
        return;
    }
    if let Ok(path_env) = env::var("PATH") {
        for dir in env::split_paths(&path_env) {
            if dir.join(path).is_file() {
                return;
            }
        }
    }
    fail_exit(&format!("required {label} binary '{s}' not found in PATH"));
}

fn validate_required_binaries(cfg: &SandboxConfig) {
    require_binary(&cfg.bwrap_bin, "bwrap");
    require_binary(&cfg.executor_path, "sb-executor");
    if cfg.network == "singbox" {
        require_binary(&cfg.singbox_bin, "sing-box");
        require_binary(&cfg.rust_bridge_bin, "rust-bridge");
        if cfg.singbox_json.is_none()
            && (cfg.singbox_config.as_os_str().is_empty() || !cfg.singbox_config.is_file())
        {
            fail_exit("missing required singbox_config for network == \"singbox\"");
        }
    }
    if cfg.network == "sandboxed" {
        require_binary(&cfg.pasta_bin, "pasta");
    }
    if cfg.wayland_mode == "sandboxed" || (cfg.wayland_mode == "off" && cfg.x11_mode == "sandboxed")
    {
        if cfg.wayland_protocols_file.as_os_str().is_empty()
            || !cfg.wayland_protocols_file.is_file()
        {
            fail_exit("missing required wayland_protocols_file when wayland == \"sandboxed\"");
        }
        if cfg.clipboard_filter.enable && cfg.clipboard_filter.notify.enable {
            require_binary(&cfg.notify_send_bin, "notify-send");
        }
        if cfg.clipboard_filter.enable
            && cfg.clipboard_filter.self_cfg.enable
            && cfg.clipboard_filter.self_cfg.portal.enable
        {
            require_binary(&cfg.gdbus_bin, "gdbus");
        }
    }
    if cfg.x11_mode == "dir" {
        if let Some(ref xdir) = cfg.x11_dir
            && !xdir.is_dir()
        {
            fail_exit(&format!(
                "--x11-dir '{}' does not exist or is not a directory",
                xdir.display()
            ));
        }
    } else if cfg.x11_mode == "sandboxed" {
        require_binary(&cfg.xwayland_satellite_bin, "xwayland-satellite");
    }
    for (mode, flag, dir_opt) in [
        (&cfg.shm_mode, "--shm-dir", &cfg.shm_dir),
        (&cfg.tmp_mode, "--tmp-dir", &cfg.tmp_dir),
    ] {
        if mode == "dir"
            && let Some(dir) = dir_opt
        {
            if let Err(err) = fs::create_dir_all(dir)
                && !dir.is_dir()
            {
                fail_exit(&format!("{flag} '{}' failed: {err}", dir.display()));
            }
            if !dir.is_dir() {
                fail_exit(&format!("{flag} '{}' is not a directory", dir.display()));
            }
        }
    }
    if cfg.dbus_mode == "sandboxed" || (cfg.flags & CFG_SYSTEM_DBUS) != 0 {
        require_binary(&cfg.dbus_proxy_bin, "xdg-dbus-proxy");
    }
    if !cfg.bridges.is_empty() {
        require_binary(&cfg.rust_bridge_bin, "rust-bridge");
    }
    if (cfg.flags & CFG_USE_VPNIFY) != 0 {
        require_binary(&cfg.vpnify_bin, "vpnify");
    }
    if cfg.webcam == WebcamMode::Portal {
        require_binary(&cfg.pw_v4l2_bin, "pw-v4l2");
    }
    require_binary(&cfg.app2unit_bin, "app2unit");
    require_binary(&cfg.systemctl_bin, "systemctl");
    if (cfg.flags & CFG_SECCOMP) != 0
        && (cfg.syscalls_file.as_os_str().is_empty() || !cfg.syscalls_file.is_file())
    {
        fail_exit("missing required syscalls_file when seccomp is enabled");
    }
}

// ---------------------------------------------------------------------------
// $EDITOR Helper (Strictly $EDITOR, Fail-Closed)
// ---------------------------------------------------------------------------

fn run_user_editor(path: &Path) {
    let editor_raw = env::var("EDITOR")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fail_exit("$EDITOR is not set; cannot launch editor"));

    let mut parts = editor_raw.split_whitespace();
    let Some(cmd_bin) = parts.next() else {
        fail_exit("$EDITOR is empty");
    };
    let args: Vec<&str> = parts.collect();
    require_binary(Path::new(cmd_bin), "$EDITOR");

    let status = Command::new(cmd_bin)
        .args(&args)
        .arg(path)
        .status()
        .unwrap_or_else(|e| fail_exit(&format!("failed to execute $EDITOR ('{cmd_bin}'): {e}")));

    if !status.success() {
        fail_exit(&format!("$EDITOR exited with status {:?}", status.code()));
    }
}

// ---------------------------------------------------------------------------
// Sing-Box Configurator
// ---------------------------------------------------------------------------

fn prepare_singbox_config(cfg: &mut SandboxConfig, sandbox_runtime: &Path) {
    if let Some(ref json_str) = cfg.singbox_json {
        if let Err(e) = parse_json(json_str) {
            fail_exit(&format!("invalid --singbox-json payload: {e}"));
        }
        let target = sandbox_runtime.join("sing-box.json");
        if let Err(e) = fs::write(&target, json_str) {
            fail_exit(&format!("failed to write '{}': {e}", target.display()));
        }
        cfg.singbox_config = target;
    }

    if (cfg.flags & CFG_EDIT_SINGBOX) != 0 {
        let initial = fs::read_to_string(&cfg.singbox_config).unwrap_or_else(|e| {
            fail_exit(&format!(
                "failed to read sing-box config '{}': {e}",
                cfg.singbox_config.display()
            ))
        });
        let target = sandbox_runtime.join("sing-box-edited.json");
        if let Err(e) = fs::write(&target, &initial) {
            fail_exit(&format!("failed to write '{}': {e}", target.display()));
        }
        run_user_editor(&target);
        let edited = fs::read_to_string(&target)
            .unwrap_or_else(|e| fail_exit(&format!("failed to read edited sing-box JSON: {e}")));
        if let Err(e) = parse_json(&edited) {
            fail_exit(&format!(
                "edited sing-box config contains invalid JSON: {e}"
            ));
        }
        cfg.singbox_config = target;
        if cfg.command.is_empty() {
            safe_println!("{}", cfg.singbox_config.display());
            exit(0);
        }
    }

    if cfg.network == "singbox" && !cfg.singbox_config.is_file() {
        fail_exit(&format!(
            "sing-box config '{}' does not exist",
            cfg.singbox_config.display()
        ));
    }
}

// ---------------------------------------------------------------------------
// Seccomp Table, BPF Compiler, and Notification Supervisor
// ---------------------------------------------------------------------------

struct ArchSyscallTable {
    by_name: HashMap<String, u32>,
    by_nr: HashMap<u32, String>,
}

struct SyscallTable {
    arches: BTreeMap<SeccompArch, ArchSyscallTable>,
}

impl SyscallTable {
    fn load(path: &Path) -> Self {
        let root = read_and_parse_json_file(path);
        let mut arches = BTreeMap::new();
        for arch in SeccompArch::ALL {
            let key = arch.as_str();
            let mut by_name = HashMap::new();
            let mut by_nr = HashMap::new();
            for (name, val) in root.get_req(key, "syscalls").as_obj(key) {
                if let JsonValue::Int(n) = val
                    && let Ok(nr) = u32::try_from(*n)
                {
                    by_name.insert(name.clone(), nr);
                    by_nr.entry(nr).or_insert_with(|| name.clone());
                } else {
                    fail_exit(&format!("invalid syscall number for '{key}.{name}'"));
                }
            }
            arches.insert(arch, ArchSyscallTable { by_name, by_nr });
        }
        Self { arches }
    }

    fn get(&self, arch: SeccompArch, name: &str) -> Option<u32> {
        self.arches.get(&arch)?.by_name.get(name).copied()
    }

    fn resolve_name(&self, audit_arch: u32, nr: u32) -> (&'static str, String) {
        SeccompArch::from_audit_arch(audit_arch).map_or_else(
            || ("unknown", format!("syscall_{nr}")),
            |arch| {
                let name = self
                    .arches
                    .get(&arch)
                    .and_then(|t| t.by_nr.get(&nr))
                    .cloned()
                    .unwrap_or_else(|| format!("syscall_{nr}"));
                (arch.as_str(), name)
            },
        )
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SockFilter {
    code: u16,
    jt: u8,
    jf: u8,
    k: u32,
}

const fn bpf_stmt(code: u16, k: u32) -> SockFilter {
    SockFilter {
        code,
        jt: 0,
        jf: 0,
        k,
    }
}

const fn bpf_jump(code: u16, k: u32, jt: u8, jf: u8) -> SockFilter {
    SockFilter { code, jt, jf, k }
}

enum LoadedSeccompFile {
    List(Vec<String>),
    PerArch(BTreeMap<SeccompArch, Vec<String>>),
}

fn json_str_array(val: JsonValue, ctx: &str) -> Vec<String> {
    match val {
        JsonValue::Array(arr) => arr
            .into_iter()
            .map(|item| match item {
                JsonValue::Str(s) => s,
                _ => fail_exit(&format!("{ctx} must contain strings")),
            })
            .collect(),
        _ => fail_exit(&format!("{ctx} must be a string array")),
    }
}

fn load_seccomp_file(path: &Path) -> LoadedSeccompFile {
    let raw = fs::read_to_string(path).unwrap_or_else(|e| {
        fail_exit(&format!(
            "failed to read seccomp file '{}': {e}",
            path.display()
        ))
    });
    let trimmed = raw.trim();
    if trimmed.starts_with('[') || trimmed.starts_with('{') {
        let val = parse_json(trimmed).unwrap_or_else(|e| {
            fail_exit(&format!("invalid seccomp JSON '{}': {e}", path.display()))
        });
        match val {
            JsonValue::Array(_) => {
                LoadedSeccompFile::List(json_str_array(val, "seccomp JSON array"))
            }
            JsonValue::Object(obj) => {
                let mut map = BTreeMap::new();
                for (k, v) in obj {
                    let arch = SeccompArch::parse(&k);
                    let rules = json_str_array(v, &format!("seccomp JSON '{k}'"));
                    map.insert(arch, rules);
                }
                LoadedSeccompFile::PerArch(map)
            }
            _ => fail_exit("seccomp JSON file must be an array or object"),
        }
    } else {
        LoadedSeccompFile::List(
            trimmed
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty() && !s.starts_with('#'))
                .map(ToString::to_string)
                .collect(),
        )
    }
}

fn parse_seccomp_cond(raw: &str) -> SeccompCond {
    let cond = raw.trim();
    let Some(rest) = cond.strip_prefix("arg") else {
        fail_exit(&format!("invalid seccomp condition '{cond}'"));
    };
    let mut chars = rest.chars();
    let Some(arg_ch) = chars.next() else {
        fail_exit(&format!("missing arg index in '{cond}'"));
    };
    let Some(arg_digit) = arg_ch.to_digit(10) else {
        fail_exit(&format!("invalid arg index in '{cond}'"));
    };
    let Ok(arg_idx) = u8::try_from(arg_digit) else {
        fail_exit(&format!("invalid arg index in '{cond}'"));
    };
    if arg_idx > 5 {
        fail_exit(&format!("seccomp arg index out of range 0..=5 in '{cond}'"));
    }

    let (u32_only, after_idx) = chars.as_str().strip_prefix("_u32").map_or_else(
        || (false, chars.as_str().trim_start()),
        |rem| (true, rem.trim_start()),
    );
    let ops = [
        ("==", SeccompOp::Eq),
        ("!=", SeccompOp::Ne),
        ("!&", SeccompOp::MaskZero),
        ("<=", SeccompOp::Le),
        (">=", SeccompOp::Ge),
        ("&", SeccompOp::MaskNonZero),
        ("<", SeccompOp::Lt),
        (">", SeccompOp::Gt),
    ];
    let mut parsed_op = None;
    let mut val_str = "";
    for (sym, op) in ops {
        if let Some(rem) = after_idx.strip_prefix(sym) {
            parsed_op = Some(op);
            val_str = rem.trim();
            break;
        }
    }
    let Some(op) = parsed_op else {
        fail_exit(&format!("invalid operator in seccomp condition '{cond}'"));
    };
    if val_str.is_empty() {
        fail_exit(&format!("missing value in seccomp condition '{cond}'"));
    }
    let val = val_str
        .strip_prefix("0x")
        .or_else(|| val_str.strip_prefix("0X"))
        .map_or_else(
            || val_str.parse::<u64>(),
            |hex| u64::from_str_radix(hex, 16),
        )
        .unwrap_or_else(|_| fail_exit(&format!("invalid u64 value '{val_str}' in '{cond}'")));
    if u32_only && val > u64::from(u32::MAX) {
        fail_exit(&format!(
            "_u32 seccomp value '{val_str}' exceeds u32::MAX in '{cond}'"
        ));
    }

    SeccompCond {
        arg_idx,
        u32_only,
        op,
        val,
    }
}

fn parse_seccomp_rule(
    raw: &str,
    verdict: SeccompVerdict,
    arch: SeccompArch,
    table: &SyscallTable,
) -> SeccompRule {
    let s = raw.trim();
    if s.is_empty() {
        fail_exit("empty seccomp rule");
    }
    let (priority, rem) = s.strip_prefix('@').map_or((0, s), |after_at| {
        let Some((prio_str, rest)) = after_at.split_once(':') else {
            fail_exit(&format!(
                "invalid seccomp priority syntax in '{s}' (expected @<prio>:<syscall>)"
            ));
        };
        let prio = prio_str
            .trim()
            .parse::<i32>()
            .unwrap_or_else(|_| fail_exit(&format!("invalid priority '{prio_str}' in '{s}'")));
        (prio, rest.trim())
    });

    let (syscall, conds) = match rem.split_once(':') {
        Some((name, cond_part)) => {
            let name = name.trim();
            let cond_part = cond_part.trim();
            if cond_part.is_empty() {
                fail_exit(&format!("empty condition list in seccomp rule '{s}'"));
            }
            let conds = cond_part.split("&&").map(parse_seccomp_cond).collect();
            (name, conds)
        }
        None => (rem, Vec::new()),
    };

    if syscall.is_empty() {
        fail_exit(&format!("missing syscall name in seccomp rule '{s}'"));
    }
    if table.get(arch, syscall).is_none() {
        fail_exit(&format!(
            "unknown seccomp syscall '{syscall}' for arch '{}'",
            arch.as_str()
        ));
    }

    SeccompRule {
        priority,
        syscall: syscall.to_string(),
        conds,
        verdict,
    }
}

#[derive(Clone, Debug)]
struct CompiledRule {
    priority: i32,
    conds: Vec<SeccompCond>,
    verdict: SeccompVerdict,
}

struct ArchPolicy {
    enable: bool,
    chains: HashMap<u32, Vec<CompiledRule>>,
    default_verdict: SeccompVerdict,
    any_log: bool,
    any_notify: bool,
}

impl ArchPolicy {
    fn from_arch_config(arch: SeccompArch, ac: &SeccompArchConfig, table: &SyscallTable) -> Self {
        if !ac.enable {
            let default_verdict = SeccompVerdict::Deny {
                notify: ac.notify,
                action: ac.action,
            };
            return Self {
                enable: false,
                chains: HashMap::new(),
                default_verdict,
                any_log: ac.notify.logs(),
                any_notify: ac.notify.notifies(),
            };
        }

        let mut rules = Vec::with_capacity(ac.allow.len() + 16);
        for raw in &ac.allow {
            rules.push(parse_seccomp_rule(raw, SeccompVerdict::Allow, arch, table));
        }
        for (&(notify, action), list) in &ac.deny {
            for raw in list {
                rules.push(parse_seccomp_rule(
                    raw,
                    SeccompVerdict::Deny { notify, action },
                    arch,
                    table,
                ));
            }
        }

        let default_verdict = if ac.allow.is_empty() {
            SeccompVerdict::Allow
        } else {
            SeccompVerdict::Deny {
                notify: ac.notify,
                action: ac.action,
            }
        };

        let mut any_log = matches!(
            default_verdict,
            SeccompVerdict::Deny { notify, .. } if notify.logs()
        );
        let mut any_notify = matches!(
            default_verdict,
            SeccompVerdict::Deny { notify, .. } if notify.notifies()
        );

        let mut chains: HashMap<u32, Vec<CompiledRule>> = HashMap::new();
        for rule in rules {
            if let SeccompVerdict::Deny { notify, .. } = rule.verdict {
                any_log |= notify.logs();
                any_notify |= notify.notifies();
            }
            if let Some(nr) = table.get(arch, &rule.syscall) {
                chains.entry(nr).or_default().push(CompiledRule {
                    priority: rule.priority,
                    conds: rule.conds,
                    verdict: rule.verdict,
                });
            }
        }

        for chain in chains.values_mut() {
            chain.sort_by(|a, b| {
                b.priority
                    .cmp(&a.priority)
                    .then_with(|| a.conds.is_empty().cmp(&b.conds.is_empty()))
                    .then_with(|| {
                        let a_allow = matches!(a.verdict, SeccompVerdict::Allow);
                        let b_allow = matches!(b.verdict, SeccompVerdict::Allow);
                        a_allow.cmp(&b_allow)
                    })
            });
        }

        Self {
            enable: true,
            chains,
            default_verdict,
            any_log,
            any_notify,
        }
    }
}

struct SeccompPolicy {
    arches: BTreeMap<SeccompArch, ArchPolicy>,
    unknown_verdict: SeccompVerdict,
    any_log: bool,
    any_notify: bool,
}

impl SeccompPolicy {
    fn from_config(cfg: &SandboxConfig, table: &SyscallTable) -> Self {
        let mut arches = BTreeMap::new();
        let mut any_log = false;
        let mut any_notify = false;
        for arch in SeccompArch::ALL {
            let ac = cfg
                .seccomp_arch
                .get(&arch)
                .cloned()
                .unwrap_or_else(|| SeccompArchConfig::defaults(arch));
            let ap = ArchPolicy::from_arch_config(arch, &ac, table);
            any_log |= ap.any_log;
            any_notify |= ap.any_notify;
            arches.insert(arch, ap);
        }
        Self {
            arches,
            unknown_verdict: SeccompVerdict::Deny {
                notify: SeccompNotify::None,
                action: SeccompAction::Kill,
            },
            any_log,
            any_notify,
        }
    }

    const fn needs_monitor(&self) -> bool {
        self.any_log || self.any_notify
    }

    const fn needs_notify_send(&self) -> bool {
        self.any_notify
    }

    fn match_verdict(&self, audit_arch: u32, nr: u32, args: [u64; 6]) -> SeccompVerdict {
        let Some(arch) = SeccompArch::from_audit_arch(audit_arch) else {
            return self.unknown_verdict;
        };
        let Some(ap) = self.arches.get(&arch) else {
            return self.unknown_verdict;
        };
        if !ap.enable {
            return ap.default_verdict;
        }
        if let Some(chain) = ap.chains.get(&nr) {
            let is_64bit = arch.is_64bit();
            for rule in chain {
                if rule.conds.iter().all(|c| c.matches(args, is_64bit)) {
                    return rule.verdict;
                }
            }
        }
        ap.default_verdict
    }
}

fn print_seccomp_list(cfg: &SandboxConfig) {
    safe_println!(
        "seccomp: enable={} fields={}",
        (cfg.flags & CFG_SECCOMP) != 0,
        cfg.seccomp_fields.format_enabled().join(",")
    );
    for arch in SeccompArch::ALL {
        let Some(ac) = cfg.seccomp_arch.get(&arch) else {
            continue;
        };
        let mode = if !ac.enable {
            "blocked"
        } else if ac.allow.is_empty() {
            "denylist"
        } else {
            "allowlist"
        };
        safe_println!(
            "[{}] enable={} notify={} action={} mode={mode}",
            arch.as_str(),
            ac.enable,
            ac.notify.as_str(),
            ac.action.as_str()
        );
        if ac.allow.is_empty() {
            safe_println!("  allow: (empty)");
        } else {
            safe_println!("  allow ({}):", ac.allow.len());
            for rule in &ac.allow {
                safe_println!("    {rule}");
            }
        }
        for notify in [
            SeccompNotify::None,
            SeccompNotify::Log,
            SeccompNotify::Notify,
            SeccompNotify::NotifyLog,
        ] {
            for action in [
                SeccompAction::Eperm,
                SeccompAction::Enosys,
                SeccompAction::Eacces,
                SeccompAction::Einval,
                SeccompAction::Enotsup,
                SeccompAction::Kill,
                SeccompAction::Trap,
            ] {
                if let Some(list) = ac.deny.get(&(notify, action))
                    && !list.is_empty()
                {
                    safe_println!("  deny.{}.{}:", notify.as_str(), action.as_str());
                    for rule in list {
                        safe_println!("    {rule}");
                    }
                }
            }
        }
    }
}

fn format_seccomp_json_list(items: &[String], indent: &str) -> String {
    let mut buf = String::from("[\n");
    for (idx, item) in items.iter().enumerate() {
        let comma = if idx + 1 < items.len() { "," } else { "" };
        let _ = writeln!(buf, "{indent}  \"{item}\"{comma}");
    }
    let _ = write!(buf, "{indent}]");
    buf
}

fn resolve_seccomp_policy(
    cfg: &mut SandboxConfig,
    table: &SyscallTable,
    runtime: &Path,
) -> SeccompPolicy {
    if (cfg.flags & CFG_EDIT_SECCOMP) != 0 {
        let json_buf = if let Some(arch) = cfg.cli_seccomp_arch {
            let list = cfg
                .seccomp_arch
                .get(&arch)
                .map_or(&[][..], |ac| ac.allow.as_slice());
            format!("{}\n", format_seccomp_json_list(list, ""))
        } else {
            let mut obj = String::from("{\n");
            for (idx, arch) in SeccompArch::ALL.iter().enumerate() {
                let list = cfg
                    .seccomp_arch
                    .get(arch)
                    .map_or(&[][..], |ac| ac.allow.as_slice());
                let comma = if idx + 1 < SeccompArch::ALL.len() {
                    ","
                } else {
                    ""
                };
                let _ = writeln!(
                    obj,
                    "  \"{}\": {}{comma}",
                    arch.as_str(),
                    format_seccomp_json_list(list, "  ")
                );
            }
            obj.push_str("}\n");
            obj
        };

        let edit_path = runtime.join("seccomp-edit.json");
        if let Err(e) = fs::write(&edit_path, json_buf) {
            fail_exit(&format!("failed to write '{}': {e}", edit_path.display()));
        }
        run_user_editor(&edit_path);
        match load_seccomp_file(&edit_path) {
            LoadedSeccompFile::List(list) => {
                if let Some(arch) = cfg.cli_seccomp_arch {
                    if let Some(ac) = cfg.seccomp_arch.get_mut(&arch) {
                        ac.allow = list;
                    }
                } else {
                    for ac in cfg.seccomp_arch.values_mut() {
                        ac.allow.clone_from(&list);
                    }
                }
            }
            LoadedSeccompFile::PerArch(map) => {
                for (arch, list) in map {
                    if let Some(ac) = cfg.seccomp_arch.get_mut(&arch) {
                        ac.allow = list;
                    }
                }
            }
        }
    }

    let policy = SeccompPolicy::from_config(cfg, table);

    if (cfg.flags & CFG_SECCOMP_LIST) != 0 {
        print_seccomp_list(cfg);
        if cfg.command.is_empty() {
            exit(0);
        }
    }
    if (cfg.flags & CFG_EDIT_SECCOMP) != 0 && cfg.command.is_empty() {
        if let Some(arch) = cfg.cli_seccomp_arch {
            let list = cfg
                .seccomp_arch
                .get(&arch)
                .map_or(&[][..], |ac| ac.allow.as_slice());
            safe_println!("{}", list.join(","));
        } else {
            for arch in SeccompArch::ALL {
                if let Some(ac) = cfg.seccomp_arch.get(&arch) {
                    safe_println!("{}: {}", arch.as_str(), ac.allow.join(","));
                }
            }
        }
        exit(0);
    }

    policy
}

fn rule_allows_userns(raw: &str) -> bool {
    let name = rule_syscall_name(raw);
    name == "unshare" || ((name == "clone" || name == "clone3") && !raw.contains("!&0x7e020080"))
}

fn arch_allows_userns(ac: &SeccompArchConfig) -> bool {
    if !ac.enable {
        return false;
    }
    if ac.allow.is_empty() {
        let blocked_in = |notify: SeccompNotify, action: SeccompAction, needle: &str| {
            ac.deny
                .get(&(notify, action))
                .is_some_and(|rules| rules.iter().any(|r| rule_syscall_name(r) == needle))
        };
        let blocked_unshare = [
            SeccompNotify::None,
            SeccompNotify::Log,
            SeccompNotify::Notify,
            SeccompNotify::NotifyLog,
        ]
        .into_iter()
        .any(|n| {
            [
                SeccompAction::Eperm,
                SeccompAction::Enosys,
                SeccompAction::Eacces,
                SeccompAction::Kill,
                SeccompAction::Trap,
            ]
            .into_iter()
            .any(|a| blocked_in(n, a, "unshare"))
        });
        return !blocked_unshare;
    }
    ac.allow.iter().any(|r| rule_allows_userns(r))
}

fn seccomp_allows_userns(cfg: &SandboxConfig) -> bool {
    if (cfg.flags & CFG_SECCOMP) == 0 {
        return true;
    }
    cfg.seccomp_arch.values().any(arch_allows_userns)
}

fn split_u64_words(val: u64) -> (u32, u32) {
    let lo = u32::try_from(val & 0xFFFF_FFFF).unwrap_or(0);
    let hi = u32::try_from(val >> 32).unwrap_or(0);
    (lo, hi)
}

fn emit_cond_32(
    insns: &mut Vec<SockFilter>,
    lo_off: u32,
    cond: SeccompCond,
    fail_patches: &mut Vec<(usize, bool)>,
) {
    let (v_lo, v_hi) = split_u64_words(cond.val);
    match cond.op {
        SeccompOp::Eq => {
            if v_hi != 0 {
                insns.push(bpf_jump(BPF_JMP | BPF_JA, 0, 0, 0));
                fail_patches.push((insns.len() - 1, true));
            } else {
                insns.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, lo_off));
                insns.push(bpf_jump(BPF_JMP | BPF_JEQ | BPF_K, v_lo, 0, 0));
                fail_patches.push((insns.len() - 1, false));
            }
        }
        SeccompOp::Ne => {
            if v_hi == 0 {
                insns.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, lo_off));
                insns.push(bpf_jump(BPF_JMP | BPF_JEQ | BPF_K, v_lo, 0, 0));
                fail_patches.push((insns.len() - 1, true));
            }
        }
        SeccompOp::MaskNonZero => {
            insns.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, lo_off));
            insns.push(bpf_jump(BPF_JMP | BPF_JSET | BPF_K, v_lo, 0, 0));
            fail_patches.push((insns.len() - 1, false));
        }
        SeccompOp::MaskZero => {
            insns.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, lo_off));
            insns.push(bpf_jump(BPF_JMP | BPF_JSET | BPF_K, v_lo, 0, 0));
            fail_patches.push((insns.len() - 1, true));
        }
        SeccompOp::Gt => {
            if v_hi != 0 {
                insns.push(bpf_jump(BPF_JMP | BPF_JA, 0, 0, 0));
                fail_patches.push((insns.len() - 1, true));
            } else {
                insns.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, lo_off));
                insns.push(bpf_jump(BPF_JMP | BPF_JGT | BPF_K, v_lo, 0, 0));
                fail_patches.push((insns.len() - 1, false));
            }
        }
        SeccompOp::Ge => {
            if v_hi != 0 {
                insns.push(bpf_jump(BPF_JMP | BPF_JA, 0, 0, 0));
                fail_patches.push((insns.len() - 1, true));
            } else {
                insns.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, lo_off));
                insns.push(bpf_jump(BPF_JMP | BPF_JGE | BPF_K, v_lo, 0, 0));
                fail_patches.push((insns.len() - 1, false));
            }
        }
        SeccompOp::Lt => {
            if v_hi == 0 {
                insns.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, lo_off));
                insns.push(bpf_jump(BPF_JMP | BPF_JGE | BPF_K, v_lo, 0, 0));
                fail_patches.push((insns.len() - 1, true));
            }
        }
        SeccompOp::Le => {
            if v_hi == 0 {
                insns.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, lo_off));
                insns.push(bpf_jump(BPF_JMP | BPF_JGT | BPF_K, v_lo, 0, 0));
                fail_patches.push((insns.len() - 1, true));
            }
        }
    }
}

fn emit_cond_64(
    insns: &mut Vec<SockFilter>,
    lo_off: u32,
    hi_off: u32,
    cond: SeccompCond,
    fail_patches: &mut Vec<(usize, bool)>,
) {
    let (v_lo, v_hi) = split_u64_words(cond.val);
    match cond.op {
        SeccompOp::Eq => {
            insns.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, hi_off));
            insns.push(bpf_jump(BPF_JMP | BPF_JEQ | BPF_K, v_hi, 0, 0));
            fail_patches.push((insns.len() - 1, false));
            insns.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, lo_off));
            insns.push(bpf_jump(BPF_JMP | BPF_JEQ | BPF_K, v_lo, 0, 0));
            fail_patches.push((insns.len() - 1, false));
        }
        SeccompOp::Ne => {
            insns.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, hi_off));
            insns.push(bpf_jump(BPF_JMP | BPF_JEQ | BPF_K, v_hi, 0, 2));
            insns.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, lo_off));
            insns.push(bpf_jump(BPF_JMP | BPF_JEQ | BPF_K, v_lo, 0, 0));
            fail_patches.push((insns.len() - 1, true));
        }
        SeccompOp::MaskNonZero => {
            if v_hi == 0 {
                insns.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, lo_off));
                insns.push(bpf_jump(BPF_JMP | BPF_JSET | BPF_K, v_lo, 0, 0));
            } else if v_lo == 0 {
                insns.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, hi_off));
                insns.push(bpf_jump(BPF_JMP | BPF_JSET | BPF_K, v_hi, 0, 0));
            } else {
                insns.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, hi_off));
                insns.push(bpf_jump(BPF_JMP | BPF_JSET | BPF_K, v_hi, 2, 0));
                insns.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, lo_off));
                insns.push(bpf_jump(BPF_JMP | BPF_JSET | BPF_K, v_lo, 0, 0));
            }
            fail_patches.push((insns.len() - 1, false));
        }
        SeccompOp::MaskZero => {
            if v_hi != 0 {
                insns.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, hi_off));
                insns.push(bpf_jump(BPF_JMP | BPF_JSET | BPF_K, v_hi, 0, 0));
                fail_patches.push((insns.len() - 1, true));
            }
            if v_lo != 0 || v_hi == 0 {
                insns.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, lo_off));
                insns.push(bpf_jump(BPF_JMP | BPF_JSET | BPF_K, v_lo, 0, 0));
                fail_patches.push((insns.len() - 1, true));
            }
        }
        SeccompOp::Gt | SeccompOp::Ge => {
            let low_op = if cond.op == SeccompOp::Gt {
                BPF_JGT
            } else {
                BPF_JGE
            };
            insns.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, hi_off));
            insns.push(bpf_jump(BPF_JMP | BPF_JGT | BPF_K, v_hi, 3, 0));
            insns.push(bpf_jump(BPF_JMP | BPF_JEQ | BPF_K, v_hi, 0, 0));
            fail_patches.push((insns.len() - 1, false));
            insns.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, lo_off));
            insns.push(bpf_jump(BPF_JMP | low_op | BPF_K, v_lo, 0, 0));
            fail_patches.push((insns.len() - 1, false));
        }
        SeccompOp::Lt | SeccompOp::Le => {
            let low_op = if cond.op == SeccompOp::Lt {
                BPF_JGE
            } else {
                BPF_JGT
            };
            insns.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, hi_off));
            insns.push(bpf_jump(BPF_JMP | BPF_JGT | BPF_K, v_hi, 0, 0));
            fail_patches.push((insns.len() - 1, true));
            insns.push(bpf_jump(BPF_JMP | BPF_JEQ | BPF_K, v_hi, 0, 2));
            insns.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, lo_off));
            insns.push(bpf_jump(BPF_JMP | low_op | BPF_K, v_lo, 0, 0));
            fail_patches.push((insns.len() - 1, true));
        }
    }
}

fn patch_fail_jumps(insns: &mut [SockFilter], patches: &[(usize, bool)], target_idx: usize) {
    for &(idx, is_jt) in patches {
        let delta = target_idx.saturating_sub(idx + 1);
        if (insns[idx].code & 0xFF) == (BPF_JMP | BPF_JA) {
            insns[idx].k = u32::try_from(delta)
                .unwrap_or_else(|_| fail_exit("seccomp BPF jump offset overflow"));
        } else {
            let off = u8::try_from(delta)
                .unwrap_or_else(|_| fail_exit("seccomp rule condition block exceeds u8 jump"));
            if is_jt {
                insns[idx].jt = off;
            } else {
                insns[idx].jf = off;
            }
        }
    }
}

fn compile_syscall_chain(
    chain: &[CompiledRule],
    default_ret: u32,
    is_64bit: bool,
) -> Vec<SockFilter> {
    let mut block = Vec::new();
    let mut hit_unfiltered = false;

    for rule in chain {
        if rule.conds.is_empty() {
            block.push(bpf_stmt(BPF_RET | BPF_K, rule.verdict.bpf_ret()));
            hit_unfiltered = true;
            break;
        }
        let mut fail_patches = Vec::new();
        for &cond in &rule.conds {
            let lo_off = 16 + u32::from(cond.arg_idx) * 8;
            if is_64bit && !cond.u32_only {
                emit_cond_64(&mut block, lo_off, lo_off + 4, cond, &mut fail_patches);
            } else {
                emit_cond_32(&mut block, lo_off, cond, &mut fail_patches);
            }
        }
        block.push(bpf_stmt(BPF_RET | BPF_K, rule.verdict.bpf_ret()));
        let next_idx = block.len();
        patch_fail_jumps(&mut block, &fail_patches, next_idx);
    }

    if !hit_unfiltered {
        block.push(bpf_stmt(BPF_RET | BPF_K, default_ret));
    }
    block
}

fn compile_arch_filter(
    insns: &mut Vec<SockFilter>,
    chains: &HashMap<u32, Vec<CompiledRule>>,
    default_ret: u32,
    is_64bit: bool,
) {
    insns.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, 0));

    let mut nrs: Vec<u32> = chains.keys().copied().collect();
    nrs.sort_unstable();

    for nr in nrs {
        let Some(chain) = chains.get(&nr) else {
            continue;
        };
        let block = compile_syscall_chain(chain, default_ret, is_64bit);
        let block_len = block.len();
        if let Ok(skip_u8) = u8::try_from(block_len) {
            insns.push(bpf_jump(BPF_JMP | BPF_JEQ | BPF_K, nr, 0, skip_u8));
        } else {
            let skip_u32 = u32::try_from(block_len)
                .unwrap_or_else(|_| fail_exit("seccomp syscall block too large"));
            insns.push(bpf_jump(BPF_JMP | BPF_JEQ | BPF_K, nr, 0, 1));
            insns.push(bpf_stmt(BPF_JMP | BPF_JA, skip_u32));
        }
        insns.extend_from_slice(&block);
    }

    insns.push(bpf_stmt(BPF_RET | BPF_K, default_ret));
}

fn compile_seccomp_bpf(policy: &SeccompPolicy) -> Vec<u8> {
    let mut blocks: Vec<(SeccompArch, Vec<SockFilter>)> =
        Vec::with_capacity(SeccompArch::ALL.len());
    for arch in SeccompArch::ALL {
        let Some(ap) = policy.arches.get(&arch) else {
            continue;
        };
        let mut arch_insns = Vec::new();
        if ap.enable {
            compile_arch_filter(
                &mut arch_insns,
                &ap.chains,
                ap.default_verdict.bpf_ret(),
                arch.is_64bit(),
            );
        } else {
            arch_insns.push(bpf_stmt(BPF_RET | BPF_K, ap.default_verdict.bpf_ret()));
        }
        blocks.push((arch, arch_insns));
    }

    let header_len = 2 + blocks.len() * 2;
    let body_len: usize = blocks.iter().map(|(_, b)| b.len()).sum();
    let mut insns = Vec::with_capacity(header_len + body_len);

    insns.push(bpf_stmt(BPF_LD | BPF_W | BPF_ABS, 4));
    let mut offset = 0usize;
    for (idx, (arch, block)) in blocks.iter().enumerate() {
        let remaining_after_ja = (blocks.len() - idx - 1) * 2 + 1;
        let skip = u32::try_from(remaining_after_ja + offset)
            .unwrap_or_else(|_| fail_exit("seccomp BPF program too large"));
        insns.push(bpf_jump(BPF_JMP | BPF_JEQ | BPF_K, arch.audit_arch(), 0, 1));
        insns.push(bpf_stmt(BPF_JMP | BPF_JA, skip));
        offset += block.len();
    }
    insns.push(bpf_stmt(BPF_RET | BPF_K, policy.unknown_verdict.bpf_ret()));

    for (_, block) in blocks {
        insns.extend_from_slice(&block);
    }

    if insns.len() > 4096 {
        fail_exit("compiled seccomp BPF exceeds 4096 instructions");
    }

    let mut bytes = Vec::with_capacity(insns.len() * 8);
    for f in insns {
        bytes.extend_from_slice(&f.code.to_ne_bytes());
        bytes.push(f.jt);
        bytes.push(f.jf);
        bytes.extend_from_slice(&f.k.to_ne_bytes());
    }
    bytes
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SeccompData {
    nr: i32,
    arch: u32,
    instruction_pointer: u64,
    args: [u64; 6],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SeccompNotif {
    id: u64,
    pid: u32,
    flags: u32,
    data: SeccompData,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SeccompNotifResp {
    id: u64,
    val: i64,
    error: i32,
    flags: u32,
}

fn format_utc_timestamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let days = (secs / 86_400).cast_signed();
    let rem = secs % 86_400;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097).cast_unsigned();
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe.cast_signed() + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}Z")
}

struct SeccompProcInfo {
    comm: String,
    exe: String,
    ip_loc: String,
}

fn resolve_ip_location(pid: u32, ip: u64) -> String {
    if pid == 0 || ip == 0 {
        return "?".to_string();
    }
    let Ok(maps) = fs::read_to_string(format!("/proc/{pid}/maps")) else {
        return "?".to_string();
    };
    for line in maps.lines() {
        let mut parts = line.split_whitespace();
        let Some(range) = parts.next() else {
            continue;
        };
        let Some((start_s, end_s)) = range.split_once('-') else {
            continue;
        };
        let (Ok(start), Ok(end)) = (
            u64::from_str_radix(start_s, 16),
            u64::from_str_radix(end_s, 16),
        ) else {
            continue;
        };
        if ip < start || ip >= end {
            continue;
        }
        let perms = parts.next().unwrap_or("?");
        let offset = parts
            .next()
            .and_then(|s| u64::from_str_radix(s, 16).ok())
            .unwrap_or(0);
        let _dev = parts.next();
        let _inode = parts.next();
        let path_part = parts.collect::<Vec<_>>().join(" ");
        if path_part.is_empty() {
            return format!("anon:{perms}+{:#x}", ip - start);
        }
        let label = Path::new(&path_part)
            .file_name()
            .map_or_else(|| path_part.clone(), |n| n.to_string_lossy().into_owned());
        return format!("{label}+{:#x}", (ip - start) + offset);
    }
    "?".to_string()
}

fn read_seccomp_proc_info(pid: u32, ip: u64, fields: SeccompReportFields) -> SeccompProcInfo {
    if pid == 0 {
        return SeccompProcInfo {
            comm: "?".to_string(),
            exe: "?".to_string(),
            ip_loc: "?".to_string(),
        };
    }
    let comm = if fields.has(SECCOMP_FIELD_COMM) {
        fs::read_to_string(format!("/proc/{pid}/comm"))
            .map(|s| s.trim().to_string())
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "?".to_string())
    } else {
        String::new()
    };
    let exe = if fields.has(SECCOMP_FIELD_EXE) {
        fs::read_link(format!("/proc/{pid}/exe"))
            .map_or_else(|_| "?".to_string(), |p| p.to_string_lossy().into_owned())
    } else {
        String::new()
    };
    let ip_loc = if fields.has(SECCOMP_FIELD_IP_LOCATION) {
        resolve_ip_location(pid, ip)
    } else {
        String::new()
    };
    SeccompProcInfo { comm, exe, ip_loc }
}

struct SeccompEvent<'a> {
    ts: String,
    app_id: &'a str,
    pid: u32,
    proc_info: &'a SeccompProcInfo,
    arch_str: &'a str,
    syscall_name: &'a str,
    nr: u32,
    action: SeccompAction,
    count: u64,
    ip: u64,
    args: [u64; 6],
    fields: SeccompReportFields,
}

fn format_seccomp_event_lines(ev: &SeccompEvent<'_>) -> (String, String, String) {
    let f = ev.fields;
    let mut header_parts = Vec::new();
    if f.has(SECCOMP_FIELD_TIMESTAMP) {
        header_parts.push(format!("[{}]", ev.ts));
    }
    if f.has(SECCOMP_FIELD_APP_ID) {
        header_parts.push(format!("app={}", ev.app_id));
    }
    if f.has(SECCOMP_FIELD_PID) {
        header_parts.push(format!("pid={}", ev.pid));
    }
    if f.has(SECCOMP_FIELD_COMM) {
        header_parts.push(format!("comm={}", ev.proc_info.comm));
    }
    if f.has(SECCOMP_FIELD_EXE) {
        header_parts.push(format!("exe={}", ev.proc_info.exe));
    }

    let mut sys_parts = Vec::new();
    if f.has(SECCOMP_FIELD_NR) {
        sys_parts.push(format!("syscall={}({})", ev.syscall_name, ev.nr));
    } else {
        sys_parts.push(format!("syscall={}", ev.syscall_name));
    }
    if f.has(SECCOMP_FIELD_ARCH) {
        sys_parts.push(format!("arch={}", ev.arch_str));
    }
    if f.has(SECCOMP_FIELD_ACTION) {
        sys_parts.push(format!("action={}", ev.action.as_str()));
    }
    if f.has(SECCOMP_FIELD_COUNT) {
        sys_parts.push(format!("count={}", ev.count));
    }

    let mut extra_parts = Vec::new();
    match (f.has(SECCOMP_FIELD_IP), f.has(SECCOMP_FIELD_IP_LOCATION)) {
        (true, true) => extra_parts.push(format!("ip={:#x}({})", ev.ip, ev.proc_info.ip_loc)),
        (true, false) => extra_parts.push(format!("ip={:#x}", ev.ip)),
        (false, true) => extra_parts.push(format!("loc={}", ev.proc_info.ip_loc)),
        (false, false) => {}
    }
    if f.has(SECCOMP_FIELD_ARGS) {
        let args = ev.args;
        extra_parts.push(format!(
            "args=[{:#x},{:#x},{:#x},{:#x},{:#x},{:#x}]",
            args[0], args[1], args[2], args[3], args[4], args[5]
        ));
    }

    let mut log_parts = Vec::new();
    log_parts.extend(header_parts.iter().cloned());
    log_parts.extend(sys_parts.iter().cloned());
    log_parts.extend(extra_parts.iter().cloned());
    let log_line = log_parts.join(" ");

    let summary = if f.has(SECCOMP_FIELD_APP_ID) {
        format!("Seccomp blocked ({})", ev.app_id)
    } else {
        "Seccomp blocked".to_string()
    };

    let notify_header: Vec<String> = header_parts
        .into_iter()
        .filter(|p| !p.starts_with("app="))
        .collect();
    let mut body_lines = Vec::new();
    if !notify_header.is_empty() {
        body_lines.push(notify_header.join(" "));
    }
    body_lines.push(sys_parts.join(" "));
    if !extra_parts.is_empty() {
        body_lines.extend(extra_parts);
    }

    (log_line, summary, body_lines.join("\n"))
}

fn append_seccomp_log(log_path: &Path, log_line: &str) {
    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut file) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
    {
        let _ = writeln!(file, "{log_line}");
    }
}

fn send_desktop_notification(
    notify_bin: &Path,
    settings: &NotifySettings,
    summary: &str,
    body: &str,
    replace_id: Option<u32>,
) -> Option<u32> {
    let mut cmd = Command::new(notify_bin);
    cmd.args(["-u", &settings.urgency, "-p"]);
    if settings.timeout_ms > 0 {
        cmd.args(["-t", &settings.timeout_ms.to_string()]);
    }
    if !settings.sound {
        cmd.args(["-h", "boolean:suppress-sound:true"]);
    }
    if let Some(id) = replace_id {
        cmd.args(["-r", &id.to_string()]);
    }
    cmd.arg(summary).arg(body);
    unsafe {
        cmd.pre_exec(|| {
            restore_child_signals_pre_exec();
            Ok(())
        });
    }
    let out = cmd.output().ok()?;
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse::<u32>()
        .ok()
        .or(replace_id)
}

struct SeccompNotifyJob {
    key: (u32, u32),
    summary: String,
    body: String,
}

fn run_seccomp_notify_worker(
    notify_bin: &Path,
    settings: &NotifySettings,
    rx: &mpsc::Receiver<SeccompNotifyJob>,
) {
    let mut replace_ids: HashMap<(u32, u32), Option<u32>> = HashMap::new();
    while let Ok(job) = rx.recv() {
        let prev_id = replace_ids.get(&job.key).copied().flatten();
        let next_id =
            send_desktop_notification(notify_bin, settings, &job.summary, &job.body, prev_id);
        replace_ids.insert(job.key, next_id);
    }
}

struct SeccompMonitorCtx<'a> {
    table: &'a SyscallTable,
    policy: &'a SeccompPolicy,
    notify_tx: Option<&'a mpsc::Sender<SeccompNotifyJob>>,
    log_path: &'a Path,
    app_id: &'a str,
    fields: SeccompReportFields,
}

fn handle_seccomp_notif_fd(
    fd: i32,
    ctx: &SeccompMonitorCtx<'_>,
    counts: &mut HashMap<(u32, u32), u64>,
) -> bool {
    let mut req = SeccompNotif::default();
    let r = unsafe {
        ioctl(
            fd,
            SECCOMP_IOCTL_NOTIF_RECV,
            (&raw mut req).cast::<c_void>(),
        )
    };
    if r < 0 {
        let err = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        return err == 2 || err == 9 || err == 19; // ENOENT / EBADF / ENODEV -> closed
    }

    let nr_u32 = u32::try_from(req.data.nr).unwrap_or(0);
    let verdict = ctx
        .policy
        .match_verdict(req.data.arch, nr_u32, req.data.args);

    let proc_info = match verdict {
        SeccompVerdict::Deny { notify, .. } if notify.logs() || notify.notifies() => Some(
            read_seccomp_proc_info(req.pid, req.data.instruction_pointer, ctx.fields),
        ),
        _ => None,
    };

    let (error_code, kill_sig) = match verdict {
        SeccompVerdict::Allow => (0, None),
        SeccompVerdict::Deny { action, .. } => action.errno().map_or_else(
            || (-1, Some(if action == SeccompAction::Kill { 9 } else { 31 })),
            |errno| (-errno, None),
        ),
    };

    let mut resp = SeccompNotifResp {
        id: req.id,
        val: 0,
        error: error_code,
        flags: 0,
    };
    let _ = unsafe {
        ioctl(
            fd,
            SECCOMP_IOCTL_NOTIF_SEND,
            (&raw mut resp).cast::<c_void>(),
        )
    };
    if let Some(sig) = kill_sig
        && let Ok(pid_i32) = i32::try_from(req.pid)
    {
        unsafe { kill(pid_i32, sig) };
    }

    if let SeccompVerdict::Deny { notify, action } = verdict
        && let Some(ref info) = proc_info
    {
        let (arch_str, name) = ctx.table.resolve_name(req.data.arch, nr_u32);
        let count = counts.entry((req.data.arch, nr_u32)).or_insert(0);
        *count += 1;
        let ts = if ctx.fields.has(SECCOMP_FIELD_TIMESTAMP) {
            format_utc_timestamp()
        } else {
            String::new()
        };
        let ev = SeccompEvent {
            ts,
            app_id: ctx.app_id,
            pid: req.pid,
            proc_info: info,
            arch_str,
            syscall_name: &name,
            nr: nr_u32,
            action,
            count: *count,
            ip: req.data.instruction_pointer,
            args: req.data.args,
            fields: ctx.fields,
        };
        let (log_line, summary, body) = format_seccomp_event_lines(&ev);
        if notify.logs() {
            append_seccomp_log(ctx.log_path, &log_line);
        }
        if notify.notifies()
            && let Some(tx) = ctx.notify_tx
        {
            let _ = tx.send(SeccompNotifyJob {
                key: (req.data.arch, nr_u32),
                summary,
                body,
            });
        }
    }
    false
}

struct SeccompMonitorHandle {
    stop_efd: OwnedFd,
    thread: Option<JoinHandle<()>>,
}

impl SeccompMonitorHandle {
    fn shutdown(&mut self) {
        if let Some(h) = self.thread.take() {
            let val = 1u64.to_ne_bytes();
            let _ = unsafe { write(self.stop_efd.as_raw_fd(), val.as_ptr().cast(), val.len()) };
            let _ = h.join();
        }
    }
}

impl Drop for SeccompMonitorHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct SeccompMonitorArgs {
    runtime: PathBuf,
    table: Arc<SyscallTable>,
    policy: Arc<SeccompPolicy>,
    notify_bin: PathBuf,
    notify_settings: NotifySettings,
    log_path: PathBuf,
    app_id: String,
    fields: SeccompReportFields,
}

fn start_seccomp_monitor(args: SeccompMonitorArgs) -> SeccompMonitorHandle {
    let sock_path = args.runtime.join("seccomp.sock");
    let _ = fs::remove_file(&sock_path);
    let listener = UnixListener::bind(&sock_path)
        .unwrap_or_else(|e| fail_exit(&format!("failed to bind seccomp socket: {e}")));
    let _ = fs::set_permissions(&sock_path, fs::Permissions::from_mode(0o600));
    let _ = listener.set_nonblocking(true);

    let efd_raw = unsafe { eventfd(0, EFD_CLOEXEC | EFD_NONBLOCK) };
    if efd_raw < 0 {
        fail_exit(&format!(
            "failed to create seccomp stop eventfd: {}",
            std::io::Error::last_os_error()
        ));
    }
    let stop_efd = unsafe { OwnedFd::from_raw_fd(efd_raw) };
    let stop_raw = stop_efd.as_raw_fd();

    let notify_tx = if args.policy.needs_notify_send() {
        let (tx, rx) = mpsc::channel();
        let notify_bin = args.notify_bin;
        let notify_settings = args.notify_settings;
        thread::spawn(move || run_seccomp_notify_worker(&notify_bin, &notify_settings, &rx));
        Some(tx)
    } else {
        None
    };

    let handle = thread::spawn(move || {
        let Some(epoll) = Epoll::new() else {
            return;
        };
        let listen_fd = listener.as_raw_fd();
        epoll.add(listen_fd);
        epoll.add(stop_raw);
        let mut notif_fds: BTreeSet<i32> = BTreeSet::new();
        let mut counts: HashMap<(u32, u32), u64> = HashMap::new();
        let mut events = [EpollEvent { events: 0, data: 0 }; 16];
        let ctx = SeccompMonitorCtx {
            table: &args.table,
            policy: &args.policy,
            notify_tx: notify_tx.as_ref(),
            log_path: &args.log_path,
            app_id: &args.app_id,
            fields: args.fields,
        };

        let mut stopping = false;
        while !stopping {
            let n = match epoll.wait(&mut events, -1) {
                Ok(n) => n,
                Err(4) => continue,
                Err(_) => break,
            };
            for ev in &events[..n] {
                let Ok(fd) = i32::try_from(ev.data) else {
                    continue;
                };
                if fd == stop_raw {
                    stopping = true;
                    break;
                }
                if fd == listen_fd {
                    while let Ok((mut stream, _)) = listener.accept() {
                        if let Ok(owned) = recv_byte_with_fd(&stream) {
                            let nfd = owned.into_raw_fd();
                            if epoll.add(nfd) {
                                notif_fds.insert(nfd);
                            } else {
                                unsafe { close(nfd) };
                            }
                        }
                        let _ = stream.write_all(b"A");
                    }
                    continue;
                }
                if (ev.events & (EPOLLHUP | EPOLLERR)) != 0 && (ev.events & EPOLLIN) == 0 {
                    epoll.del_and_close(fd);
                    notif_fds.remove(&fd);
                    continue;
                }
                if handle_seccomp_notif_fd(fd, &ctx, &mut counts) {
                    epoll.del_and_close(fd);
                    notif_fds.remove(&fd);
                }
            }
        }
        for fd in notif_fds {
            epoll.del_and_close(fd);
        }
    });

    SeccompMonitorHandle {
        stop_efd,
        thread: Some(handle),
    }
}

// ---------------------------------------------------------------------------
// Running Sandbox Connection & CLI Forwarding
// ---------------------------------------------------------------------------

fn get_token_for_app(app_id: &str) -> Option<[u8; 16]> {
    let uid = libc_getuid();
    let runtime_base = env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| format!("/run/user/{uid}"));
    let token_path = PathBuf::from(format!("{runtime_base}/sb-tokens/{app_id}.token"));
    if let Ok(bytes) = fs::read(&token_path)
        && bytes.len() == 16
    {
        bytes.try_into().ok()
    } else {
        None
    }
}

fn create_token_for_app(app_id: &str) -> [u8; 16] {
    let uid = libc_getuid();
    let runtime_base = env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| format!("/run/user/{uid}"));
    let tokens_dir = PathBuf::from(format!("{runtime_base}/sb-tokens"));
    let _ = fs::create_dir_all(&tokens_dir);
    let _ = fs::set_permissions(&tokens_dir, fs::Permissions::from_mode(0o700));
    let token_path = tokens_dir.join(format!("{app_id}.token"));

    let mut token = [0u8; 16];
    if let Ok(mut f) = fs::File::open("/dev/urandom") {
        let _ = f.read_exact(&mut token);
    }
    let _ = fs::write(&token_path, token);
    let _ = fs::set_permissions(&token_path, fs::Permissions::from_mode(0o600));
    token
}

fn cleanup_token_for_app(app_id: &str) {
    let uid = libc_getuid();
    let runtime_base = env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| format!("/run/user/{uid}"));
    let _ = fs::remove_file(format!("{runtime_base}/sb-tokens/{app_id}.token"));
}

fn bytes_to_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

#[derive(Clone, Copy)]
enum CliWaitResult {
    Exited(i32),
    WatchdogDied,
}

fn collect_subsystem_env_rules(
    cfg: &SandboxConfig,
    runtime_dir: &str,
) -> Vec<(&'static str, Option<String>)> {
    let mut rules = Vec::new();
    let explicit_or_all = cfg.has_explicit_config;
    if explicit_or_all || (cfg.cli_attach_env_mask & CLI_ENV_WAYLAND) != 0 {
        match cfg.wayland_mode.as_str() {
            "sandboxed" | "passthrough" => {
                let wayland_disp =
                    env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "wayland-0".into());
                rules.push(("WAYLAND_DISPLAY", Some(wayland_disp)));
            }
            _ => rules.push(("WAYLAND_DISPLAY", None)),
        }
    }
    if explicit_or_all || (cfg.cli_attach_env_mask & CLI_ENV_X11) != 0 {
        if cfg.x11_mode == "dir" {
            rules.push(("DISPLAY", Some(":0".into())));
        } else if cfg.x11_mode == "passthrough" && Path::new("/tmp/.X11-unix").exists() {
            let disp = env::var("DISPLAY").unwrap_or_else(|_| ":0".into());
            rules.push(("DISPLAY", Some(disp)));
        } else if cfg.x11_mode == "sandboxed" {
            rules.push(("DISPLAY", Some(":0".into())));
        } else {
            rules.push(("DISPLAY", None));
        }
    }
    if explicit_or_all || (cfg.cli_attach_env_mask & CLI_ENV_DBUS) != 0 {
        if cfg.dbus_mode == "sandboxed" {
            rules.push((
                "DBUS_SESSION_BUS_ADDRESS",
                Some(format!("unix:path={runtime_dir}/nixpak-bus")),
            ));
        } else if cfg.dbus_mode == "passthrough" {
            if let Ok(session_bus) = env::var("DBUS_SESSION_BUS_ADDRESS") {
                rules.push(("DBUS_SESSION_BUS_ADDRESS", Some(session_bus)));
            }
        } else {
            rules.push(("DBUS_SESSION_BUS_ADDRESS", None));
        }
    }
    if (explicit_or_all && (cfg.flags & CFG_SYSTEM_DBUS) != 0)
        || (cfg.cli_attach_env_mask & CLI_ENV_SYS_DBUS) != 0
    {
        if (cfg.flags & CFG_SYSTEM_DBUS) != 0 {
            rules.push((
                "DBUS_SYSTEM_BUS_ADDRESS",
                Some(format!("unix:path={runtime_dir}/nixpak-system-bus")),
            ));
        } else {
            rules.push(("DBUS_SYSTEM_BUS_ADDRESS", None));
        }
    }
    if explicit_or_all {
        rules.push(("SB_SANDBOX", Some(cfg.app_id.clone())));
    }
    if (cfg.flags & CFG_VERBOSE) != 0 {
        rules.push(("SB_RUN_VERBOSE", Some("1".into())));
    }
    rules
}

fn build_attach_env_vars(cfg: &SandboxConfig, runtime_dir: &str) -> Vec<String> {
    let mut merged: BTreeMap<String, Option<String>> =
        env::vars().map(|(k, v)| (k, Some(v))).collect();
    if !cfg.has_explicit_config {
        // Inherit sandbox-managed isolation/identity vars from sb-executor's own
        // environment rather than leaking host values or applying global config.json.
        for key in [
            "DISPLAY",
            "WAYLAND_DISPLAY",
            "DBUS_SESSION_BUS_ADDRESS",
            "DBUS_SYSTEM_BUS_ADDRESS",
            "SB_SANDBOX",
            "APP_ID",
            "MY_CGROUP",
            "MY_SCOPE",
            "SANDBOX_DIR",
            "SANDBOXED_RUNTIME_DIR",
            "FLATPAK_METADATA_FILE",
        ] {
            merged.remove(key);
        }
    }
    for (k, val_opt) in collect_subsystem_env_rules(cfg, runtime_dir) {
        merged.insert(k.to_string(), val_opt);
    }
    let overrides = if cfg.has_explicit_config {
        &cfg.env_overrides
    } else {
        &cfg.cli_env_overrides
    };
    for (k, val_opt) in overrides {
        merged.insert(k.clone(), val_opt.clone());
    }
    merged
        .into_iter()
        .map(|(k, val_opt)| match val_opt {
            Some(v) => format!("{k}={v}"),
            None => k,
        })
        .collect()
}

fn try_connect_running_sandbox(
    ipc_sock: &Path,
    cfg: &SandboxConfig,
    seccomp_bpf: Option<&[u8]>,
    reraise_sig: bool,
    forward_env: bool,
) -> Option<i32> {
    match try_connect_running_sandbox_watched(
        ipc_sock,
        cfg,
        seccomp_bpf,
        reraise_sig,
        -1,
        forward_env,
    )? {
        CliWaitResult::Exited(code) => Some(code),
        CliWaitResult::WatchdogDied => Some(1),
    }
}

fn try_connect_running_sandbox_watched(
    ipc_sock: &Path,
    cfg: &SandboxConfig,
    seccomp_bpf: Option<&[u8]>,
    reraise_sig: bool,
    watchdog_fd: i32,
    forward_env: bool,
) -> Option<CliWaitResult> {
    let mut stream = UnixStream::connect(ipc_sock).ok()?;
    let cwd = env::current_dir().map_or_else(|_| "/".into(), |p| p.to_string_lossy().to_string());
    let uid = libc_getuid();
    let runtime_dir = env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| format!("/run/user/{uid}"));
    let env_vars = if forward_env {
        build_attach_env_vars(cfg, &runtime_dir)
    } else {
        Vec::new()
    };
    let active_bpf = if (cfg.flags & CFG_HELPER_REQ) != 0 {
        None
    } else {
        seccomp_bpf
    };
    let payload = build_exec_payload(&cwd, &cfg.command, &env_vars, active_bpf);
    let payload_len = u32::try_from(payload.len()).unwrap_or(0);

    let is_cli = (cfg.flags & CFG_IS_CLI) != 0;
    let is_tty = unsafe { isatty(0) == 1 };
    let mut flags = 0u32;
    if (cfg.flags & CFG_HELPER_REQ) != 0 {
        flags |= FLAG_HELPER;
    }
    if is_cli {
        flags |= FLAG_WAIT_EXIT;
    }
    if is_tty {
        flags |= FLAG_IS_TTY;
    }
    if active_bpf.is_some() {
        flags |= FLAG_SECCOMP;
    }

    let mut header = IpcHeader::new(MSG_EXEC_REQUEST, payload_len, flags);
    if let Some(token) = get_token_for_app(&cfg.app_id) {
        header.extra = token;
    }
    let fds = if is_cli { vec![0, 1, 2] } else { Vec::new() };
    if send_header_with_fds(&stream, &header, &fds).is_err() {
        return None;
    }
    if stream.write_all(&payload).is_err() {
        return None;
    }
    let _ = stream.flush();

    if !is_cli {
        return Some(CliWaitResult::Exited(0));
    }
    Some(wait_for_cli_exit_response(
        &mut stream,
        is_tty,
        reraise_sig,
        watchdog_fd,
    ))
}

struct SigMaskGuard {
    old_mask: SigSet,
}

impl Drop for SigMaskGuard {
    fn drop(&mut self) {
        unsafe { sigprocmask(SIG_SETMASK, &raw const self.old_mask, std::ptr::null_mut()) };
    }
}

fn forward_cli_signals(sig_fd: RawFd, stream: &mut UnixStream, is_tty: bool) {
    let mut buf = [0u8; 128];
    loop {
        let n = unsafe { read(sig_fd, buf.as_mut_ptr().cast(), buf.len()) };
        if n < 4 {
            break;
        }
        let sig_u32 = u32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]);
        let Ok(sig) = i32::try_from(sig_u32) else {
            continue;
        };
        if sig == SIGWINCH {
            if is_tty {
                send_initial_winsize(stream);
            }
        } else if let Ok(sig_len) = u32::try_from(size_of::<i32>()) {
            let sig_hdr = IpcHeader::new(MSG_SIGNAL, sig_len, 0);
            let _ = stream.write_all(&sig_hdr.to_bytes());
            let _ = stream.write_all(&sig.to_le_bytes());
            let _ = stream.flush();
        }
    }
}

fn send_initial_winsize(stream: &mut UnixStream) {
    let mut ws = WinSizePayload {
        row: 0,
        col: 0,
        xpixel: 0,
        ypixel: 0,
    };
    if unsafe { ioctl(0, TIOCGWINSZ, &raw mut ws.row) } == 0
        && let Ok(ws_len) = u32::try_from(size_of::<WinSizePayload>())
    {
        let ws_hdr = IpcHeader::new(MSG_WINSIZE, ws_len, 0);
        let _ = stream.write_all(&ws_hdr.to_bytes());
        let ws_ptr = (&raw const ws).cast::<u8>();
        let ws_bytes = unsafe { std::slice::from_raw_parts(ws_ptr, size_of::<WinSizePayload>()) };
        let _ = stream.write_all(ws_bytes);
        let _ = stream.flush();
    }
}

fn parse_exit_status(raw_status: i32, reraise_sig: bool) -> i32 {
    let term_sig = raw_status & 0x7f;
    if term_sig != 0 {
        if reraise_sig {
            unsafe { raise(term_sig) };
        }
        128 + term_sig
    } else {
        (raw_status >> 8) & 0xff
    }
}

fn wait_for_cli_exit_response(
    stream: &mut UnixStream,
    is_tty: bool,
    reraise_sig: bool,
    watchdog_fd: i32,
) -> CliWaitResult {
    if is_tty {
        send_initial_winsize(stream);
    }

    let mut mask = SigSet([0u64; 16]);
    let mut old_mask = SigSet([0u64; 16]);
    fill_termination_sigset(&mut mask);
    unsafe {
        sigaddset(&raw mut mask, SIGWINCH);
        sigprocmask(SIG_BLOCK, &raw const mask, &raw mut old_mask);
    }
    let mask_guard = SigMaskGuard { old_mask };

    let sfd_raw = unsafe { signalfd(-1, &raw const mask, SFD_CLOEXEC | SFD_NONBLOCK) };
    if sfd_raw < 0 {
        return CliWaitResult::Exited(1);
    }
    let sig_fd = unsafe { OwnedFd::from_raw_fd(sfd_raw) };
    let stream_fd = stream.as_raw_fd();

    let mut resp_header_buf = [0u8; size_of::<IpcHeader>()];
    let mut header_read = 0;
    let header_status = loop {
        let mut poll_fds = [
            PollFd {
                fd: stream_fd,
                events: POLLIN,
                revents: 0,
            },
            PollFd {
                fd: sig_fd.as_raw_fd(),
                events: POLLIN,
                revents: 0,
            },
            PollFd {
                fd: watchdog_fd,
                events: POLLIN,
                revents: 0,
            },
        ];
        let n = unsafe { poll(poll_fds.as_mut_ptr(), poll_fds.len(), -1) };
        if n < 0 {
            if std::io::Error::last_os_error().raw_os_error() == Some(EINTR) {
                continue;
            }
            break CliWaitResult::Exited(1);
        }
        if watchdog_fd >= 0 && poll_fds[2].revents != 0 {
            break CliWaitResult::WatchdogDied;
        }
        if (poll_fds[1].revents & POLLIN) != 0 {
            forward_cli_signals(sig_fd.as_raw_fd(), stream, is_tty);
        }
        if poll_fds[0].revents != 0 {
            match stream.read(&mut resp_header_buf[header_read..]) {
                Ok(0) => break CliWaitResult::Exited(1),
                Ok(bytes_n) => {
                    header_read += bytes_n;
                    if header_read >= size_of::<IpcHeader>() {
                        break CliWaitResult::Exited(0);
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break CliWaitResult::Exited(1),
            }
        }
    };

    match header_status {
        CliWaitResult::WatchdogDied => return CliWaitResult::WatchdogDied,
        CliWaitResult::Exited(code) if code != 0 => return CliWaitResult::Exited(1),
        CliWaitResult::Exited(_) => {}
    }
    let Some(resp_hdr) = IpcHeader::from_bytes(&resp_header_buf) else {
        return CliWaitResult::Exited(1);
    };
    if resp_hdr.msg_type != MSG_EXIT_RESPONSE {
        return CliWaitResult::Exited(1);
    }
    let mut status_buf = [0u8; 4];
    if stream.read_exact(&mut status_buf).is_err() {
        return CliWaitResult::Exited(1);
    }
    drop(mask_guard);
    CliWaitResult::Exited(parse_exit_status(
        i32::from_le_bytes(status_buf),
        reraise_sig,
    ))
}

fn print_help_and_exit() -> ! {
    safe_println!(concat!(
        "Usage: sb-run [OPTIONS] [-- COMMAND [ARGS...]]\n\n",
        "Options:\n",
        "  -h, --help                        Show this help message and exit\n",
        "  -v, --verbose                     Enable verbose sandbox startup diagnostics\n",
        "  --config <PATH|none>              Use specific config JSON or 'none'\n",
        "  --id <APP_ID>                     Sandbox application identifier\n",
        "  --dir <PATH>                      Custom home directory persistence path\n",
        "  --cli / --gui                     CLI foreground stdio/TTY mode vs GUI scope mode\n",
        "  --uid <UID> / --gid <GID>         Override sandbox user/group ID mapping\n",
        "  --net <MODE> / --no-net           Network: sandboxed | singbox | passthrough | off\n",
        "  --singbox-config <PATH>           Custom sing-box config JSON file\n",
        "  --singbox-json <JSON>             Inline sing-box config JSON string\n",
        "  --edit-singbox                    Edit sing-box config in $EDITOR before launch\n",
        "  --pasta-arg <ARG>                 Extra argument passed to pasta\n",
        "  --bridge <SPEC>                   TCP bridge rule (from|to:[addr:]ports)\n",
        "  --vpnify                          Wrap sandbox execution inside vpnify\n",
        "  --seccomp-arch <ARCH>             Target arch for following seccomp flags: x86_64 | x86 | all\n",
        "  --seccomp / --no-seccomp          Enable/disable seccomp (master or active --seccomp-arch; disabling an arch blocks all its syscalls)\n",
        "  --seccomp-action <ACT>            Default action: eperm | enosys | eacces | einval | enotsup | kill | trap\n",
        "  --seccomp-notify <MODE>           Default notify: notify | log | notify_log | none\n",
        "  --seccomp-notify-urgency <LVL>    Seccomp notify urgency: low | normal | critical\n",
        "  --seccomp-notify-timeout <MS>     Seccomp notify timeout in ms (0 = daemon default)\n",
        "  --seccomp-notify-sound / --no-seccomp-notify-sound Toggle seccomp notify sound\n",
        "  --seccomp-fields <SPEC>           Log/notify fields: all | none | CSV | +/-field\n",
        "                                    (timestamp,app_id,pid,comm,exe,arch,nr,action,count,ip,ip_location,args)\n",
        "  --seccomp-allow <RULES>           Allow comma-separated rules ([@prio:]syscall[:cond])\n",
        "  --seccomp-block <RULES>           Block syscalls or add default deny rules\n",
        "  --seccomp-deny <N:A:RULES>        Add deny rules for notify:action:rules\n",
        "  --seccomp-clear                   Clear seccomp allow list before subsequent allow/file\n",
        "  --seccomp-file <PATH>             Custom allowed syscalls file (JSON array/object or lines)\n",
        "  --syscalls-file <PATH>            Custom syscall number table JSON\n",
        "  --wayland-protocols-file <PATH>   Custom Wayland protocol signature table JSON\n",
        "  --seccomp-list                    Print effective per-arch seccomp rules and policy\n",
        "  --edit-seccomp                    Edit allowed syscalls in $EDITOR\n",
        "  --gpu / --no-gpu                  Toggle GPU acceleration\n",
        "  --gamepad / --no-gamepad          Toggle gamepad/controller access\n",
        "  --audio / --no-audio              Enable/disable both PulseAudio and PipeWire\n",
        "  --pulse <MODE> / --no-pulse       PulseAudio: sandboxed | passthrough | off\n",
        "  --pipewire <M> / --no-pipewire    PipeWire: sandboxed | passthrough | off\n",
        "  --microphone <MODE>               Microphone: off | portal | allow\n",
        "  --stream-audio <MODE>             Stream audio capture: off | portal | allow\n",
        "  --wayland <M> / --no-wayland      Wayland: sandboxed | passthrough | off\n",
        "  --clipboard-filter / --no-clipboard-filter Toggle Wayland clipboard filtering\n",
        "  --clipboard-self / --no-clipboard-self     Toggle same-app_id clipboard restriction\n",
        "  --clipboard-portal / --no-clipboard-portal Toggle AccessDialog portal fallback\n",
        "  --clipboard-portal-timeout <MS>   Portal approval validity timeout in ms\n",
        "  --clipboard-combo / --no-clipboard-combo   Toggle in-proxy key/mouse combo unlock\n",
        "  --clipboard-combos <CSV>          Unlock combos (e.g. \"Ctrl + V,MouseMiddle\")\n",
        "  --clipboard-combo-timeout <MS>    Post-release 1-paste/MIME-drain timeout in ms\n",
        "  --clipboard-notify / --no-clipboard-notify Toggle clipboard notifications\n",
        "  --clipboard-notify-urgency <LVL>  Clipboard notify urgency: low | normal | critical\n",
        "  --clipboard-notify-timeout <MS>   Clipboard notify timeout in ms (0 = default)\n",
        "  --clipboard-notify-sound / --no-clipboard-notify-sound Toggle clipboard notify sound\n",
        "  --clipboard-notify-external / --no-clipboard-notify-external Toggle external read notify\n",
        "  --clipboard-notify-blocked / --no-clipboard-notify-blocked   Toggle blocked read notify\n",
        "  --clipboard-notify-portal / --no-clipboard-notify-portal     Toggle portal-unlocked notify\n",
        "  --clipboard-notify-combo / --no-clipboard-notify-combo       Toggle combo-unlocked notify\n",
        "  --clipboard-notify-self / --no-clipboard-notify-self         Toggle self-paste notify\n",
        "  --x11 <MODE> / --no-x11           X11: sandboxed | passthrough | dir | off\n",
        "  --x11-dir <PATH>                  Host X11 socket dir (.X11-unix) for x11=dir\n",
        "  --webcam <MODE>                   Webcam: auto | portal | off | <nodes>\n",
        "  --dbus <MODE> / --no-dbus         Session D-Bus: sandboxed | passthrough | off\n",
        "  --dbus-talk/own/see/call <V>      Session D-Bus filter rules (--dbus-arg <ARG>)\n",
        "  --system-dbus / --no-system-dbus  Filtered system D-Bus proxy\n",
        "  --system-dbus-talk/own/see/call <V> System D-Bus filter rules (--system-dbus-arg <ARG>)\n",
        "  --landlock / --no-landlock        Toggle Landlock signal scoping\n",
        "  --share-ipc / --unshare-ipc       Share or isolate host IPC namespace\n",
        "  --share-pid / --unshare-pid       Share or isolate host PID namespace\n",
        "  --tmpfs / --no-tmpfs              Toggle ephemeral runtime home cleaned up on exit\n",
        "  --portals / --no-portals          Toggle XDG portals\n",
        "  --flatpak-info                    Mount /.flatpak-info metadata\n",
        "  --flatpak-portal / --no-flatpak-portal Toggle Flatpak sub-sandbox portal\n",
        "  --shm <MODE> / --tmp <MODE>       sandboxed | tmpfs | passthrough | dir\n",
        "  --shm-dir <PATH> / --tmp-dir <P>  Host directory for shm=dir or tmp=dir\n",
        "  --ro / --rw / --dev <PATH>        Bind mounts (accepts SRC:DST); --mkdir <PATH>\n",
        "  --fhs-env <SPEC.json>             Host-side buildFHSEnv spec JSON path\n",
        "  --inside-init <CMD>               Shell command run inside sandbox before exec\n",
        "  --env <KEY=VAL>                   Set environment variable\n",
        "  --unsetenv <KEY>                  Unset environment variable\n",
        "  --bwrap-arg <ARG>                 Raw argument for Bubblewrap\n",
        "  --<helper>-bin <PATH>             Override helper path (bwrap, executor, dbus-proxy,\n",
        "                                    pasta, xwayland-satellite, singbox, rust-bridge,\n",
        "                                    app2unit, systemctl, vpnify, notify-send, gdbus, pw-v4l2)"
    ));
    exit(0);
}

// ---------------------------------------------------------------------------
// Bubblewrap & Subsystem Bind Builders
// ---------------------------------------------------------------------------

fn collect_fhs_etc_splits(cfg: &SandboxConfig, fhs: &FhsEnvSpec) -> BTreeSet<String> {
    let mut splits = BTreeSet::new();
    let targets = cfg.ro_system_paths.iter().map(String::as_str).chain(
        cfg.ro_binds
            .iter()
            .chain(cfg.rw_binds.iter())
            .map(|s| s.split_once(':').map_or(s.as_str(), |(_, dst)| dst)),
    );
    for target in targets {
        if let Some(rest) = target.strip_prefix("/etc/")
            && let Some((sub, _)) = rest.split_once('/')
            && !sub.is_empty()
            && !matches!(sub, "fonts" | "ssl")
            && !fhs.etc_binds.iter().any(|e| e == target)
            && fhs.rootfs.join("etc").join(sub).is_dir()
        {
            splits.insert(sub.to_string());
        }
    }
    splits
}

fn add_fhs_etc_entries(
    cmd: &mut Command,
    rootfs_etc: &Path,
    split_dirs: &BTreeSet<String>,
) -> BTreeSet<String> {
    let mut ignored = BTreeSet::new();
    let Ok(entries) = fs::read_dir(rootfs_etc) else {
        return ignored;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if matches!(name_str.as_ref(), "fonts" | "ssl") {
            continue;
        }
        let dest = format!("/etc/{name_str}");
        let p = entry.path();
        if split_dirs.contains(name_str.as_ref()) && p.is_dir() && !p.is_symlink() {
            cmd.arg("--dir").arg(&dest);
            if let Ok(sub_entries) = fs::read_dir(&p) {
                for se in sub_entries.flatten() {
                    let sp = se.path();
                    let sdest = format!("{dest}/{}", se.file_name().to_string_lossy());
                    cmd.arg(if sp.is_symlink() {
                        "--symlink"
                    } else {
                        "--ro-bind"
                    })
                    .arg(&sp)
                    .arg(&sdest);
                }
            }
        } else {
            cmd.arg(if p.is_symlink() {
                "--symlink"
            } else {
                "--ro-bind"
            })
            .arg(&p)
            .arg(&dest);
        }
        ignored.insert(dest);
    }
    ignored
}

fn add_fhs_env_mounts(
    cmd: &mut Command,
    fhs: &FhsEnvSpec,
    split_dirs: &BTreeSet<String>,
    parent_etc_dir: Option<&Path>,
    cache_src_dir: Option<&Path>,
    network: &str,
    resolv_override: Option<&Path>,
) {
    cmd.arg("--ro-bind").arg("/etc").arg("/.host-etc");
    if let Some(etc_dir) = parent_etc_dir {
        let _ = fs::remove_dir_all(etc_dir);
        let _ = fs::create_dir_all(etc_dir);
        if !fhs.ld_so_conf.is_empty() {
            let _ = fs::write(etc_dir.join("ld.so.conf"), &fhs.ld_so_conf);
        }
        cmd.arg("--bind").arg(etc_dir).arg("/etc");
    } else {
        cmd.arg("--tmpfs").arg("/etc");
    }

    if let Ok(entries) = fs::read_dir(&fhs.rootfs) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if name_str == "etc" {
                continue;
            }
            let dest = format!("/{name_str}");
            let p = entry.path();
            if let Ok(target) = fs::read_link(&p) {
                cmd.arg("--symlink").arg(target).arg(&dest);
            } else {
                cmd.arg("--ro-bind").arg(&p).arg(&dest);
            }
        }
    }

    let etc_ignored = add_fhs_etc_entries(cmd, &fhs.rootfs.join("etc"), split_dirs);
    for host_etc in &fhs.etc_binds {
        if host_etc == "/etc/resolv.conf" {
            if network == "off" {
                continue;
            }
            if let Some(r) = resolv_override
                && r.exists()
            {
                cmd.arg("--ro-bind").arg(r).arg("/etc/resolv.conf");
                continue;
            }
        }
        if !etc_ignored.contains(host_etc)
            && Path::new(host_etc).exists()
            && let Some(rel) = host_etc.strip_prefix("/etc/")
        {
            cmd.arg("--symlink")
                .arg(format!("/.host-etc/{rel}"))
                .arg(host_etc);
        }
    }

    if let Some(src_dir) = cache_src_dir {
        for name in ["ld.so.conf", "ld.so.cache"] {
            let p = src_dir.join(name);
            if p.exists() {
                cmd.arg("--ro-bind").arg(&p).arg(format!("/etc/{name}"));
            }
        }
    }

    for g in &fhs.glibc_dirs {
        let g_etc = g.join("etc");
        cmd.arg("--tmpfs")
            .arg(&g_etc)
            .arg("--symlink")
            .arg("/etc/ld.so.conf")
            .arg(g_etc.join("ld.so.conf"))
            .arg("--symlink")
            .arg("/etc/ld.so.cache")
            .arg(g_etc.join("ld.so.cache"));
        let rpc = g_etc.join("rpc");
        if rpc.exists() {
            cmd.arg("--ro-bind").arg(&rpc).arg(&rpc);
        }
        cmd.arg("--remount-ro").arg(&g_etc);
    }

    cmd.arg("--symlink").arg(&fhs.real_init).arg("/init");
    if fhs.zoneinfo && Path::new("/etc/zoneinfo").exists() {
        cmd.arg("--ro-bind")
            .arg("/etc/zoneinfo")
            .arg("/usr/share/zoneinfo");
    }
}

fn add_system_and_fhs_binds(
    cmd: &mut Command,
    cfg: &SandboxConfig,
    parent_etc_dir: Option<&Path>,
    cache_src_dir: Option<&Path>,
    network: &str,
    resolv_override: Option<&Path>,
) {
    let Some(ref fhs) = cfg.fhs_env else {
        for path in &cfg.ro_system_paths {
            if Path::new(path).exists() {
                cmd.arg("--ro-bind-try").arg(path).arg(path);
            }
        }
        return;
    };

    let split_dirs = collect_fhs_etc_splits(cfg, fhs);
    for path in &cfg.ro_system_paths {
        if path != "/bin"
            && path != "/usr/bin"
            && !path.starts_with("/etc")
            && Path::new(path).exists()
        {
            cmd.arg("--ro-bind-try").arg(path).arg(path);
        }
    }
    add_fhs_env_mounts(
        cmd,
        fhs,
        &split_dirs,
        parent_etc_dir,
        cache_src_dir,
        network,
        resolv_override,
    );
    for path in &cfg.ro_system_paths {
        if let Some(rest) = path.strip_prefix("/etc/")
            && let Some((sub, _)) = rest.split_once('/')
            && split_dirs.contains(sub)
            && Path::new(path).exists()
        {
            cmd.arg("--ro-bind-try").arg(path).arg(path);
        }
    }
}

fn add_user_theme_binds(
    cmd: &mut Command,
    cfg: &SandboxConfig,
    home: &str,
    xdg_config: &str,
    xdg_data: &str,
) {
    let mut bind_subs = |base: &str, subs: &[String]| {
        for sub in subs {
            let p = format!("{base}/{sub}");
            if Path::new(&p).exists() {
                cmd.arg("--ro-bind-try").arg(&p).arg(&p);
            }
        }
    };
    bind_subs(home, &cfg.user_theme_subpaths);
    bind_subs(xdg_config, &cfg.xdg_config_subpaths);
    bind_subs(xdg_data, &cfg.xdg_data_subpaths);
}

fn add_gpu_binds(cmd: &mut Command, cfg: &SandboxConfig) {
    for node in cfg.gpu_dev_nodes.iter().chain(cfg.nvidia_nodes.iter()) {
        if Path::new(node).exists() {
            cmd.arg("--dev-bind").arg(node).arg(node);
        }
    }
    for ro in &cfg.gpu_ro_paths {
        if Path::new(ro).exists() {
            cmd.arg("--ro-bind-try").arg(ro).arg(ro);
        }
    }
}

fn restricted_audio_socket_name(mic: AudioGateMode, stream: AudioGateMode) -> String {
    let mic_suffix = match mic {
        AudioGateMode::Off => "-nomic",
        AudioGateMode::Portal => "-mic-portal",
        AudioGateMode::Allow => "",
    };
    let stream_suffix = match stream {
        AudioGateMode::Off => "",
        AudioGateMode::Portal => "-stream-portal",
        AudioGateMode::Allow => "-stream",
    };
    format!("restricted{mic_suffix}{stream_suffix}")
}

fn add_audio_display_binds(
    cmd: &mut Command,
    cfg: &SandboxConfig,
    runtime_dir: &str,
    sandbox_runtime: &Path,
) {
    let restricted_sock = restricted_audio_socket_name(cfg.microphone, cfg.stream_audio);
    match cfg.pulse_mode.as_str() {
        "sandboxed" => {
            let src = format!("{runtime_dir}/pulse/{restricted_sock}");
            let dst = format!("{runtime_dir}/pulse/native");
            if Path::new(&src).exists() {
                cmd.arg("--ro-bind-try").arg(&src).arg(&dst);
            }
        }
        "passthrough" => {
            let p = format!("{runtime_dir}/pulse/native");
            if Path::new(&p).exists() {
                cmd.arg("--ro-bind-try").arg(&p).arg(&p);
            }
        }
        _ => {}
    }

    match cfg.pipewire_mode.as_str() {
        "sandboxed" => {
            let src = format!("{runtime_dir}/pipewire-0-{restricted_sock}");
            let dst = format!("{runtime_dir}/pipewire-0");
            if Path::new(&src).exists() {
                cmd.arg("--ro-bind-try").arg(&src).arg(&dst);
            }
        }
        "passthrough" => {
            let p = format!("{runtime_dir}/pipewire-0");
            if Path::new(&p).exists() {
                cmd.arg("--ro-bind-try").arg(&p).arg(&p);
            }
        }
        _ => {}
    }

    match cfg.wayland_mode.as_str() {
        "sandboxed" => {
            let wayland_disp = env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "wayland-0".into());
            let wayland_sock = format!("{runtime_dir}/{wayland_disp}");
            let wayland_filtered = sandbox_runtime.join("wayland-secure");
            if !wayland_filtered.exists() {
                fail_exit(&format!(
                    "sandboxed Wayland requested but '{}' does not exist",
                    wayland_filtered.display()
                ));
            }
            cmd.arg("--ro-bind")
                .arg(&wayland_filtered)
                .arg(&wayland_sock);
            cmd.arg("--setenv")
                .arg("WAYLAND_DISPLAY")
                .arg(&wayland_disp);
        }
        "passthrough" => {
            let wayland_disp = env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "wayland-0".into());
            let wayland_sock = format!("{runtime_dir}/{wayland_disp}");
            if Path::new(&wayland_sock).exists() {
                cmd.arg("--ro-bind-try")
                    .arg(&wayland_sock)
                    .arg(&wayland_sock);
            }
            cmd.arg("--setenv")
                .arg("WAYLAND_DISPLAY")
                .arg(&wayland_disp);
        }
        _ => {
            cmd.arg("--unsetenv").arg("WAYLAND_DISPLAY");
        }
    }

    if cfg.x11_mode == "dir"
        && let Some(ref xdir) = cfg.x11_dir
    {
        cmd.arg("--ro-bind").arg(xdir).arg("/tmp/.X11-unix");
        cmd.arg("--setenv").arg("DISPLAY").arg(":0");
    } else if cfg.x11_mode == "passthrough" && Path::new("/tmp/.X11-unix").exists() {
        cmd.arg("--ro-bind")
            .arg("/tmp/.X11-unix")
            .arg("/tmp/.X11-unix");
        let disp = env::var("DISPLAY").unwrap_or_else(|_| ":0".into());
        cmd.arg("--setenv").arg("DISPLAY").arg(&disp);
    } else if cfg.x11_mode == "sandboxed" {
        if cfg.wayland_mode == "off" {
            let x11_dir = sandbox_runtime
                .parent()
                .map_or_else(|| sandbox_runtime.join("x11"), |p| p.join("x11"));
            cmd.arg("--ro-bind").arg(&x11_dir).arg("/tmp/.X11-unix");
        }
        cmd.arg("--setenv").arg("DISPLAY").arg(":0");
    } else {
        cmd.arg("--unsetenv").arg("DISPLAY");
    }
}

fn add_subsystem_binds(
    cmd: &mut Command,
    cfg: &SandboxConfig,
    runtime_dir: &str,
    sandbox_runtime: &Path,
) {
    if (cfg.subsystems & SUBSYS_GPU) != 0 {
        add_gpu_binds(cmd, cfg);
    }
    add_audio_display_binds(cmd, cfg, runtime_dir, sandbox_runtime);

    for rel in &cfg.extra_runtime_ro_binds {
        let p = format!("{runtime_dir}/{rel}");
        if Path::new(&p).exists() {
            cmd.arg("--ro-bind-try").arg(&p).arg(&p);
        }
    }
    if (cfg.subsystems & SUBSYS_GAMEPAD) != 0 {
        add_gamepad_binds(cmd, cfg);
    }
    if cfg.webcam != WebcamMode::Off && !cfg.webcam_sys_path.is_empty() {
        cmd.arg("--ro-bind-try")
            .arg(&cfg.webcam_sys_path)
            .arg(&cfg.webcam_sys_path);
    }
    if cfg.webcam == WebcamMode::Auto
        && !cfg.webcam_sys_path.is_empty()
        && let Ok(entries) = fs::read_dir(&cfg.webcam_sys_path)
    {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if name_str.starts_with("video") {
                let dev_node = format!("/dev/{name_str}");
                if Path::new(&dev_node).exists() {
                    cmd.arg("--dev-bind-try").arg(&dev_node).arg(&dev_node);
                }
            }
        }
    }
}

fn add_gamepad_binds(cmd: &mut Command, cfg: &SandboxConfig) {
    for node in &cfg.gamepad_dev_nodes {
        if Path::new(node).exists() {
            cmd.arg("--dev-bind-try").arg(node).arg(node);
        }
    }
}

enum RuntimeDirBind {
    Host,
    Tmpfs,
    Dir(PathBuf),
}

fn resolve_runtime_dir_bind(
    custom: Option<&Path>,
    mode: &str,
    sandbox_runtime: &Path,
    subdir: &str,
) -> RuntimeDirBind {
    match mode {
        "passthrough" => RuntimeDirBind::Host,
        "tmpfs" => RuntimeDirBind::Tmpfs,
        "dir" => custom.map_or_else(
            || RuntimeDirBind::Dir(sandbox_runtime.join(subdir)),
            |dir| RuntimeDirBind::Dir(dir.to_path_buf()),
        ),
        _ => RuntimeDirBind::Dir(sandbox_runtime.join(subdir)),
    }
}

fn bind_runtime_dir_mount(cmd: &mut Command, bind: RuntimeDirBind, target: &str) {
    match bind {
        RuntimeDirBind::Host => {
            cmd.arg("--bind-try").arg(target).arg(target);
        }
        RuntimeDirBind::Tmpfs => {
            cmd.arg("--tmpfs").arg(target);
        }
        RuntimeDirBind::Dir(dir) => {
            let _ = fs::create_dir_all(&dir);
            cmd.arg("--bind-try").arg(&dir).arg(target);
        }
    }
}

fn add_shared_runtime_binds(cmd: &mut Command, cfg: &SandboxConfig, sandbox_runtime: &Path) {
    bind_runtime_dir_mount(
        cmd,
        resolve_runtime_dir_bind(
            cfg.shm_dir.as_deref(),
            &cfg.shm_mode,
            sandbox_runtime,
            "shm",
        ),
        "/dev/shm",
    );
    bind_runtime_dir_mount(
        cmd,
        resolve_runtime_dir_bind(
            cfg.tmp_dir.as_deref(),
            &cfg.tmp_mode,
            sandbox_runtime,
            "tmp",
        ),
        "/tmp",
    );
}

fn add_session_dbus_binds(
    cmd: &mut Command,
    cfg: &SandboxConfig,
    runtime: &str,
    sandbox_runtime: &Path,
    set_env: bool,
) {
    if cfg.dbus_mode == "sandboxed" {
        let dbus_proxy_sock = sandbox_runtime.join("nixpak-bus");
        cmd.arg("--bind-try")
            .arg(&dbus_proxy_sock)
            .arg(format!("{runtime}/nixpak-bus"));
        cmd.arg("--bind-try")
            .arg(&dbus_proxy_sock)
            .arg(format!("{runtime}/bus"));
        if set_env {
            cmd.arg("--setenv")
                .arg("DBUS_SESSION_BUS_ADDRESS")
                .arg(format!("unix:path={runtime}/nixpak-bus"));
        }
    } else if cfg.dbus_mode == "passthrough" {
        if let Ok(session_bus) = env::var("DBUS_SESSION_BUS_ADDRESS") {
            if let Some(path) = session_bus.strip_prefix("unix:path=") {
                cmd.arg("--bind-try").arg(path).arg(path);
                cmd.arg("--bind-try")
                    .arg(path)
                    .arg(format!("{runtime}/bus"));
            }
            if set_env {
                cmd.arg("--setenv")
                    .arg("DBUS_SESSION_BUS_ADDRESS")
                    .arg(&session_bus);
            }
        }
    } else if set_env {
        cmd.arg("--unsetenv").arg("DBUS_SESSION_BUS_ADDRESS");
    }
}

fn add_session_and_system_dbus_binds(
    cmd: &mut Command,
    cfg: &SandboxConfig,
    runtime: &str,
    sandbox_runtime: &Path,
    set_env: bool,
) {
    add_session_dbus_binds(cmd, cfg, runtime, sandbox_runtime, set_env);

    if (cfg.flags & CFG_SYSTEM_DBUS) != 0 {
        let host_sys_proxy = sandbox_runtime.join("nixpak-system-bus");
        let in_sandbox_sys_proxy = format!("{runtime}/nixpak-system-bus");
        cmd.arg("--bind-try")
            .arg(&host_sys_proxy)
            .arg(&in_sandbox_sys_proxy);
        cmd.arg("--bind-try")
            .arg(&host_sys_proxy)
            .arg("/run/dbus/system_bus_socket");
        if set_env {
            cmd.arg("--setenv")
                .arg("DBUS_SYSTEM_BUS_ADDRESS")
                .arg(format!("unix:path={in_sandbox_sys_proxy}"));
        }
    }
}

fn add_sesatt_doc_mime_binds(
    cmd: &mut Command,
    cfg: &SandboxConfig,
    runtime: &str,
    xdg_config: &str,
) {
    if let Ok(p) = env::var("XDG_RUNTIME_DIR") {
        let host_sesatt = format!("{p}/sesatt/{}", cfg.app_id);
        let in_sandbox_sesatt = format!("{runtime}/sesatt/{}", cfg.app_id);
        let _ = fs::create_dir_all(&host_sesatt);
        cmd.arg("--bind-try")
            .arg(&host_sesatt)
            .arg(&in_sandbox_sesatt);

        let host_doc = format!("{p}/doc/by-app/{}", cfg.app_id);
        cmd.arg("--bind-try")
            .arg(&host_doc)
            .arg(format!("{runtime}/doc"));
    }

    if (cfg.flags & CFG_PORTALS) != 0 {
        let portal_mime = format!("{xdg_config}/mimeapps.list");
        if Path::new(&portal_mime).exists() {
            cmd.arg("--ro-bind-try").arg(&portal_mime).arg(&portal_mime);
        }
    }
}

fn add_ipc_and_dbus_binds(
    cmd: &mut Command,
    cfg: &SandboxConfig,
    runtime: &str,
    sandbox_runtime: &Path,
) {
    cmd.arg("--ro-bind")
        .arg(&cfg.executor_path)
        .arg(format!("{runtime}/bin/sb-executor"));
    add_session_and_system_dbus_binds(cmd, cfg, runtime, sandbox_runtime, true);
}

fn create_flatpak_info(sandbox_runtime: &Path, cfg: &SandboxConfig) -> PathBuf {
    let instance_id = format!("nixpak-app-{}", cfg.app_id);
    let uid = libc_getuid();
    let runtime_base = env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| format!("/run/user/{uid}"));
    let flatpak_dir = PathBuf::from(format!("{runtime_base}/.flatpak/{instance_id}"));
    let _ = fs::create_dir_all(&flatpak_dir);

    let info_path = sandbox_runtime.join("flatpak-info");
    let mut content = format!(
        "[Application]\nname={}\nruntime=runtime/com.nixpak.Platform/x86_64/1\n\n[Context]\n",
        cfg.app_id
    );
    let mut shared = Vec::new();
    if (cfg.flags & CFG_SHARE_IPC) != 0 {
        shared.push("ipc");
    }
    if cfg.network != "off" {
        shared.push("network");
    }
    if !shared.is_empty() {
        let _ = writeln!(content, "shared={};", shared.join(";"));
    }
    if cfg.shm_mode != "off" {
        let _ = writeln!(content, "features=per-app-dev-shm;");
    }

    let _ = write!(
        content,
        "\n[Instance]\ninstance-id={instance_id}\napp-path=/app\nruntime-path=/usr\nflatpak-version=1.18.4\n\n[Session Bus Policy]\n"
    );

    for talk in &cfg.dbus_talk {
        let _ = writeln!(content, "{talk}=talk");
    }
    for own in &cfg.dbus_own {
        let _ = writeln!(content, "{own}=own");
    }
    for see in &cfg.dbus_see {
        let _ = writeln!(content, "{see}=see");
    }

    let _ = fs::write(&info_path, &content);
    let _ = fs::write(flatpak_dir.join("info"), &content);
    unsafe { env::set_var("FLATPAK_METADATA_FILE", flatpak_dir.join("info")) };
    info_path
}

fn add_network_bwrap_args(cmd: &mut Command, cfg: &SandboxConfig, sandbox_runtime: &Path) {
    if cfg.network == "singbox" {
        cmd.arg("--unshare-net");
        cmd.arg("--uid").arg("0").arg("--gid").arg("0");
        for cap in [
            "CAP_NET_ADMIN",
            "CAP_SETFCAP",
            "CAP_NET_RAW",
            "CAP_NET_BIND_SERVICE",
        ] {
            cmd.arg("--cap-add").arg(cap);
        }
        cmd.arg("--dir").arg("/dev/net");
        cmd.arg("--dev-bind-try")
            .arg("/dev/net/tun")
            .arg("/dev/net/tun");
        cmd.arg("--ro-bind-try")
            .arg("/etc/resolv.conf")
            .arg("/etc/resolv.conf");
    } else if cfg.network == "sandboxed" {
        cmd.arg("--unshare-net");
        if !cfg.pasta_dns.is_empty() {
            let resolv_path = sandbox_runtime.join("resolv.conf");
            let _ = fs::write(&resolv_path, format!("nameserver {}\n", cfg.pasta_dns));
            cmd.arg("--ro-bind")
                .arg(&resolv_path)
                .arg("/etc/resolv.conf");
        }
    } else if cfg.network != "passthrough" {
        cmd.arg("--unshare-net");
    }
}

fn is_system_usr_etc_path(path: &str) -> bool {
    ["/usr", "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/etc"]
        .iter()
        .any(|p| path == *p || path.starts_with(&format!("{p}/")))
}

fn add_custom_bind_flags(
    cmd: &mut Command,
    cfg: &SandboxConfig,
    skip_sys_usr_etc: bool,
    create_parents: bool,
) {
    for d in &cfg.mkdir_dirs {
        if !skip_sys_usr_etc || !is_system_usr_etc_path(d) {
            cmd.arg("--dir").arg(d);
        }
    }
    for b in &cfg.ro_binds {
        let (src, dst) = b.split_once(':').unwrap_or((b.as_str(), b.as_str()));
        if !skip_sys_usr_etc || !is_system_usr_etc_path(dst) {
            cmd.arg("--ro-bind-try").arg(src).arg(dst);
        }
    }
    for b in &cfg.rw_binds {
        let (src, dst) = b.split_once(':').unwrap_or((b.as_str(), b.as_str()));
        if skip_sys_usr_etc && is_system_usr_etc_path(dst) {
            continue;
        }
        if create_parents && let Some(parent) = Path::new(src).parent() {
            let _ = fs::create_dir_all(parent);
        }
        cmd.arg("--bind-try").arg(src).arg(dst);
    }
    for b in &cfg.dev_binds {
        let (src, dst) = b.split_once(':').unwrap_or((b.as_str(), b.as_str()));
        if !skip_sys_usr_etc || !is_system_usr_etc_path(dst) {
            cmd.arg("--dev-bind-try").arg(src).arg(dst);
        }
    }
}

fn add_custom_binds_and_env(
    cmd: &mut Command,
    cfg: &SandboxConfig,
    sandbox_runtime: &Path,
    runtime: &str,
) {
    if cfg.network == "singbox" {
        let runtime_sb_cfg = sandbox_runtime.join("sing-box.json");
        if cfg.singbox_config != runtime_sb_cfg {
            if !runtime_sb_cfg.exists() {
                let _ = fs::write(&runtime_sb_cfg, "");
            }
            cmd.arg("--ro-bind")
                .arg(&cfg.singbox_config)
                .arg(format!("{runtime}/sing-box.json"));
        }
    }
    add_custom_bind_flags(cmd, cfg, false, true);
    for (k, val_opt) in &cfg.env_overrides {
        match val_opt {
            Some(v) => cmd.arg("--setenv").arg(k).arg(v),
            None => cmd.arg("--unsetenv").arg(k),
        };
    }
    for arg in &cfg.bwrap_extra_args {
        cmd.arg(arg);
    }
}

fn add_bwrap_pre_exec(
    cmd: &mut Command,
    pasta_sync: Option<(i32, i32)>,
    extra_info_fd: Option<i32>,
    use_landlock: bool,
) {
    let cgroup = env::var("MY_CGROUP").ok();
    let c_path = cgroup.and_then(|cg| CString::new(format!("{cg}/helpers/cgroup.procs")).ok());

    unsafe {
        cmd.pre_exec(move || {
            restore_child_signals_pre_exec();
            if let Some((r_block, w_info)) = pasta_sync {
                let _ = fcntl(r_block, 2, 0);
                let _ = fcntl(w_info, 2, 0);
            }
            if let Some(w_info) = extra_info_fd {
                let _ = fcntl(w_info, 2, 0);
            }
            if let Some(ref path) = c_path {
                let fd = open(path.as_ptr(), 1);
                if fd >= 0 {
                    let pid = getpid();
                    let mut n = u32::try_from(pid).unwrap_or(0);
                    let mut buf = [0u8; 32];
                    let mut rev = [0u8; 16];
                    let mut r_idx = if n == 0 {
                        rev[0] = b'0';
                        1
                    } else {
                        let mut count = 0;
                        while n > 0 {
                            rev[count] = b'0' + u8::try_from(n % 10).unwrap_or(0);
                            n /= 10;
                            count += 1;
                        }
                        count
                    };
                    let mut idx = 0;
                    while r_idx > 0 {
                        r_idx -= 1;
                        buf[idx] = rev[r_idx];
                        idx += 1;
                    }
                    buf[idx] = b'\n';
                    idx += 1;
                    let _ = write(fd, buf.as_ptr().cast(), idx);
                    let _ = close(fd);
                }
            }
            if use_landlock {
                apply_landlock_signal_scoping();
            }
            Ok(())
        });
    }
}

fn add_bwrap_executor_args(
    cmd: &mut Command,
    cfg: &SandboxConfig,
    runtime: &str,
    auth_token_hex: &str,
    has_seccomp: bool,
) {
    cmd.arg(format!("{runtime}/bin/sb-executor"))
        .arg("--socket")
        .arg(format!("{runtime}/ipc.sock"))
        .arg("--ready-pipe")
        .arg(format!("{runtime}/ready_pipe"))
        .arg("--token")
        .arg(auth_token_hex)
        .arg("--migrator-socket")
        .arg(format!("{runtime}/migrator.sock"));

    if has_seccomp {
        cmd.arg("--seccomp-socket")
            .arg(format!("{runtime}/seccomp.sock"));
    }

    if cfg.network == "singbox" {
        cmd.arg("--singbox-bin")
            .arg(&cfg.singbox_bin)
            .arg("--singbox-config")
            .arg(format!("{runtime}/sing-box.json"))
            .arg("--singbox-sock")
            .arg(format!("{runtime}/sing-box.sock"))
            .arg("--orig-uid")
            .arg(libc_getuid().to_string())
            .arg("--orig-gid")
            .arg(libc_getgid().to_string());
        if !cfg.singbox_bridge.is_empty() {
            cmd.arg("--singbox-bridge").arg(&cfg.singbox_bridge);
        }
    }

    if cfg.x11_mode == "sandboxed" && cfg.wayland_mode != "off" {
        cmd.arg("--x11-mode")
            .arg("sandboxed")
            .arg("--xwayland-bin")
            .arg(&cfg.xwayland_satellite_bin);
    }

    if cfg.fhs_env.is_some() {
        cmd.arg("--inside-init").arg("/bin/ldconfig 2>/dev/null");
    }
    for init_cmd in &cfg.inside_init {
        cmd.arg("--inside-init").arg(init_cmd);
    }
}

#[derive(Clone, Copy)]
struct BwrapLaunchOpts {
    pasta_sync: Option<(i32, i32)>,
    extra_info_fd: Option<i32>,
    has_seccomp: bool,
}

fn add_bwrap_ns_and_user_args(cmd: &mut Command, cfg: &SandboxConfig) {
    let disable_userns = (cfg.flags & CFG_FLATPAK_PORTAL) != 0 && !seccomp_allows_userns(cfg);
    if let Some(uid) = cfg.custom_uid {
        cmd.arg("--unshare-user").arg("--uid").arg(uid.to_string());
        if let Some(gid) = cfg.custom_gid {
            cmd.arg("--gid").arg(gid.to_string());
        }
        if disable_userns && cfg.network != "singbox" {
            cmd.arg("--disable-userns");
        }
    } else if disable_userns && cfg.network != "singbox" {
        cmd.arg("--unshare-user").arg("--disable-userns");
    } else {
        cmd.arg("--unshare-user-try");
    }
    if (cfg.flags & CFG_SHARE_IPC) == 0 {
        cmd.arg("--unshare-ipc");
    }
    if (cfg.flags & CFG_SHARE_PID) == 0 {
        cmd.arg("--unshare-pid").arg("--as-pid-1");
    }
    cmd.arg("--unshare-uts").arg("--unshare-cgroup-try");
    cmd.arg("--proc").arg("/proc").arg("--dev").arg("/dev");
    cmd.arg("--dir")
        .arg("/run")
        .arg("--ro-bind-try")
        .arg("/proc/self/ns/user")
        .arg("/run/.userns");
}

fn build_bwrap_command(
    cfg: &SandboxConfig,
    sandbox_runtime: &Path,
    sandbox_home: &Path,
    auth_token_hex: &str,
    opts: BwrapLaunchOpts,
) -> Command {
    let mut cmd = if (cfg.flags & CFG_USE_VPNIFY) != 0 {
        let mut v = Command::new(&cfg.vpnify_bin);
        v.arg(&cfg.bwrap_bin);
        v
    } else {
        Command::new(&cfg.bwrap_bin)
    };

    if let Some((r_block, w_info)) = opts.pasta_sync {
        cmd.arg("--block-fd").arg(r_block.to_string());
        cmd.arg("--info-fd").arg(w_info.to_string());
    } else if let Some(w_info) = opts.extra_info_fd {
        cmd.arg("--info-fd").arg(w_info.to_string());
    }

    let home = env::var("HOME").unwrap_or_else(|_| "/home/user".into());
    let runtime = env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/run/user/1000".into());
    let xdg_config = env::var("XDG_CONFIG_HOME").unwrap_or_else(|_| format!("{home}/.config"));
    let xdg_data = env::var("XDG_DATA_HOME").unwrap_or_else(|_| format!("{home}/.local/share"));

    add_bwrap_ns_and_user_args(&mut cmd, cfg);

    add_network_bwrap_args(&mut cmd, cfg, sandbox_runtime);

    cmd.arg("--bind-try").arg(sandbox_home).arg(&home);
    cmd.arg("--bind-try").arg(sandbox_runtime).arg(&runtime);
    add_shared_runtime_binds(&mut cmd, cfg, sandbox_runtime);

    let _ = fs::create_dir_all(sandbox_runtime.join("bin"));
    add_sesatt_doc_mime_binds(&mut cmd, cfg, &runtime, &xdg_config);

    let fhs_etc_dir = sandbox_runtime.join("fhs-etc");
    let resolv_override = (cfg.network == "sandboxed").then(|| sandbox_runtime.join("resolv.conf"));
    add_system_and_fhs_binds(
        &mut cmd,
        cfg,
        Some(&fhs_etc_dir),
        None,
        &cfg.network,
        resolv_override.as_deref(),
    );
    add_user_theme_binds(&mut cmd, cfg, &home, &xdg_config, &xdg_data);
    add_subsystem_binds(&mut cmd, cfg, &runtime, sandbox_runtime);
    add_ipc_and_dbus_binds(&mut cmd, cfg, &runtime, sandbox_runtime);

    let sandbox_marker = sandbox_runtime.join(".sb-sandbox");
    let _ = fs::write(&sandbox_marker, format!("{}\n", cfg.app_id));
    cmd.arg("--ro-bind")
        .arg(&sandbox_marker)
        .arg("/.sb-sandbox");
    cmd.arg("--setenv").arg("SB_SANDBOX").arg(&cfg.app_id);

    if (cfg.flags & CFG_FLATPAK_INFO) != 0 {
        let flatpak_info_path = create_flatpak_info(sandbox_runtime, cfg);
        cmd.arg("--ro-bind")
            .arg(&flatpak_info_path)
            .arg("/.flatpak-info");
    }
    if (cfg.flags & (CFG_FLATPAK_INFO | CFG_FLATPAK_PORTAL)) != 0 {
        let run_host = sandbox_runtime.join("run-host");
        let _ = fs::create_dir_all(&run_host);
        let _ = fs::write(run_host.join("container-manager"), "flatpak\n");
        cmd.arg("--ro-bind").arg(&run_host).arg("/run/host");
    }

    if (cfg.flags & CFG_VERBOSE) != 0 {
        cmd.arg("--setenv").arg("SB_RUN_VERBOSE").arg("1");
    }

    add_custom_binds_and_env(&mut cmd, cfg, sandbox_runtime, &runtime);
    add_bwrap_executor_args(&mut cmd, cfg, &runtime, auth_token_hex, opts.has_seccomp);
    add_bwrap_pre_exec(
        &mut cmd,
        opts.pasta_sync,
        opts.extra_info_fd,
        (cfg.flags & CFG_LANDLOCK) != 0,
    );
    cmd
}

// ---------------------------------------------------------------------------
// Helpers, Bridges, D-Bus Proxies, Way-Secure, Pasta
// ---------------------------------------------------------------------------

fn spawn_host_bridge(bin: &Path, args: &[&str], host_sock: &Path) -> Option<Child> {
    let mut cmd = Command::new(bin);
    cmd.args(args).arg("-s").arg(host_sock);
    unsafe {
        cmd.pre_exec(|| {
            restore_child_signals_pre_exec();
            Ok(())
        });
    }
    cmd.spawn().ok()
}

fn setup_bridges(cfg: &SandboxConfig, sandbox_runtime: &Path, ipc_sock: &Path) -> Vec<Child> {
    if cfg.network == "passthrough" {
        return Vec::new();
    }
    let mut children = Vec::new();
    let runtime = env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/run/user/1000".into());

    for (idx, bridge) in cfg.bridges.iter().enumerate() {
        let sock_name = format!("bridge_{idx}.sock");
        let host_sock = sandbox_runtime.join(&sock_name);
        let in_sandbox_sock = format!("{runtime}/{sock_name}");
        let _ = fs::remove_file(&host_sock);
        let addr_spec = format!("{}:[{}]", bridge.address, bridge.ports);

        match bridge.direction {
            BridgeDirection::FromSandbox => {
                if let Some(c) = spawn_host_bridge(
                    &cfg.rust_bridge_bin,
                    &["-r", "pass", "--address", &addr_spec],
                    &host_sock,
                ) {
                    children.push(c);
                }
                let mut bridge_cfg = SandboxConfig::for_helper_stub(cfg);
                bridge_cfg.command = vec![
                    cfg.rust_bridge_bin.to_string_lossy().to_string(),
                    "-r".into(),
                    "listen".into(),
                    "--address".into(),
                    addr_spec,
                    "-s".into(),
                    in_sandbox_sock,
                ];
                let _ = try_connect_running_sandbox(ipc_sock, &bridge_cfg, None, false, false);
            }
            BridgeDirection::ToSandbox => {
                let mut bridge_cfg = SandboxConfig::for_helper_stub(cfg);
                bridge_cfg.command = vec![
                    cfg.rust_bridge_bin.to_string_lossy().to_string(),
                    "-r".into(),
                    "pass".into(),
                    "--address".into(),
                    addr_spec.clone(),
                    "-s".into(),
                    in_sandbox_sock,
                ];
                let _ = try_connect_running_sandbox(ipc_sock, &bridge_cfg, None, false, false);
                if let Some(c) = spawn_host_bridge(
                    &cfg.rust_bridge_bin,
                    &["-r", "listen", "--address", &addr_spec],
                    &host_sock,
                ) {
                    children.push(c);
                }
            }
        }
    }
    children
}

impl SandboxConfig {
    fn for_helper_stub(parent: &Self) -> Self {
        Self {
            app_id: parent.app_id.clone(),
            custom_dir: None,
            network: parent.network.clone(),
            wayland_mode: parent.wayland_mode.clone(),
            clipboard_filter: parent.clipboard_filter.clone(),
            x11_mode: parent.x11_mode.clone(),
            x11_dir: parent.x11_dir.clone(),
            pulse_mode: parent.pulse_mode.clone(),
            pipewire_mode: parent.pipewire_mode.clone(),
            microphone: parent.microphone,
            stream_audio: parent.stream_audio,
            dbus_mode: parent.dbus_mode.clone(),
            shm_mode: parent.shm_mode.clone(),
            shm_dir: parent.shm_dir.clone(),
            tmp_mode: parent.tmp_mode.clone(),
            tmp_dir: parent.tmp_dir.clone(),
            bridges: Vec::new(),
            subsystems: 0,
            flags: CFG_HELPER_REQ | (parent.flags & CFG_VERBOSE),
            webcam: WebcamMode::Off,
            pw_v4l2_bin: parent.pw_v4l2_bin.clone(),
            executor_path: PathBuf::new(),
            dbus_talk: Vec::new(),
            dbus_own: Vec::new(),
            dbus_see: Vec::new(),
            dbus_calls: Vec::new(),
            dbus_extra_args: Vec::new(),
            system_dbus_talk: Vec::new(),
            system_dbus_own: Vec::new(),
            system_dbus_see: Vec::new(),
            system_dbus_calls: Vec::new(),
            system_dbus_extra_args: Vec::new(),
            rw_binds: Vec::new(),
            ro_binds: Vec::new(),
            dev_binds: Vec::new(),
            mkdir_dirs: Vec::new(),
            bwrap_extra_args: Vec::new(),
            env_overrides: BTreeMap::new(),
            cli_env_overrides: BTreeMap::new(),
            has_explicit_config: false,
            cli_attach_env_mask: 0,
            singbox_bin: parent.singbox_bin.clone(),
            singbox_config: parent.singbox_config.clone(),
            singbox_json: None,
            dbus_proxy_bin: parent.dbus_proxy_bin.clone(),
            pasta_bin: parent.pasta_bin.clone(),
            xwayland_satellite_bin: parent.xwayland_satellite_bin.clone(),
            bwrap_bin: parent.bwrap_bin.clone(),
            rust_bridge_bin: parent.rust_bridge_bin.clone(),
            app2unit_bin: parent.app2unit_bin.clone(),
            systemctl_bin: parent.systemctl_bin.clone(),
            vpnify_bin: parent.vpnify_bin.clone(),
            notify_send_bin: parent.notify_send_bin.clone(),
            gdbus_bin: parent.gdbus_bin.clone(),
            syscalls_file: parent.syscalls_file.clone(),
            wayland_protocols_file: parent.wayland_protocols_file.clone(),
            seccomp_notify_settings: parent.seccomp_notify_settings.clone(),
            seccomp_fields: parent.seccomp_fields,
            seccomp_arch: default_seccomp_arches(),
            cli_seccomp_arch: None,
            seccomp_cli_ops: Vec::new(),
            pasta_args: Vec::new(),
            pasta_dns: String::new(),
            singbox_bridge: String::new(),
            ro_system_paths: Vec::new(),
            user_theme_subpaths: Vec::new(),
            xdg_config_subpaths: Vec::new(),
            xdg_data_subpaths: Vec::new(),
            nvidia_nodes: Vec::new(),
            gpu_dev_nodes: Vec::new(),
            gpu_ro_paths: Vec::new(),
            gamepad_dev_nodes: Vec::new(),
            webcam_sys_path: String::new(),
            portal_etc_paths: Vec::new(),
            extra_runtime_ro_binds: Vec::new(),
            custom_uid: None,
            custom_gid: None,
            fhs_env: None,
            inside_init: Vec::new(),
            command: Vec::new(),
        }
    }
}

const SB_ORIGIN_PREFIX: &str = "application/x-sb-origin.";

const WL_DISPLAY_SYNC: u16 = 0;
const WL_DISPLAY_GET_REGISTRY: u16 = 1;
const WL_DISPLAY_EV_ERROR: u16 = 0;
const WL_DISPLAY_EV_DELETE_ID: u16 = 1;

const WL_REGISTRY_BIND: u16 = 0;
const WL_REGISTRY_EV_GLOBAL: u16 = 0;

const WL_CALLBACK_EV_DONE: u16 = 0;

const WL_DATA_OFFER_RECEIVE: u16 = 1;
const WL_DATA_OFFER_EV_OFFER: u16 = 0;

const WL_DATA_SOURCE_OFFER: u16 = 0;
const WL_DATA_SOURCE_EV_SEND: u16 = 1;

const WL_DATA_DEVICE_SET_SELECTION: u16 = 1;
const WL_DATA_DEVICE_EV_ENTER: u16 = 1;
const WL_DATA_DEVICE_EV_SELECTION: u16 = 5;

const ZWP_PRIMARY_OFFER_RECEIVE: u16 = 0;
const ZWP_PRIMARY_OFFER_EV_OFFER: u16 = 0;

const ZWP_PRIMARY_SOURCE_OFFER: u16 = 0;
const ZWP_PRIMARY_SOURCE_EV_SEND: u16 = 0;

const ZWP_PRIMARY_DEVICE_SET_SELECTION: u16 = 0;
const ZWP_PRIMARY_DEVICE_EV_SELECTION: u16 = 1;

const WL_KEYBOARD_EV_KEYMAP: u16 = 0;
const WL_KEYBOARD_EV_ENTER: u16 = 1;
const WL_KEYBOARD_EV_LEAVE: u16 = 2;
const WL_KEYBOARD_EV_KEY: u16 = 3;
const WL_KEYBOARD_EV_MODIFIERS: u16 = 4;

const WL_POINTER_EV_ENTER: u16 = 0;
const WL_POINTER_EV_LEAVE: u16 = 1;
const WL_POINTER_EV_BUTTON: u16 = 3;

const SECCTX_MGR_DESTROY: u16 = 0;
const SECCTX_MGR_CREATE_LISTENER: u16 = 1;
const SECCTX_DESTROY: u16 = 0;
const SECCTX_SET_ENGINE: u16 = 1;
const SECCTX_SET_APP_ID: u16 = 2;
const SECCTX_SET_INSTANCE_ID: u16 = 3;
const SECCTX_COMMIT: u16 = 4;

const MOD_BIT_SHIFT: u8 = 1 << 0;
const MOD_BIT_CTRL: u8 = 1 << 1;
const MOD_BIT_ALT: u8 = 1 << 2;
const MOD_BIT_SUPER: u8 = 1 << 3;

#[repr(C, align(8))]
struct WlCmsgRecvBuffer([u8; 4096]);

#[repr(C, align(8))]
struct WlCmsgSendBuffer([u8; 1024]);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum SelectionKind {
    Clipboard,
    Primary,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ClipboardNotifyCategory {
    SelfRead,
    KeyCombo,
    Portal,
    External,
    Blocked,
}

impl ClipboardNotifyCategory {
    const fn as_str(self) -> &'static str {
        match self {
            Self::SelfRead => "self",
            Self::KeyCombo => "key_combo",
            Self::Portal => "portal",
            Self::External => "external",
            Self::Blocked => "blocked",
        }
    }

    const fn outcome_str(self) -> &'static str {
        match self {
            Self::Blocked => "blocked",
            Self::SelfRead | Self::KeyCombo | Self::Portal | Self::External => "allowed",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct ClipboardNotifyKey {
    kind: SelectionKind,
    category: ClipboardNotifyCategory,
    source: String,
}

struct ClipboardNotifyJob {
    key: ClipboardNotifyKey,
    app_id: String,
    settings: NotifySettings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ComboTrigger {
    Key(u32),
    Button(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ComboSpec {
    mods: u8,
    trigger: ComboTrigger,
}

fn map_key_token(tok: &str) -> Option<ComboTrigger> {
    if let Some(raw) = tok.strip_prefix("key:") {
        let code = parse_u32_auto(raw)?;
        return Some(ComboTrigger::Key(code));
    }
    if let Some(raw) = tok.strip_prefix("btn:") {
        let code = parse_u32_auto(raw)?;
        return Some(ComboTrigger::Button(code));
    }
    let lower = tok.to_ascii_lowercase();
    let code = match lower.as_str() {
        "mouseleft" | "btnleft" | "btn_left" => return Some(ComboTrigger::Button(0x110)),
        "mouseright" | "btnright" | "btn_right" => return Some(ComboTrigger::Button(0x111)),
        "mousemiddle" | "middleclick" | "btnmiddle" | "btn_middle" => {
            return Some(ComboTrigger::Button(0x112));
        }
        "mouseside" | "btnside" | "btn_side" => return Some(ComboTrigger::Button(0x113)),
        "mouseextra" | "btnextra" | "btn_extra" => return Some(ComboTrigger::Button(0x114)),
        "esc" | "escape" => 1,
        "1" => 2,
        "2" => 3,
        "3" => 4,
        "4" => 5,
        "5" => 6,
        "6" => 7,
        "7" => 8,
        "8" => 9,
        "9" => 10,
        "0" => 11,
        "backspace" => 14,
        "tab" => 15,
        "q" => 16,
        "w" => 17,
        "e" => 18,
        "r" => 19,
        "t" => 20,
        "y" => 21,
        "u" => 22,
        "i" => 23,
        "o" => 24,
        "p" => 25,
        "enter" | "return" => 28,
        "a" => 30,
        "s" => 31,
        "d" => 32,
        "f" => 33,
        "g" => 34,
        "h" => 35,
        "j" => 36,
        "k" => 37,
        "l" => 38,
        "z" => 44,
        "x" => 45,
        "c" => 46,
        "v" => 47,
        "b" => 48,
        "n" => 49,
        "m" => 50,
        "space" => 57,
        "f1" => 59,
        "f2" => 60,
        "f3" => 61,
        "f4" => 62,
        "f5" => 63,
        "f6" => 64,
        "f7" => 65,
        "f8" => 66,
        "f9" => 67,
        "f10" => 68,
        "f11" => 87,
        "f12" => 88,
        "home" => 102,
        "up" => 103,
        "pageup" => 104,
        "left" => 105,
        "right" => 106,
        "end" => 107,
        "down" => 108,
        "pagedown" => 109,
        "insert" => 110,
        "delete" => 111,
        "f13" => 183,
        "f14" => 184,
        "f15" => 185,
        "f16" => 186,
        "f17" => 187,
        "f18" => 188,
        "f19" => 189,
        "f20" => 190,
        "f21" => 191,
        "f22" => 192,
        "f23" => 193,
        "f24" => 194,
        _ => return None,
    };
    Some(ComboTrigger::Key(code))
}

fn parse_u32_auto(s: &str) -> Option<u32> {
    let t = s.trim();
    t.strip_prefix("0x")
        .or_else(|| t.strip_prefix("0X"))
        .map_or_else(
            || t.parse::<u32>().ok(),
            |h| u32::from_str_radix(h, 16).ok(),
        )
}

fn parse_combo_list(combos: &[String]) -> Result<Vec<ComboSpec>, String> {
    let mut parsed = Vec::with_capacity(combos.len());
    for raw in combos {
        let mut mods = 0u8;
        let mut trigger: Option<ComboTrigger> = None;
        for part in raw.split('+').map(str::trim).filter(|s| !s.is_empty()) {
            match part.to_ascii_lowercase().as_str() {
                "shift" => mods |= MOD_BIT_SHIFT,
                "ctrl" | "control" => mods |= MOD_BIT_CTRL,
                "alt" | "mod1" => mods |= MOD_BIT_ALT,
                "super" | "meta" | "logo" | "mod4" => mods |= MOD_BIT_SUPER,
                _ => {
                    if trigger.is_some() {
                        return Err(format!(
                            "combo '{raw}' specifies multiple non-modifier keys"
                        ));
                    }
                    let Some(trig) = map_key_token(part) else {
                        return Err(format!("unknown key/button token '{part}' in '{raw}'"));
                    };
                    trigger = Some(trig);
                }
            }
        }
        let Some(trig) = trigger else {
            return Err(format!("combo '{raw}' is missing a trigger key or button"));
        };
        parsed.push(ComboSpec {
            mods,
            trigger: trig,
        });
    }
    Ok(parsed)
}

#[derive(Clone, Copy)]
struct XkbModMap {
    shift: u32,
    ctrl: u32,
    alt: u32,
    super_key: u32,
}

impl XkbModMap {
    const fn default_xkb() -> Self {
        Self {
            shift: 1 << 0,
            ctrl: 1 << 2,
            alt: 1 << 3,
            super_key: 1 << 6,
        }
    }

    const fn logical_mods(self, depressed: u32) -> u8 {
        let mut out = 0u8;
        if (depressed & self.shift) != 0 {
            out |= MOD_BIT_SHIFT;
        }
        if (depressed & self.ctrl) != 0 {
            out |= MOD_BIT_CTRL;
        }
        if (depressed & self.alt) != 0 {
            out |= MOD_BIT_ALT;
        }
        if (depressed & self.super_key) != 0 {
            out |= MOD_BIT_SUPER;
        }
        out
    }

    fn update_from_keymap_fd(&mut self, fd: RawFd, size: u32) {
        let capped = usize::try_from(size).unwrap_or(0).min(1024 * 1024);
        if capped == 0 {
            return;
        }
        let mut buf = vec![0u8; capped];
        let mut off = 0usize;
        while off < capped {
            let n = unsafe {
                pread(
                    fd,
                    buf[off..].as_mut_ptr().cast(),
                    capped - off,
                    i64::try_from(off).unwrap_or(0),
                )
            };
            if n <= 0 {
                break;
            }
            let Ok(u) = usize::try_from(n) else {
                break;
            };
            off += u;
        }
        let text = String::from_utf8_lossy(&buf[..off]);
        let mut alt = 0u32;
        let mut sup = 0u32;
        for line in text.lines() {
            let trimmed = line.trim();
            let Some(rest) = trimmed.strip_prefix("modifier_map ") else {
                continue;
            };
            let bit = if rest.starts_with("Mod1") {
                1u32 << 3
            } else if rest.starts_with("Mod2") {
                1u32 << 4
            } else if rest.starts_with("Mod3") {
                1u32 << 5
            } else if rest.starts_with("Mod4") {
                1u32 << 6
            } else if rest.starts_with("Mod5") {
                1u32 << 7
            } else {
                0
            };
            if bit == 0 {
                continue;
            }
            if rest.contains("<LALT>") || rest.contains("<RALT>") || rest.contains("Alt_") {
                alt |= bit;
            }
            if rest.contains("<LWIN>") || rest.contains("<RWIN>") || rest.contains("Super_") {
                sup |= bit;
            }
        }
        if alt != 0 {
            self.alt = alt;
        }
        if sup != 0 {
            self.super_key = sup;
        }
    }
}

#[derive(Clone, Copy)]
enum WlArgKind {
    Word32,
    Str,
    Arr,
    Fd,
    NewId(Option<u16>),
    RegistryBind,
}

#[derive(Clone)]
struct WlMsgSig {
    is_destructor: bool,
    fd_count: usize,
    args: Vec<WlArgKind>,
}

#[derive(Default)]
struct WlIfaceSig {
    req: Vec<WlMsgSig>,
    ev: Vec<WlMsgSig>,
}

struct KnownWlIfaces {
    wl_display: Option<u16>,
    wl_keyboard: Option<u16>,
    wl_pointer: Option<u16>,
    wl_data_device: Option<u16>,
    wl_data_source: Option<u16>,
    wl_data_offer: Option<u16>,
    primary_dev: Option<u16>,
    primary_src: Option<u16>,
    primary_offer: Option<u16>,
}

struct WaylandProtoTable {
    ids: HashMap<String, u16>,
    ifaces: Vec<WlIfaceSig>,
    known: KnownWlIfaces,
}

impl WaylandProtoTable {
    fn parse_sig_str(raw: &str, ids: &HashMap<String, u16>) -> WlMsgSig {
        let (flags_part, args_part) = raw.split_once('|').unwrap_or(("", raw));
        let is_destructor = flags_part.contains('D');
        let mut args = Vec::new();
        let mut fd_count = 0usize;
        if !args_part.is_empty() {
            for tok in args_part.split(',') {
                match tok {
                    "4" => args.push(WlArgKind::Word32),
                    "s" => args.push(WlArgKind::Str),
                    "a" => args.push(WlArgKind::Arr),
                    "h" => {
                        fd_count += 1;
                        args.push(WlArgKind::Fd);
                    }
                    "N" => args.push(WlArgKind::RegistryBind),
                    _ if tok.starts_with('n') => {
                        let target = tok.strip_prefix("n:").unwrap_or("");
                        let target_id = if target.is_empty() {
                            None
                        } else {
                            ids.get(target).copied()
                        };
                        args.push(WlArgKind::NewId(target_id));
                    }
                    _ => fail_exit(&format!("unknown wayland signature arg '{tok}'")),
                }
            }
        }
        WlMsgSig {
            is_destructor,
            fd_count,
            args,
        }
    }

    fn load(path: &Path) -> Self {
        let root = read_and_parse_json_file(path);
        let iface_obj = root
            .get_req("interfaces", "wayland_protocols")
            .as_obj("interfaces");
        let mut ids = HashMap::with_capacity(iface_obj.len());
        for (idx, name) in iface_obj.keys().enumerate() {
            let id = u16::try_from(idx)
                .unwrap_or_else(|_| fail_exit("wayland interface count exceeds u16"));
            ids.insert(name.clone(), id);
        }
        let mut ifaces = Vec::with_capacity(iface_obj.len());
        for name in iface_obj.keys() {
            let val = &iface_obj[name];
            let parse_list = |key: &str| -> Vec<WlMsgSig> {
                val.opt_str_list(key, name)
                    .into_iter()
                    .map(|s| Self::parse_sig_str(&s, &ids))
                    .collect()
            };
            ifaces.push(WlIfaceSig {
                req: parse_list("req"),
                ev: parse_list("ev"),
            });
        }
        let known = KnownWlIfaces {
            wl_display: ids.get("wl_display").copied(),
            wl_keyboard: ids.get("wl_keyboard").copied(),
            wl_pointer: ids.get("wl_pointer").copied(),
            wl_data_device: ids.get("wl_data_device").copied(),
            wl_data_source: ids.get("wl_data_source").copied(),
            wl_data_offer: ids.get("wl_data_offer").copied(),
            primary_dev: ids.get("zwp_primary_selection_device_v1").copied(),
            primary_src: ids.get("zwp_primary_selection_source_v1").copied(),
            primary_offer: ids.get("zwp_primary_selection_offer_v1").copied(),
        };
        Self { ids, ifaces, known }
    }

    fn msg_sig(&self, iface_id: u16, is_event: bool, opcode: u16) -> Option<&WlMsgSig> {
        let iface = self.ifaces.get(usize::from(iface_id))?;
        let list = if is_event { &iface.ev } else { &iface.req };
        list.get(usize::from(opcode))
    }

    fn extract_created_id(&self, frame: &[u8], sig: &WlMsgSig) -> Option<(u32, u16)> {
        let mut off = 8usize;
        for &arg in &sig.args {
            match arg {
                WlArgKind::Word32 => off += 4,
                WlArgKind::Str | WlArgKind::Arr => {
                    let len = usize::try_from(read_wl_u32(frame, off)?).ok()?;
                    let padded = (len + 3) & !3;
                    off = off.checked_add(4 + padded)?;
                }
                WlArgKind::Fd => {}
                WlArgKind::NewId(opt_iface) => {
                    let new_id = read_wl_u32(frame, off)?;
                    return opt_iface.map(|id| (new_id, id));
                }
                WlArgKind::RegistryBind => {
                    let (iface_name, next_off) = read_wl_str(frame, off)?;
                    let new_id = read_wl_u32(frame, next_off + 4)?;
                    return self.ids.get(&iface_name).map(|&id| (new_id, id));
                }
            }
        }
        None
    }
}

fn read_wl_u32(buf: &[u8], off: usize) -> Option<u32> {
    let slice = buf.get(off..off + 4)?;
    Some(u32::from_ne_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_wl_str(buf: &[u8], off: usize) -> Option<(String, usize)> {
    let len = usize::try_from(read_wl_u32(buf, off)?).ok()?;
    let start = off + 4;
    if len == 0 {
        return Some((String::new(), start));
    }
    let padded = (len + 3) & !3;
    let end = start.checked_add(padded)?;
    let raw = buf.get(start..start + len)?;
    let trimmed = raw.strip_suffix(b"\0").unwrap_or(raw);
    let s = String::from_utf8_lossy(trimmed).into_owned();
    Some((s, end))
}

fn append_wl_str(payload: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    let len = u32::try_from(bytes.len() + 1).unwrap_or(1);
    payload.extend_from_slice(&len.to_ne_bytes());
    payload.extend_from_slice(bytes);
    payload.push(0);
    while !payload.len().is_multiple_of(4) {
        payload.push(0);
    }
}

fn build_wl_frame(obj_id: u32, opcode: u16, payload: &[u8]) -> Vec<u8> {
    let total = u32::try_from(8 + payload.len()).unwrap_or(8);
    let word1 = (total << 16) | u32::from(opcode);
    let mut out = Vec::with_capacity(8 + payload.len());
    out.extend_from_slice(&obj_id.to_ne_bytes());
    out.extend_from_slice(&word1.to_ne_bytes());
    out.extend_from_slice(payload);
    out
}

fn build_wl_str_frame(obj_id: u32, opcode: u16, s: &str) -> Vec<u8> {
    let mut payload = Vec::new();
    append_wl_str(&mut payload, s);
    build_wl_frame(obj_id, opcode, &payload)
}

fn build_wl_bind_frame(reg_id: u32, name: u32, iface: &str, version: u32, new_id: u32) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&name.to_ne_bytes());
    append_wl_str(&mut payload, iface);
    payload.extend_from_slice(&version.to_ne_bytes());
    payload.extend_from_slice(&new_id.to_ne_bytes());
    build_wl_frame(reg_id, WL_REGISTRY_BIND, &payload)
}

fn send_wl_blocking_with_fds(sock: &UnixStream, data: &[u8], fds: &[RawFd]) -> std::io::Result<()> {
    if fds.is_empty() {
        return (&*sock).write_all(data);
    }
    let mut iov = LibcIovec {
        iov_base: data.as_ptr().cast::<c_void>().cast_mut(),
        iov_len: data.len(),
    };
    let mut cmsg_buf = WlCmsgSendBuffer([0u8; 1024]);
    let raw_len = size_of::<LibcCmsghdr>() + std::mem::size_of_val(fds);
    let control_space = (raw_len + 7) & !7;
    let msg = LibcMsghdr {
        name: std::ptr::null_mut(),
        namelen: 0,
        _pad1: 0,
        iov: &raw mut iov,
        iovlen: 1,
        control: cmsg_buf.0.as_mut_ptr().cast(),
        controllen: control_space,
        flags: 0,
        _pad2: 0,
    };
    let cmsghdr_ptr = msg.control.cast::<LibcCmsghdr>();
    unsafe {
        (*cmsghdr_ptr).len = raw_len;
        (*cmsghdr_ptr).level = SOL_SOCKET;
        (*cmsghdr_ptr).type_ = SCM_RIGHTS;
        let data_ptr = cmsghdr_ptr.add(1).cast::<RawFd>();
        for (idx, &fd) in fds.iter().enumerate() {
            *data_ptr.add(idx) = fd;
        }
    }
    let n = unsafe { sendmsg(sock.as_raw_fd(), &raw const msg, MSG_NOSIGNAL) };
    if n < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let sent = usize::try_from(n).unwrap_or(0);
    if sent < data.len() {
        (&*sock).write_all(&data[sent..])?;
    }
    Ok(())
}

fn wait_wl_setup_sync(
    sock: &UnixStream,
    sync_cb_id: u32,
    reg_id: u32,
    sec_mgr_name: &mut Option<u32>,
) {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        while buf.len() >= 8 {
            let Some(obj_id) = read_wl_u32(&buf, 0) else {
                break;
            };
            let Some(word1) = read_wl_u32(&buf, 4) else {
                break;
            };
            let size = usize::try_from(word1 >> 16).unwrap_or(0);
            let opcode = u16::try_from(word1 & 0xFFFF).unwrap_or(0);
            if size < 8 {
                fail_exit("corrupt Wayland message during security-context setup");
            }
            if buf.len() < size {
                break;
            }
            let frame: Vec<u8> = buf.drain(..size).collect();
            if obj_id == 1 && opcode == WL_DISPLAY_EV_ERROR {
                let err_msg = read_wl_str(&frame, 16).map_or_else(String::new, |(s, _)| s);
                fail_exit(&format!("Wayland compositor error: {err_msg}"));
            }
            if obj_id == reg_id
                && opcode == WL_REGISTRY_EV_GLOBAL
                && let (Some(g_name), Some((iface, _))) =
                    (read_wl_u32(&frame, 8), read_wl_str(&frame, 12))
                && iface == "wp_security_context_manager_v1"
            {
                *sec_mgr_name = Some(g_name);
            }
            if obj_id == sync_cb_id && opcode == WL_CALLBACK_EV_DONE {
                return;
            }
        }
        let n = (&*sock)
            .read(&mut chunk)
            .unwrap_or_else(|e| fail_exit(&format!("Wayland setup read failed: {e}")));
        if n == 0 {
            fail_exit("Wayland compositor closed connection during security-context setup");
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

fn resolve_host_wayland_socket() -> PathBuf {
    let disp = env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "wayland-0".into());
    let p = Path::new(&disp);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        let uid = libc_getuid();
        let runtime = env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| format!("/run/user/{uid}"));
        Path::new(&runtime).join(disp)
    }
}

fn try_cloexec_pipe() -> Option<(OwnedFd, OwnedFd)> {
    let mut fds = [0i32; 2];
    if unsafe { pipe(fds.as_mut_ptr()) } != 0 {
        return None;
    }
    unsafe {
        let _ = fcntl(fds[0], F_SETFD, 1);
        let _ = fcntl(fds[1], F_SETFD, 1);
        Some((OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])))
    }
}

fn create_cloexec_pipe() -> (OwnedFd, OwnedFd) {
    try_cloexec_pipe()
        .unwrap_or_else(|| fail_exit("failed to create Wayland security-context close pipe"))
}

fn register_wayland_security_context(cfg: &SandboxConfig, upstream_sock: &Path) -> OwnedFd {
    let host_sock = resolve_host_wayland_socket();
    let stream = UnixStream::connect(&host_sock).unwrap_or_else(|e| {
        fail_exit(&format!(
            "failed to connect to host Wayland socket '{}': {e}",
            host_sock.display()
        ))
    });

    let reg_req = build_wl_frame(1, WL_DISPLAY_GET_REGISTRY, &2u32.to_ne_bytes());
    let sync_req1 = build_wl_frame(1, WL_DISPLAY_SYNC, &3u32.to_ne_bytes());
    let mut init_bytes = reg_req;
    init_bytes.extend_from_slice(&sync_req1);
    if let Err(e) = send_wl_blocking_with_fds(&stream, &init_bytes, &[]) {
        fail_exit(&format!("failed to send Wayland registry query: {e}"));
    }

    let mut sec_mgr_name = None;
    wait_wl_setup_sync(&stream, 3, 2, &mut sec_mgr_name);
    let mgr_global = sec_mgr_name.unwrap_or_else(|| {
        fail_exit("compositor does not advertise wp_security_context_manager_v1");
    });

    let _ = fs::remove_file(upstream_sock);
    let upstream_listener = UnixListener::bind(upstream_sock).unwrap_or_else(|e| {
        fail_exit(&format!(
            "failed to bind Wayland upstream socket '{}': {e}",
            upstream_sock.display()
        ))
    });
    let _ = fs::set_permissions(upstream_sock, fs::Permissions::from_mode(0o600));
    let (close_r, close_w) = create_cloexec_pipe();

    let bind_req = build_wl_bind_frame(2, mgr_global, "wp_security_context_manager_v1", 1, 4);
    if let Err(e) = send_wl_blocking_with_fds(&stream, &bind_req, &[]) {
        fail_exit(&format!(
            "failed to bind wp_security_context_manager_v1: {e}"
        ));
    }

    let create_req = build_wl_frame(4, SECCTX_MGR_CREATE_LISTENER, &5u32.to_ne_bytes());
    if let Err(e) = send_wl_blocking_with_fds(
        &stream,
        &create_req,
        &[upstream_listener.as_raw_fd(), close_r.as_raw_fd()],
    ) {
        fail_exit(&format!(
            "failed to create Wayland security-context listener: {e}"
        ));
    }
    drop(upstream_listener);
    drop(close_r);

    let mut tail = Vec::new();
    tail.extend_from_slice(&build_wl_str_frame(5, SECCTX_SET_ENGINE, "flatpak"));
    tail.extend_from_slice(&build_wl_str_frame(5, SECCTX_SET_APP_ID, &cfg.app_id));
    tail.extend_from_slice(&build_wl_str_frame(
        5,
        SECCTX_SET_INSTANCE_ID,
        &format!("nixpak-app-{}", cfg.app_id),
    ));
    tail.extend_from_slice(&build_wl_frame(5, SECCTX_COMMIT, &[]));
    tail.extend_from_slice(&build_wl_frame(5, SECCTX_DESTROY, &[]));
    tail.extend_from_slice(&build_wl_frame(4, SECCTX_MGR_DESTROY, &[]));
    tail.extend_from_slice(&build_wl_frame(1, WL_DISPLAY_SYNC, &6u32.to_ne_bytes()));
    if let Err(e) = send_wl_blocking_with_fds(&stream, &tail, &[]) {
        fail_exit(&format!("failed to commit Wayland security-context: {e}"));
    }

    wait_wl_setup_sync(&stream, 6, 2, &mut sec_mgr_name);
    close_w
}

#[derive(Clone, PartialEq, Eq)]
struct OfferSignature {
    origin: Option<String>,
    mimes: Vec<String>,
}

struct OfferState {
    kind: SelectionKind,
    is_dnd: bool,
    origin_app: Option<String>,
    mimes: Vec<String>,
}

impl OfferState {
    fn signature(&self) -> OfferSignature {
        OfferSignature {
            origin: self.origin_app.clone(),
            mimes: self.mimes.clone(),
        }
    }
}

struct SourceState {
    tag_injected: bool,
}

struct OneOffGrant {
    offer_id: u32,
    expires_at: Instant,
    used_mimes: BTreeSet<String>,
}

impl OneOffGrant {
    fn new(offer_id: u32, timeout_ms: u64) -> Self {
        Self {
            offer_id,
            expires_at: Instant::now() + Duration::from_millis(timeout_ms),
            used_mimes: BTreeSet::new(),
        }
    }

    fn is_expired(&self) -> bool {
        Instant::now() >= self.expires_at
    }
}

struct PortalGrant {
    offer_id: u32,
    expires_at: Instant,
    notified: bool,
}

impl PortalGrant {
    const fn with_deadline(offer_id: u32, expires_at: Instant) -> Self {
        Self {
            offer_id,
            expires_at,
            notified: false,
        }
    }

    fn is_expired(&self) -> bool {
        Instant::now() >= self.expires_at
    }
}

struct AwaitingFocusGrant {
    sig: OfferSignature,
    expires_at: Instant,
    items: Vec<PendingPortalItem>,
}

impl AwaitingFocusGrant {
    fn is_expired(&self) -> bool {
        Instant::now() >= self.expires_at
    }
}

#[derive(Default)]
struct SelectionFilterState {
    active_offer: Option<u32>,
    active_offer_dead: bool,
    combo_held_offer: Option<u32>,
    held_notified_mimes: BTreeSet<String>,
    post_release: Option<OneOffGrant>,
    portal_grant: Option<PortalGrant>,
    awaiting_focus_grant: Option<AwaitingFocusGrant>,
}

impl SelectionFilterState {
    fn clear_unlocks(&mut self) {
        self.combo_held_offer = None;
        self.held_notified_mimes.clear();
        self.post_release = None;
        self.portal_grant = None;
        self.awaiting_focus_grant = None;
    }
}

struct PendingPortalItem {
    conn_id: u64,
    kind: SelectionKind,
    offer_id: u32,
    sig: OfferSignature,
    frame: Vec<u8>,
    mime: String,
    fd: OwnedFd,
}

struct PendingPortalBatch {
    req_id: u64,
    kind: SelectionKind,
    sig: OfferSignature,
    focus_left: bool,
    latest_offers: HashMap<u64, u32>,
    items: Vec<PendingPortalItem>,
}

#[derive(Clone, Copy)]
struct PortalDoneMsg {
    req_id: u64,
    expires_at: Option<Instant>,
}

struct WaylandStreamState {
    stream: UnixStream,
    in_buf: Vec<u8>,
    in_fds: VecDeque<OwnedFd>,
    out_buf: Vec<u8>,
    out_fds: VecDeque<OwnedFd>,
    eof: bool,
}

impl WaylandStreamState {
    fn new(stream: UnixStream) -> Self {
        let _ = stream.set_nonblocking(true);
        Self {
            stream,
            in_buf: Vec::new(),
            in_fds: VecDeque::new(),
            out_buf: Vec::new(),
            out_fds: VecDeque::new(),
            eof: false,
        }
    }

    fn fd(&self) -> RawFd {
        self.stream.as_raw_fd()
    }

    const fn want_events(&self) -> u32 {
        let mut ev = EPOLLRDHUP;
        if !self.eof {
            ev |= EPOLLIN;
        }
        if !self.out_buf.is_empty() {
            ev |= EPOLLOUT;
        }
        ev
    }

    fn queue_msg(&mut self, frame: &[u8], fds: Vec<OwnedFd>) {
        self.out_buf.extend_from_slice(frame);
        self.out_fds.extend(fds);
    }

    fn recv_into_buf(&mut self) -> Result<(), ()> {
        let mut chunk = [0u8; 16384];
        loop {
            let mut iov = LibcIovec {
                iov_base: chunk.as_mut_ptr().cast(),
                iov_len: chunk.len(),
            };
            let mut cmsg_buf = WlCmsgRecvBuffer([0u8; 4096]);
            let mut msg = LibcMsghdr {
                name: std::ptr::null_mut(),
                namelen: 0,
                _pad1: 0,
                iov: &raw mut iov,
                iovlen: 1,
                control: cmsg_buf.0.as_mut_ptr().cast(),
                controllen: cmsg_buf.0.len(),
                flags: 0,
                _pad2: 0,
            };
            let n = unsafe {
                recvmsg(
                    self.stream.as_raw_fd(),
                    &raw mut msg,
                    MSG_DONTWAIT | MSG_CMSG_CLOEXEC,
                )
            };
            if n < 0 {
                let err = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
                if err == EINTR {
                    continue;
                }
                if err == EAGAIN_ERR {
                    return Ok(());
                }
                return Err(());
            }
            if n == 0 {
                self.eof = true;
                return Ok(());
            }
            let recvd = usize::try_from(n).unwrap_or(0);
            self.in_buf.extend_from_slice(&chunk[..recvd]);
            if msg.controllen >= size_of::<LibcCmsghdr>() {
                extract_cmsg_fds(&msg, &mut self.in_fds);
            }
        }
    }

    fn flush_out(&mut self) -> Result<(), ()> {
        while !self.out_buf.is_empty() {
            let byte_len = self.out_buf.len().min(65536);
            let fd_count = self.out_fds.len().min(250);
            let mut fds_raw = Vec::with_capacity(fd_count);
            for fd in self.out_fds.iter().take(fd_count) {
                fds_raw.push(fd.as_raw_fd());
            }
            let mut iov = LibcIovec {
                iov_base: self.out_buf.as_ptr().cast::<c_void>().cast_mut(),
                iov_len: byte_len,
            };
            let mut cmsg_buf = WlCmsgSendBuffer([0u8; 1024]);
            let raw_len = if fds_raw.is_empty() {
                0
            } else {
                size_of::<LibcCmsghdr>() + std::mem::size_of_val(fds_raw.as_slice())
            };
            let control_space = (raw_len + 7) & !7;
            let msg = LibcMsghdr {
                name: std::ptr::null_mut(),
                namelen: 0,
                _pad1: 0,
                iov: &raw mut iov,
                iovlen: 1,
                control: if fds_raw.is_empty() {
                    std::ptr::null_mut()
                } else {
                    cmsg_buf.0.as_mut_ptr().cast()
                },
                controllen: control_space,
                flags: 0,
                _pad2: 0,
            };
            if !fds_raw.is_empty() {
                let cmsghdr_ptr = msg.control.cast::<LibcCmsghdr>();
                unsafe {
                    (*cmsghdr_ptr).len = raw_len;
                    (*cmsghdr_ptr).level = SOL_SOCKET;
                    (*cmsghdr_ptr).type_ = SCM_RIGHTS;
                    let data_ptr = cmsghdr_ptr.add(1).cast::<RawFd>();
                    for (idx, &fd) in fds_raw.iter().enumerate() {
                        *data_ptr.add(idx) = fd;
                    }
                }
            }
            let n = unsafe {
                sendmsg(
                    self.stream.as_raw_fd(),
                    &raw const msg,
                    MSG_DONTWAIT | MSG_NOSIGNAL,
                )
            };
            if n < 0 {
                let err = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
                if err == EINTR {
                    continue;
                }
                if err == EAGAIN_ERR {
                    return Ok(());
                }
                return Err(());
            }
            let sent = usize::try_from(n).unwrap_or(0);
            if sent > 0 {
                self.out_buf.drain(..sent);
                self.out_fds.drain(..fd_count);
            }
        }
        Ok(())
    }
}

fn extract_cmsg_fds(msg: &LibcMsghdr, dest: &mut VecDeque<OwnedFd>) {
    let mut off = 0usize;
    let base = msg.control.cast::<u8>();
    while off + size_of::<LibcCmsghdr>() <= msg.controllen {
        let cmsg = unsafe { std::ptr::read_unaligned(base.add(off).cast::<LibcCmsghdr>()) };
        if cmsg.len < size_of::<LibcCmsghdr>() || off + cmsg.len > msg.controllen {
            break;
        }
        if cmsg.level == SOL_SOCKET && cmsg.type_ == SCM_RIGHTS {
            let count = (cmsg.len - size_of::<LibcCmsghdr>()) / size_of::<RawFd>();
            let fd_base = unsafe { base.add(off + size_of::<LibcCmsghdr>()).cast::<RawFd>() };
            for idx in 0..count {
                let fd = unsafe { std::ptr::read_unaligned(fd_base.add(idx)) };
                if fd >= 0 {
                    dest.push_back(unsafe { OwnedFd::from_raw_fd(fd) });
                }
            }
        }
        let aligned = (cmsg.len + 7) & !7;
        if aligned == 0 {
            break;
        }
        off += aligned;
    }
}

struct WaylandClientConn {
    id: u64,
    client: WaylandStreamState,
    upstream: WaylandStreamState,
    objects: HashMap<u32, u16>,
    offers: HashMap<u32, OfferState>,
    sources: HashMap<u32, SourceState>,
    clipboard: SelectionFilterState,
    primary: SelectionFilterState,
    mods_depressed: u32,
    mod_map: XkbModMap,
    pressed_keys: BTreeSet<u32>,
    pressed_buttons: BTreeSet<u32>,
    combo_active: bool,
}

impl WaylandClientConn {
    fn new(id: u64, client: UnixStream, upstream: UnixStream, display_iface: u16) -> Self {
        let mut objects = HashMap::new();
        objects.insert(1, display_iface);
        Self {
            id,
            client: WaylandStreamState::new(client),
            upstream: WaylandStreamState::new(upstream),
            objects,
            offers: HashMap::new(),
            sources: HashMap::new(),
            clipboard: SelectionFilterState::default(),
            primary: SelectionFilterState::default(),
            mods_depressed: 0,
            mod_map: XkbModMap::default_xkb(),
            pressed_keys: BTreeSet::new(),
            pressed_buttons: BTreeSet::new(),
            combo_active: false,
        }
    }

    const fn selection_mut(&mut self, kind: SelectionKind) -> &mut SelectionFilterState {
        match kind {
            SelectionKind::Clipboard => &mut self.clipboard,
            SelectionKind::Primary => &mut self.primary,
        }
    }

    fn is_combo_matching(&self, combos: &[ComboSpec]) -> bool {
        let lmods = self.mod_map.logical_mods(self.mods_depressed);
        combos.iter().any(|c| {
            c.mods == lmods
                && match c.trigger {
                    ComboTrigger::Key(k) => self.pressed_keys.contains(&k),
                    ComboTrigger::Button(b) => self.pressed_buttons.contains(&b),
                }
        })
    }

    fn recompute_combo_state(&mut self, ctx: &WaylandRuntimeCtx) {
        if !ctx.cfg.enable || !ctx.cfg.self_cfg.enable || !ctx.cfg.self_cfg.key_combo.enable {
            return;
        }
        let now_active = self.is_combo_matching(&ctx.combos);
        if now_active == self.combo_active {
            return;
        }
        self.combo_active = now_active;
        let timeout_ms = ctx.cfg.self_cfg.key_combo.timeout_ms;
        for kind in [SelectionKind::Clipboard, SelectionKind::Primary] {
            let sel = self.selection_mut(kind);
            if now_active {
                if sel.combo_held_offer.is_none()
                    && let Some(active) = sel.active_offer
                {
                    sel.combo_held_offer = Some(active);
                    sel.held_notified_mimes.clear();
                    sel.post_release = None;
                }
            } else if let Some(held) = sel.combo_held_offer.take() {
                sel.held_notified_mimes.clear();
                if sel.active_offer == Some(held) {
                    sel.post_release = Some(OneOffGrant::new(held, timeout_ms));
                }
            }
        }
    }
}

struct WaylandRuntimeCtx {
    app_id: String,
    origin_mime: String,
    verbose: bool,
    cfg: ClipboardFilterConfig,
    combos: Vec<ComboSpec>,
    proto: WaylandProtoTable,
    gdbus_bin: PathBuf,
    notify_tx: Option<mpsc::Sender<ClipboardNotifyJob>>,
    portal_done_tx: mpsc::Sender<PortalDoneMsg>,
    portal_done_efd: OwnedFd,
    next_portal_req: u64,
    active_portal: Option<PendingPortalBatch>,
    queued_portals: VecDeque<PendingPortalItem>,
}

impl WaylandRuntimeCtx {
    fn emit_notify(
        &self,
        kind: SelectionKind,
        category: ClipboardNotifyCategory,
        origin: Option<String>,
    ) {
        if !self.cfg.notify.enable {
            return;
        }
        let enabled = match category {
            ClipboardNotifyCategory::SelfRead => self.cfg.notify.has_cat(CLIP_NOTIFY_SELF),
            ClipboardNotifyCategory::KeyCombo => self.cfg.notify.has_cat(CLIP_NOTIFY_KEY_COMBO),
            ClipboardNotifyCategory::Portal => self.cfg.notify.has_cat(CLIP_NOTIFY_PORTAL),
            ClipboardNotifyCategory::External => self.cfg.notify.has_cat(CLIP_NOTIFY_EXTERNAL),
            ClipboardNotifyCategory::Blocked => self.cfg.notify.has_cat(CLIP_NOTIFY_BLOCKED),
        };
        if !enabled {
            return;
        }
        if let Some(ref tx) = self.notify_tx {
            let source = origin.unwrap_or_else(|| "external".into());
            let _ = tx.send(ClipboardNotifyJob {
                key: ClipboardNotifyKey {
                    kind,
                    category,
                    source,
                },
                app_id: self.app_id.clone(),
                settings: self.cfg.notify.settings.clone(),
            });
        }
    }

    fn spawn_portal_batch(&mut self, item: PendingPortalItem) {
        self.next_portal_req += 1;
        let req_id = self.next_portal_req;
        let kind = item.kind;
        let sig = item.sig.clone();
        let mut latest_offers = HashMap::new();
        latest_offers.insert(item.conn_id, item.offer_id);
        if self.verbose {
            safe_eprintln!(
                "[sb-run:wl] portal_spawn req={req_id} conn={} kind={kind:?} offer={:#x} mime={}",
                item.conn_id,
                item.offer_id,
                item.mime
            );
        }
        self.active_portal = Some(PendingPortalBatch {
            req_id,
            kind,
            sig,
            focus_left: false,
            latest_offers,
            items: vec![item],
        });

        let tx = self.portal_done_tx.clone();
        let efd = self.portal_done_efd.as_raw_fd();
        let gdbus = self.gdbus_bin.clone();
        let app_id = self.app_id.clone();
        let verbose = self.verbose;
        let kind_label = match kind {
            SelectionKind::Clipboard => "clipboard",
            SelectionKind::Primary => "primary selection",
        };
        let timeout_ms = self.cfg.self_cfg.portal.timeout_ms;
        thread::spawn(move || {
            let allowed = run_clipboard_access_dialog(&gdbus, &app_id, req_id, kind_label, verbose);
            let expires_at = allowed.then(|| Instant::now() + Duration::from_millis(timeout_ms));
            let _ = tx.send(PortalDoneMsg { req_id, expires_at });
            let val = 1u64.to_ne_bytes();
            let _ = unsafe { write(efd, val.as_ptr().cast(), val.len()) };
        });
    }

    fn enqueue_portal_request(&mut self, item: PendingPortalItem) {
        if let Some(ref mut batch) = self.active_portal {
            if batch.kind == item.kind && batch.sig == item.sig {
                if self.verbose {
                    safe_eprintln!(
                        "[sb-run:wl] portal_coalesce req={} conn={} offer={:#x} mime={}",
                        batch.req_id,
                        item.conn_id,
                        item.offer_id,
                        item.mime
                    );
                }
                batch
                    .latest_offers
                    .entry(item.conn_id)
                    .or_insert(item.offer_id);
                batch.items.push(item);
            } else {
                if self.verbose {
                    safe_eprintln!(
                        "[sb-run:wl] portal_queue conn={} kind={:?} offer={:#x} mime={}",
                        item.conn_id,
                        item.kind,
                        item.offer_id,
                        item.mime
                    );
                }
                self.queued_portals.push_back(item);
            }
            return;
        }
        self.spawn_portal_batch(item);
    }
}

fn run_clipboard_access_dialog(
    gdbus_bin: &Path,
    app_id: &str,
    req_id: u64,
    kind_label: &str,
    verbose: bool,
) -> bool {
    let handle_path = format!("/org/freedesktop/portal/desktop/request/sb_clip/r{req_id}");
    let title = format!("Allow {app_id} to Read {kind_label}?");
    let subtitle = format!("{app_id} wants to paste external {kind_label} data.");
    let detail = "This permission applies to the current selection until it changes or expires.";
    let opts =
        "{'icon': <'edit-paste-symbolic'>, 'grant_label': <'Allow'>, 'deny_label': <'Deny'>}";
    let mut cmd = Command::new(gdbus_bin);
    cmd.args([
        "call",
        "--session",
        "--dest",
        "org.freedesktop.impl.portal.desktop.gtk",
        "--object-path",
        "/org/freedesktop/portal/desktop",
        "--method",
        "org.freedesktop.impl.portal.Access.AccessDialog",
        &handle_path,
        app_id,
        "",
        &title,
        &subtitle,
        detail,
        opts,
    ]);
    unsafe {
        cmd.pre_exec(|| {
            restore_child_signals_pre_exec();
            Ok(())
        });
    }
    let Ok(out) = cmd.output() else {
        if verbose {
            safe_eprintln!("[sb-run:wl] gdbus req={req_id} failed to spawn");
        }
        return false;
    };
    let stdout = String::from_utf8_lossy(&out.stdout);
    if verbose {
        let stderr = String::from_utf8_lossy(&out.stderr);
        safe_eprintln!(
            "[sb-run:wl] gdbus req={req_id} status={} stdout={:?} stderr={:?}",
            out.status,
            stdout.trim(),
            stderr.trim()
        );
    }
    out.status.success() && stdout.trim_start().starts_with("(uint32 0,")
}

fn run_clipboard_notify_worker(notify_bin: &Path, rx: &mpsc::Receiver<ClipboardNotifyJob>) {
    let mut counts: HashMap<ClipboardNotifyKey, (Option<u32>, u64)> = HashMap::new();
    while let Ok(job) = rx.recv() {
        let entry = counts.entry(job.key.clone()).or_insert((None, 0));
        entry.1 += 1;
        let count = entry.1;
        let noun = match job.key.kind {
            SelectionKind::Clipboard => "Clipboard",
            SelectionKind::Primary => "Primary selection",
        };
        let summary = format!("{noun} {} ({})", job.key.category.outcome_str(), job.app_id);
        let body = format!(
            "source={} via={} count={count}",
            job.key.source,
            job.key.category.as_str()
        );
        entry.0 = send_desktop_notification(notify_bin, &job.settings, &summary, &body, entry.0);
    }
}

fn is_pipe_peer_closed(fd: RawFd) -> bool {
    let mut pfd = PollFd {
        fd,
        events: 0,
        revents: 0,
    };
    let r = unsafe { poll(&raw mut pfd, 1, 0) };
    r > 0 && (pfd.revents & 0x0018) != 0
}

fn dispatch_grant_items(
    conn: &mut WaylandClientConn,
    ctx: &WaylandRuntimeCtx,
    kind: SelectionKind,
    live_offer_id: u32,
    origin: Option<String>,
    items: Vec<PendingPortalItem>,
    expires_at: Instant,
) {
    let mut grant = PortalGrant::with_deadline(live_offer_id, expires_at);
    if grant.is_expired() {
        drop(items);
        ctx.emit_notify(kind, ClipboardNotifyCategory::Blocked, origin);
        return;
    }
    let mut forwarded_any = false;
    for mut item in items {
        let closed = is_pipe_peer_closed(item.fd.as_raw_fd());
        if ctx.verbose {
            safe_eprintln!(
                "[sb-run:wl] dispatch_grant conn={} kind={kind:?} offer={live_offer_id:#x} mime={} peer_closed={closed}",
                conn.id,
                item.mime
            );
        }
        if closed {
            continue;
        }
        item.frame[0..4].copy_from_slice(&live_offer_id.to_ne_bytes());
        conn.upstream.queue_msg(&item.frame, vec![item.fd]);
        forwarded_any = true;
    }
    if forwarded_any {
        grant.notified = true;
        ctx.emit_notify(kind, ClipboardNotifyCategory::Portal, origin);
    }
    conn.selection_mut(kind).portal_grant = Some(grant);
}

fn handle_selection_change(
    conn: &mut WaylandClientConn,
    ctx: &mut WaylandRuntimeCtx,
    kind: SelectionKind,
    new_offer: Option<u32>,
) {
    let new_sig = new_offer.and_then(|id| conn.offers.get(&id).map(OfferState::signature));
    if ctx.verbose {
        safe_eprintln!(
            "[sb-run:wl] sel_change conn={} kind={kind:?} new_offer={new_offer:?} mimes={:?}",
            conn.id,
            new_sig.as_ref().map(|s| &s.mimes)
        );
    }

    if let Some(ref mut batch) = ctx.active_portal
        && batch.kind == kind
    {
        if let Some(new_id) = new_offer
            && batch.focus_left
            && new_sig.as_ref() == Some(&batch.sig)
        {
            if ctx.verbose {
                safe_eprintln!(
                    "[sb-run:wl] sel_promote req={} conn={} new_offer={new_id:#x}",
                    batch.req_id,
                    conn.id
                );
            }
            batch.latest_offers.insert(conn.id, new_id);
            let sel = conn.selection_mut(kind);
            sel.clear_unlocks();
            sel.active_offer = Some(new_id);
            sel.active_offer_dead = false;
            return;
        }
        if batch.latest_offers.contains_key(&conn.id) {
            ctx.active_portal = None;
        }
    }

    let awaiting = conn.selection_mut(kind).awaiting_focus_grant.take();
    if let Some(aw) = awaiting
        && !aw.is_expired()
        && let Some(new_id) = new_offer
        && new_sig.as_ref() == Some(&aw.sig)
    {
        let origin = aw.sig.origin.clone();
        let sel = conn.selection_mut(kind);
        sel.clear_unlocks();
        sel.active_offer = Some(new_id);
        sel.active_offer_dead = false;
        dispatch_grant_items(conn, ctx, kind, new_id, origin, aw.items, aw.expires_at);
        return;
    }

    let sel = conn.selection_mut(kind);
    if sel.active_offer != new_offer {
        sel.clear_unlocks();
        sel.active_offer = new_offer;
        sel.active_offer_dead = false;
    }
    ctx.queued_portals
        .retain(|it| it.conn_id != conn.id || it.kind != kind || Some(it.offer_id) == new_offer);
}

fn try_grant_once(grant_slot: &mut Option<OneOffGrant>, offer_id: u32, mime: &str) -> Option<bool> {
    let grant = grant_slot.as_mut()?;
    if grant.offer_id != offer_id || grant.is_expired() || grant.used_mimes.contains(mime) {
        *grant_slot = None;
        return None;
    }
    let first = grant.used_mimes.is_empty();
    grant.used_mimes.insert(mime.to_string());
    Some(first)
}

fn authorize_receive(
    conn: &mut WaylandClientConn,
    ctx: &mut WaylandRuntimeCtx,
    offer_id: u32,
    frame: Vec<u8>,
    fd: OwnedFd,
) {
    let offer_info = conn.offers.get(&offer_id);
    if !ctx.cfg.enable || offer_info.is_none_or(|o| o.is_dnd) {
        conn.upstream.queue_msg(&frame, vec![fd]);
        return;
    }
    let Some(info) = offer_info else {
        return;
    };
    let kind = info.kind;
    let sig = info.signature();
    let origin = info.origin_app.clone();
    let mime = read_wl_str(&frame, 8).map_or_else(String::new, |(s, _)| s);
    if ctx.verbose {
        let cid = conn.id;
        let sel = conn.selection_mut(kind);
        safe_eprintln!(
            "[sb-run:wl] receive conn={cid} kind={kind:?} offer={offer_id:#x} mime={mime} origin={origin:?} active={:?} dead={}",
            sel.active_offer,
            sel.active_offer_dead
        );
    }

    if origin.as_deref() == Some(ctx.app_id.as_str()) && ctx.cfg.self_cfg.enable {
        conn.upstream.queue_msg(&frame, vec![fd]);
        ctx.emit_notify(kind, ClipboardNotifyCategory::SelfRead, origin);
        return;
    }
    if !ctx.cfg.self_cfg.enable {
        conn.upstream.queue_msg(&frame, vec![fd]);
        ctx.emit_notify(kind, ClipboardNotifyCategory::External, origin);
        return;
    }

    let sel = conn.selection_mut(kind);
    if ctx.cfg.self_cfg.key_combo.enable {
        if sel.combo_held_offer == Some(offer_id) {
            let was_empty = sel.held_notified_mimes.is_empty();
            let inserted = sel.held_notified_mimes.insert(mime.clone());
            let first = was_empty || !inserted;
            if !inserted {
                sel.held_notified_mimes.clear();
                sel.held_notified_mimes.insert(mime);
            }
            conn.upstream.queue_msg(&frame, vec![fd]);
            if first {
                ctx.emit_notify(kind, ClipboardNotifyCategory::KeyCombo, origin);
            }
            return;
        }
        if let Some(first) = try_grant_once(&mut sel.post_release, offer_id, &mime) {
            conn.upstream.queue_msg(&frame, vec![fd]);
            if first {
                ctx.emit_notify(kind, ClipboardNotifyCategory::KeyCombo, origin);
            }
            return;
        }
    }

    if ctx.cfg.self_cfg.portal.enable {
        if let Some(ref mut grant) = sel.portal_grant {
            if grant.offer_id == offer_id && !grant.is_expired() {
                let first = !grant.notified;
                grant.notified = true;
                if ctx.verbose {
                    safe_eprintln!(
                        "[sb-run:wl] allow_portal_grant conn={} offer={offer_id:#x} mime={mime}",
                        conn.id
                    );
                }
                conn.upstream.queue_msg(&frame, vec![fd]);
                if first {
                    ctx.emit_notify(kind, ClipboardNotifyCategory::Portal, origin);
                }
                return;
            }
            sel.portal_grant = None;
        }
        if sel.active_offer == Some(offer_id) {
            ctx.enqueue_portal_request(PendingPortalItem {
                conn_id: conn.id,
                kind,
                offer_id,
                sig,
                frame,
                mime,
                fd,
            });
            return;
        }
        drop(fd);
        ctx.emit_notify(kind, ClipboardNotifyCategory::Blocked, origin);
        return;
    }

    drop(fd);
    ctx.emit_notify(kind, ClipboardNotifyCategory::Blocked, origin);
}

fn process_c2s_frame(
    conn: &mut WaylandClientConn,
    ctx: &mut WaylandRuntimeCtx,
    frame: Vec<u8>,
    mut fds: Vec<OwnedFd>,
) {
    let Some(obj_id) = read_wl_u32(&frame, 0) else {
        return;
    };
    let Some(word1) = read_wl_u32(&frame, 4) else {
        return;
    };
    let opcode = u16::try_from(word1 & 0xFFFF).unwrap_or(0);
    let iface_id = conn.objects.get(&obj_id).copied();

    if let Some(iid) = iface_id
        && let Some(sig) = ctx.proto.msg_sig(iid, false, opcode)
    {
        if let Some((new_id, new_iface)) = ctx.proto.extract_created_id(&frame, sig) {
            conn.objects.insert(new_id, new_iface);
            if Some(new_iface) == ctx.proto.known.wl_data_source
                || Some(new_iface) == ctx.proto.known.primary_src
            {
                conn.sources.insert(
                    new_id,
                    SourceState {
                        tag_injected: false,
                    },
                );
            }
        }
        if sig.is_destructor && obj_id >= 0xFF00_0000 {
            conn.objects.remove(&obj_id);
            conn.offers.remove(&obj_id);
            if conn.clipboard.active_offer == Some(obj_id) {
                handle_selection_change(conn, ctx, SelectionKind::Clipboard, None);
            }
            if conn.primary.active_offer == Some(obj_id) {
                handle_selection_change(conn, ctx, SelectionKind::Primary, None);
            }
        }
    }

    let k = &ctx.proto.known;
    if iface_id == k.wl_data_source && opcode == WL_DATA_SOURCE_OFFER
        || iface_id == k.primary_src && opcode == ZWP_PRIMARY_SOURCE_OFFER
    {
        if let Some((mime, _)) = read_wl_str(&frame, 8)
            && mime.starts_with(SB_ORIGIN_PREFIX)
        {
            return;
        }
    } else if (iface_id == k.wl_data_device && opcode == WL_DATA_DEVICE_SET_SELECTION)
        || (iface_id == k.primary_dev && opcode == ZWP_PRIMARY_DEVICE_SET_SELECTION)
    {
        if let Some(src_id) = read_wl_u32(&frame, 8)
            && src_id != 0
            && let Some(src) = conn.sources.get_mut(&src_id)
            && !src.tag_injected
        {
            let offer_op = if iface_id == k.wl_data_device {
                WL_DATA_SOURCE_OFFER
            } else {
                ZWP_PRIMARY_SOURCE_OFFER
            };
            let tag_frame = build_wl_str_frame(src_id, offer_op, &ctx.origin_mime);
            conn.upstream.queue_msg(&tag_frame, Vec::new());
            src.tag_injected = true;
        }
    } else if ((iface_id == k.wl_data_offer && opcode == WL_DATA_OFFER_RECEIVE)
        || (iface_id == k.primary_offer && opcode == ZWP_PRIMARY_OFFER_RECEIVE))
        && let Some(fd) = fds.pop()
    {
        authorize_receive(conn, ctx, obj_id, frame, fd);
        return;
    }

    conn.upstream.queue_msg(&frame, fds);
}

fn process_s2c_frame(
    conn: &mut WaylandClientConn,
    ctx: &mut WaylandRuntimeCtx,
    frame: &[u8],
    mut fds: Vec<OwnedFd>,
) {
    let Some(obj_id) = read_wl_u32(frame, 0) else {
        return;
    };
    let Some(word1) = read_wl_u32(frame, 4) else {
        return;
    };
    let opcode = u16::try_from(word1 & 0xFFFF).unwrap_or(0);
    let iface_id = conn.objects.get(&obj_id).copied();

    if let Some(iid) = iface_id
        && let Some(sig) = ctx.proto.msg_sig(iid, true, opcode)
        && let Some((new_id, new_iface)) = ctx.proto.extract_created_id(frame, sig)
    {
        conn.objects.insert(new_id, new_iface);
        if Some(new_iface) == ctx.proto.known.wl_data_offer {
            conn.offers.insert(
                new_id,
                OfferState {
                    kind: SelectionKind::Clipboard,
                    is_dnd: false,
                    origin_app: None,
                    mimes: Vec::new(),
                },
            );
        } else if Some(new_iface) == ctx.proto.known.primary_offer {
            conn.offers.insert(
                new_id,
                OfferState {
                    kind: SelectionKind::Primary,
                    is_dnd: false,
                    origin_app: None,
                    mimes: Vec::new(),
                },
            );
        }
    }
    if let Some(iid) = iface_id
        && let Some(sig) = ctx.proto.msg_sig(iid, true, opcode)
        && sig.is_destructor
        && obj_id >= 0xFF00_0000
    {
        conn.objects.remove(&obj_id);
    }

    let k = &ctx.proto.known;
    if iface_id == k.wl_display && opcode == WL_DISPLAY_EV_DELETE_ID {
        if let Some(del_id) = read_wl_u32(frame, 8) {
            conn.objects.remove(&del_id);
            conn.sources.remove(&del_id);
        }
    } else if (iface_id == k.wl_data_offer && opcode == WL_DATA_OFFER_EV_OFFER)
        || (iface_id == k.primary_offer && opcode == ZWP_PRIMARY_OFFER_EV_OFFER)
    {
        if let Some((mime, _)) = read_wl_str(frame, 8) {
            if let Some(origin) = mime.strip_prefix(SB_ORIGIN_PREFIX) {
                if let Some(offer) = conn.offers.get_mut(&obj_id) {
                    offer.origin_app = Some(origin.to_string());
                }
                return;
            }
            if let Some(offer) = conn.offers.get_mut(&obj_id) {
                offer.mimes.push(mime);
            }
        }
    } else if iface_id == k.wl_data_device && opcode == WL_DATA_DEVICE_EV_ENTER {
        if let Some(offer_id) = read_wl_u32(frame, 24)
            && offer_id != 0
            && let Some(offer) = conn.offers.get_mut(&offer_id)
        {
            offer.is_dnd = true;
        }
    } else if iface_id == k.wl_data_device && opcode == WL_DATA_DEVICE_EV_SELECTION {
        let offer_id = read_wl_u32(frame, 8).filter(|&id| id != 0);
        handle_selection_change(conn, ctx, SelectionKind::Clipboard, offer_id);
    } else if iface_id == k.primary_dev && opcode == ZWP_PRIMARY_DEVICE_EV_SELECTION {
        let offer_id = read_wl_u32(frame, 8).filter(|&id| id != 0);
        handle_selection_change(conn, ctx, SelectionKind::Primary, offer_id);
    } else if ((iface_id == k.wl_data_source && opcode == WL_DATA_SOURCE_EV_SEND)
        || (iface_id == k.primary_src && opcode == ZWP_PRIMARY_SOURCE_EV_SEND))
        && let Some((mime, _)) = read_wl_str(frame, 8)
        && mime.starts_with(SB_ORIGIN_PREFIX)
    {
        if let Some(fd) = fds.pop() {
            let mut f = unsafe { fs::File::from_raw_fd(fd.into_raw_fd()) };
            let _ = f.write_all(ctx.app_id.as_bytes());
        }
        return;
    } else if iface_id == k.wl_keyboard {
        handle_keyboard_event(
            conn,
            ctx,
            opcode,
            frame,
            fds.first().map(AsRawFd::as_raw_fd),
        );
    } else if iface_id == k.wl_pointer {
        handle_pointer_event(conn, ctx, opcode, frame);
    }

    conn.client.queue_msg(frame, fds);
}

fn handle_keyboard_event(
    conn: &mut WaylandClientConn,
    ctx: &mut WaylandRuntimeCtx,
    opcode: u16,
    frame: &[u8],
    fd: Option<RawFd>,
) {
    match opcode {
        WL_KEYBOARD_EV_KEYMAP => {
            if let (Some(fmt), Some(size), Some(raw_fd)) =
                (read_wl_u32(frame, 8), read_wl_u32(frame, 12), fd)
                && fmt == 1
            {
                conn.mod_map.update_from_keymap_fd(raw_fd, size);
            }
        }
        WL_KEYBOARD_EV_ENTER => {
            if ctx.verbose {
                safe_eprintln!("[sb-run:wl] kb_enter conn={}", conn.id);
            }
        }
        WL_KEYBOARD_EV_LEAVE => {
            if ctx.verbose {
                safe_eprintln!("[sb-run:wl] kb_leave conn={}", conn.id);
            }
            conn.pressed_keys.clear();
            conn.mods_depressed = 0;
            conn.recompute_combo_state(ctx);
            conn.clipboard.active_offer_dead = true;
            if let Some(ref mut batch) = ctx.active_portal
                && batch.kind == SelectionKind::Clipboard
            {
                batch.focus_left = true;
            }
        }
        WL_KEYBOARD_EV_KEY => {
            if let (Some(key), Some(state)) = (read_wl_u32(frame, 16), read_wl_u32(frame, 20)) {
                if state != 0 {
                    conn.pressed_keys.insert(key);
                } else {
                    conn.pressed_keys.remove(&key);
                }
                conn.recompute_combo_state(ctx);
            }
        }
        WL_KEYBOARD_EV_MODIFIERS => {
            if let Some(depressed) = read_wl_u32(frame, 12) {
                conn.mods_depressed = depressed;
                conn.recompute_combo_state(ctx);
            }
        }
        _ => {}
    }
}

fn handle_pointer_event(
    conn: &mut WaylandClientConn,
    ctx: &mut WaylandRuntimeCtx,
    opcode: u16,
    frame: &[u8],
) {
    match opcode {
        WL_POINTER_EV_ENTER => {
            if ctx.verbose {
                safe_eprintln!("[sb-run:wl] ptr_enter conn={}", conn.id);
            }
        }
        WL_POINTER_EV_LEAVE => {
            if ctx.verbose {
                safe_eprintln!("[sb-run:wl] ptr_leave conn={}", conn.id);
            }
            conn.pressed_buttons.clear();
            conn.recompute_combo_state(ctx);
            conn.primary.active_offer_dead = true;
            if let Some(ref mut batch) = ctx.active_portal
                && batch.kind == SelectionKind::Primary
            {
                batch.focus_left = true;
            }
        }
        WL_POINTER_EV_BUTTON => {
            if let (Some(button), Some(state)) = (read_wl_u32(frame, 16), read_wl_u32(frame, 20)) {
                if state != 0 {
                    conn.pressed_buttons.insert(button);
                } else {
                    conn.pressed_buttons.remove(&button);
                }
                conn.recompute_combo_state(ctx);
            }
        }
        _ => {}
    }
}

fn drain_direction(
    conn: &mut WaylandClientConn,
    ctx: &mut WaylandRuntimeCtx,
    c2s: bool,
) -> Result<(), ()> {
    loop {
        let (buf, fds) = if c2s {
            (&conn.client.in_buf, &conn.client.in_fds)
        } else {
            (&conn.upstream.in_buf, &conn.upstream.in_fds)
        };
        if buf.len() < 8 {
            return Ok(());
        }
        let Some(obj_id) = read_wl_u32(buf, 0) else {
            return Err(());
        };
        let Some(word1) = read_wl_u32(buf, 4) else {
            return Err(());
        };
        let size = usize::try_from(word1 >> 16).unwrap_or(0);
        let opcode = u16::try_from(word1 & 0xFFFF).unwrap_or(0);
        if size < 8 || !size.is_multiple_of(4) {
            return Err(());
        }
        if buf.len() < size {
            return Ok(());
        }
        let fd_need = conn
            .objects
            .get(&obj_id)
            .and_then(|&iid| ctx.proto.msg_sig(iid, !c2s, opcode))
            .map_or(0, |s| s.fd_count);
        if fds.len() < fd_need {
            return Ok(());
        }

        let (frame, popped_fds) = if c2s {
            let frame: Vec<u8> = conn.client.in_buf.drain(..size).collect();
            let popped: Vec<OwnedFd> = conn.client.in_fds.drain(..fd_need).collect();
            (frame, popped)
        } else {
            let frame: Vec<u8> = conn.upstream.in_buf.drain(..size).collect();
            let popped: Vec<OwnedFd> = conn.upstream.in_fds.drain(..fd_need).collect();
            (frame, popped)
        };

        if c2s {
            process_c2s_frame(conn, ctx, frame, popped_fds);
        } else {
            process_s2c_frame(conn, ctx, &frame, popped_fds);
        }
    }
}

fn apply_portal_approval(
    batch: PendingPortalBatch,
    expires_at: Instant,
    conns: &mut HashMap<u64, WaylandClientConn>,
    ctx: &WaylandRuntimeCtx,
    epoll: &Epoll,
) {
    let mut by_conn: HashMap<u64, Vec<PendingPortalItem>> = HashMap::new();
    for item in batch.items {
        by_conn.entry(item.conn_id).or_default().push(item);
    }
    let kind = batch.kind;
    for (cid, items) in by_conn {
        let Some(conn) = conns.get_mut(&cid) else {
            continue;
        };
        let orig_offer = items.first().map_or(0, |it| it.offer_id);
        let target_offer = batch.latest_offers.get(&cid).copied();
        let sel = conn.selection_mut(kind);
        let is_live_now = match target_offer {
            Some(live_id)
                if sel.active_offer == Some(live_id)
                    && !sel.active_offer_dead
                    && (live_id != orig_offer || !batch.focus_left) =>
            {
                Some(live_id)
            }
            _ => None,
        };
        if let Some(live_id) = is_live_now {
            dispatch_grant_items(
                conn,
                ctx,
                kind,
                live_id,
                batch.sig.origin.clone(),
                items,
                expires_at,
            );
            let _ = conn.upstream.flush_out();
            epoll.set_events(conn.upstream.fd(), conn.upstream.want_events());
        } else if batch.focus_left
            && let Some(t_id) = target_offer
            && sel.active_offer == Some(t_id)
        {
            if ctx.verbose {
                safe_eprintln!(
                    "[sb-run:wl] portal_await_focus conn={cid} kind={kind:?} target_offer={t_id:#x} dead={}",
                    sel.active_offer_dead
                );
            }
            sel.awaiting_focus_grant = Some(AwaitingFocusGrant {
                sig: batch.sig.clone(),
                expires_at,
                items,
            });
        } else {
            if ctx.verbose {
                safe_eprintln!(
                    "[sb-run:wl] portal_reject_stale conn={cid} kind={kind:?} target={target_offer:?} active={:?}",
                    sel.active_offer
                );
            }
            drop(items);
            ctx.emit_notify(
                kind,
                ClipboardNotifyCategory::Blocked,
                batch.sig.origin.clone(),
            );
        }
    }
}

fn handle_portal_done(
    msg: PortalDoneMsg,
    conns: &mut HashMap<u64, WaylandClientConn>,
    ctx: &mut WaylandRuntimeCtx,
    epoll: &Epoll,
) {
    let Some(batch) = ctx.active_portal.as_ref() else {
        return;
    };
    if batch.req_id != msg.req_id {
        return;
    }
    let Some(batch) = ctx.active_portal.take() else {
        return;
    };
    if ctx.verbose {
        safe_eprintln!(
            "[sb-run:wl] portal_done req={} allowed={} focus_left={} latest={:?} items={}",
            msg.req_id,
            msg.expires_at.is_some(),
            batch.focus_left,
            batch.latest_offers,
            batch.items.len()
        );
    }

    if let Some(expires_at) = msg.expires_at
        && Instant::now() < expires_at
    {
        apply_portal_approval(batch, expires_at, conns, ctx, epoll);
    } else {
        drop(batch.items);
        ctx.emit_notify(
            batch.kind,
            ClipboardNotifyCategory::Blocked,
            batch.sig.origin,
        );
    }

    while let Some(next_item) = ctx.queued_portals.pop_front() {
        let Some(conn) = conns.get_mut(&next_item.conn_id) else {
            continue;
        };
        if conn.selection_mut(next_item.kind).active_offer != Some(next_item.offer_id) {
            continue;
        }
        authorize_receive(conn, ctx, next_item.offer_id, next_item.frame, next_item.fd);
        let _ = conn.upstream.flush_out();
        epoll.set_events(conn.upstream.fd(), conn.upstream.want_events());
        if ctx.active_portal.is_some() {
            break;
        }
    }
}

fn close_wayland_conn(
    conn_id: u64,
    conns: &mut HashMap<u64, WaylandClientConn>,
    fd_map: &mut HashMap<i32, u64>,
    ctx: &mut WaylandRuntimeCtx,
    epoll: &Epoll,
) {
    if let Some(conn) = conns.remove(&conn_id) {
        if ctx.verbose {
            safe_eprintln!("[sb-run:wl] conn_close id={conn_id}");
        }
        let cfd = conn.client.fd();
        let ufd = conn.upstream.fd();
        fd_map.remove(&cfd);
        fd_map.remove(&ufd);
        epoll_del_only(epoll.0, cfd);
        epoll_del_only(epoll.0, ufd);
        drop(conn);
    }
    if let Some(ref mut batch) = ctx.active_portal {
        batch.items.retain(|it| it.conn_id != conn_id);
        batch.latest_offers.remove(&conn_id);
    }
    ctx.queued_portals.retain(|it| it.conn_id != conn_id);
}

struct WaylandProxyHandle {
    stop_efd: OwnedFd,
    thread: Option<JoinHandle<()>>,
}

impl WaylandProxyHandle {
    fn shutdown(&mut self) {
        if let Some(h) = self.thread.take() {
            let val = 1u64.to_ne_bytes();
            let _ = unsafe { write(self.stop_efd.as_raw_fd(), val.as_ptr().cast(), val.len()) };
            let _ = h.join();
        }
    }
}

impl Drop for WaylandProxyHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct ProxyLoopState<'a> {
    proxy_listener: &'a UnixListener,
    upstream_sock: &'a Path,
    epoll: &'a Epoll,
    ctx: &'a mut WaylandRuntimeCtx,
    portal_done_rx: &'a mpsc::Receiver<PortalDoneMsg>,
    conns: HashMap<u64, WaylandClientConn>,
    fd_to_conn: HashMap<i32, u64>,
    next_conn_id: u64,
    display_iface: u16,
}

fn handle_wayland_conn_io(st: &mut ProxyLoopState<'_>, fd: i32, ev_mask: u32) {
    let Some(&cid) = st.fd_to_conn.get(&fd) else {
        return;
    };
    let mut drop_conn = false;
    if let Some(conn) = st.conns.get_mut(&cid) {
        let is_client = fd == conn.client.fd();
        if (ev_mask & EPOLLIN) != 0 {
            let res = if is_client {
                conn.client.recv_into_buf()
            } else {
                conn.upstream.recv_into_buf()
            };
            if res.is_err() || drain_direction(conn, st.ctx, is_client).is_err() {
                drop_conn = true;
            }
        }
        if !drop_conn && (conn.client.flush_out().is_err() || conn.upstream.flush_out().is_err()) {
            drop_conn = true;
        }
        if !drop_conn {
            let c_dead = conn.client.eof
                && conn.client.in_buf.is_empty()
                && conn.upstream.out_buf.is_empty();
            let u_dead = conn.upstream.eof
                && conn.upstream.in_buf.is_empty()
                && conn.client.out_buf.is_empty();
            if c_dead || u_dead || (ev_mask & EPOLLERR) != 0 {
                drop_conn = true;
            } else {
                st.epoll
                    .set_events(conn.client.fd(), conn.client.want_events());
                st.epoll
                    .set_events(conn.upstream.fd(), conn.upstream.want_events());
            }
        }
    }
    if drop_conn {
        close_wayland_conn(cid, &mut st.conns, &mut st.fd_to_conn, st.ctx, st.epoll);
    }
}

fn run_wayland_proxy_loop(
    proxy_listener: &UnixListener,
    upstream_sock: &Path,
    stop_efd: OwnedFd,
    close_w: OwnedFd,
    mut ctx: WaylandRuntimeCtx,
    portal_done_rx: &mpsc::Receiver<PortalDoneMsg>,
) {
    let Some(epoll) = Epoll::new() else {
        return;
    };
    let listen_fd = proxy_listener.as_raw_fd();
    let stop_raw = stop_efd.as_raw_fd();
    let portal_raw = ctx.portal_done_efd.as_raw_fd();
    epoll.add(listen_fd);
    epoll.add(stop_raw);
    epoll.add(portal_raw);

    let display_iface = ctx
        .proto
        .known
        .wl_display
        .unwrap_or_else(|| fail_exit("missing wl_display in wayland-protocols.json"));
    let mut st = ProxyLoopState {
        proxy_listener,
        upstream_sock,
        epoll: &epoll,
        ctx: &mut ctx,
        portal_done_rx,
        conns: HashMap::new(),
        fd_to_conn: HashMap::new(),
        next_conn_id: 1,
        display_iface,
    };
    let mut events = [EpollEvent { events: 0, data: 0 }; 64];
    let mut stopping = false;
    while !stopping {
        let n = match epoll.wait(&mut events, -1) {
            Ok(n) => n,
            Err(4) => continue,
            Err(_) => break,
        };
        for ev in &events[..n] {
            let Ok(fd) = i32::try_from(ev.data) else {
                continue;
            };
            if fd == stop_raw {
                stopping = true;
                break;
            }
            if fd == portal_raw {
                let mut ebuf = [0u8; 8];
                let _ = unsafe { read(portal_raw, ebuf.as_mut_ptr().cast(), 8) };
                while let Ok(msg) = st.portal_done_rx.try_recv() {
                    handle_portal_done(msg, &mut st.conns, st.ctx, st.epoll);
                }
            } else if fd == listen_fd {
                while let Ok((cs, _)) = st.proxy_listener.accept() {
                    if let Ok(us) = UnixStream::connect(st.upstream_sock) {
                        let cid = st.next_conn_id;
                        st.next_conn_id += 1;
                        if st.ctx.verbose {
                            safe_eprintln!("[sb-run:wl] conn_open id={cid}");
                        }
                        let conn = WaylandClientConn::new(cid, cs, us, st.display_iface);
                        let cfd = conn.client.fd();
                        let ufd = conn.upstream.fd();
                        st.fd_to_conn.insert(cfd, cid);
                        st.fd_to_conn.insert(ufd, cid);
                        st.epoll.add_events(cfd, conn.client.want_events());
                        st.epoll.add_events(ufd, conn.upstream.want_events());
                        st.conns.insert(cid, conn);
                    }
                }
            } else {
                handle_wayland_conn_io(&mut st, fd, ev.events);
            }
        }
    }

    let cids: Vec<u64> = st.conns.keys().copied().collect();
    for cid in cids {
        close_wayland_conn(cid, &mut st.conns, &mut st.fd_to_conn, st.ctx, st.epoll);
    }
    drop(close_w);
    drop(stop_efd);
}

fn start_wayland_proxy(cfg: &SandboxConfig, paths: &SandboxPaths) -> Option<WaylandProxyHandle> {
    let xwl_only = cfg.wayland_mode == "off" && cfg.x11_mode == "sandboxed";
    if cfg.wayland_mode != "sandboxed" && !xwl_only {
        return None;
    }
    let proto = WaylandProtoTable::load(&cfg.wayland_protocols_file);
    let combos = if cfg.clipboard_filter.enable
        && cfg.clipboard_filter.self_cfg.enable
        && cfg.clipboard_filter.self_cfg.key_combo.enable
    {
        parse_combo_list(&cfg.clipboard_filter.self_cfg.key_combo.combos)
            .unwrap_or_else(|e| fail_exit(&format!("invalid clipboard combo config: {e}")))
    } else {
        Vec::new()
    };

    let close_w = register_wayland_security_context(cfg, &paths.wayland_upstream_sock);
    let proxy_sock = if xwl_only {
        paths.xwayland_wl_sock.clone()
    } else {
        paths.runtime.join("wayland-secure")
    };
    let _ = fs::remove_file(&proxy_sock);
    let _ = fs::remove_file(proxy_sock.with_extension("lock"));
    let _ = fs::remove_file(paths.runtime.join("wayland-secure.lock"));
    let proxy_listener = UnixListener::bind(&proxy_sock).unwrap_or_else(|e| {
        fail_exit(&format!(
            "failed to bind Wayland proxy socket '{}': {e}",
            proxy_sock.display()
        ))
    });
    let _ = fs::set_permissions(&proxy_sock, fs::Permissions::from_mode(0o600));
    let _ = proxy_listener.set_nonblocking(true);

    let make_efd = |label: &str| -> OwnedFd {
        let raw = unsafe { eventfd(0, EFD_CLOEXEC | EFD_NONBLOCK) };
        if raw < 0 {
            fail_exit(&format!(
                "failed to create {label} eventfd: {}",
                std::io::Error::last_os_error()
            ));
        }
        unsafe { OwnedFd::from_raw_fd(raw) }
    };
    let stop_efd = make_efd("wayland-proxy-stop");
    let portal_done_efd = make_efd("wayland-portal-done");

    let stop_clone_raw = unsafe { fcntl(stop_efd.as_raw_fd(), F_DUPFD_CLOEXEC, 0) };
    if stop_clone_raw < 0 {
        fail_exit("failed to dup wayland proxy stop eventfd");
    }
    let stop_thread_efd = unsafe { OwnedFd::from_raw_fd(stop_clone_raw) };

    let notify_tx = if cfg.clipboard_filter.enable && cfg.clipboard_filter.notify.enable {
        let (tx, rx) = mpsc::channel();
        let notify_bin = cfg.notify_send_bin.clone();
        thread::spawn(move || run_clipboard_notify_worker(&notify_bin, &rx));
        Some(tx)
    } else {
        None
    };

    let (portal_done_tx, portal_done_rx) = mpsc::channel();
    let ctx = WaylandRuntimeCtx {
        app_id: cfg.app_id.clone(),
        origin_mime: format!("{SB_ORIGIN_PREFIX}{}", cfg.app_id),
        verbose: (cfg.flags & CFG_VERBOSE) != 0,
        cfg: cfg.clipboard_filter.clone(),
        combos,
        proto,
        gdbus_bin: cfg.gdbus_bin.clone(),
        notify_tx,
        portal_done_tx,
        portal_done_efd,
        next_portal_req: 0,
        active_portal: None,
        queued_portals: VecDeque::new(),
    };
    let upstream_sock = paths.wayland_upstream_sock.clone();

    let handle = thread::spawn(move || {
        run_wayland_proxy_loop(
            &proxy_listener,
            &upstream_sock,
            stop_thread_efd,
            close_w,
            ctx,
            &portal_done_rx,
        );
    });

    Some(WaylandProxyHandle {
        stop_efd,
        thread: Some(handle),
    })
}

fn spawn_dbus_proxy_bwrap(
    cfg: &SandboxConfig,
    bus_addr: &str,
    proxy_sock: &Path,
    flatpak_info: &Path,
    sandbox_marker: &Path,
    extra_rules: &[String],
) -> Option<DbusProxyHandle> {
    let _ = fs::remove_file(proxy_sock);
    let (sync_r, sync_w) = create_cloexec_pipe();
    let sync_w_fd = sync_w.as_raw_fd();
    let mut proxy_cmd = Command::new(&cfg.bwrap_bin);
    proxy_cmd
        .args(["--ro-bind", "/etc", "/etc"])
        .args(["--ro-bind", "/nix/store", "/nix/store"])
        .args([
            "--bind", "/var", "/var", "--bind", "/tmp", "/tmp", "--bind", "/run", "/run",
        ])
        .arg("--ro-bind-try")
        .arg(flatpak_info)
        .arg("/.flatpak-info")
        .arg("--ro-bind-try")
        .arg(sandbox_marker)
        .arg("/.sb-sandbox")
        .arg("--")
        .arg(&cfg.dbus_proxy_bin)
        .arg(format!("--fd={sync_w_fd}"))
        .arg(bus_addr)
        .arg(proxy_sock)
        .arg("--filter");

    for r in extra_rules {
        proxy_cmd.arg(r);
    }
    if (cfg.flags & CFG_VERBOSE) == 0 {
        proxy_cmd.stdout(Stdio::null()).stderr(Stdio::null());
    }
    unsafe {
        proxy_cmd.pre_exec(move || {
            restore_child_signals_pre_exec();
            let _ = fcntl(sync_w_fd, F_SETFD, 0);
            Ok(())
        });
    }

    match proxy_cmd.spawn() {
        Ok(child) => {
            drop(sync_w);
            let mut ready = [0u8; 1];
            loop {
                let n = unsafe { read(sync_r.as_raw_fd(), ready.as_mut_ptr().cast(), 1) };
                if n >= 0 {
                    break;
                }
                if std::io::Error::last_os_error().raw_os_error() != Some(4) {
                    break;
                }
            }
            Some(DbusProxyHandle {
                child,
                _sync_r: sync_r,
            })
        }
        Err(err) => fail_exit(&format!("failed to spawn xdg-dbus-proxy via bwrap: {err}")),
    }
}

fn start_session_dbus_proxy(
    cfg: &SandboxConfig,
    proxy_sock: &Path,
    flatpak_info: &Path,
    sandbox_marker: &Path,
) -> Option<DbusProxyHandle> {
    let session_bus = env::var("DBUS_SESSION_BUS_ADDRESS")
        .unwrap_or_else(|_| fail_exit("DBUS_SESSION_BUS_ADDRESS not set for sandboxed dbus"));
    let mut rules = Vec::new();
    if !cfg.app_id.is_empty() {
        rules.push(format!("--own={}", cfg.app_id));
        rules.push(format!("--own={}.*", cfg.app_id));
    }
    for talk in &cfg.dbus_talk {
        rules.push(format!("--talk={talk}"));
    }
    if (cfg.flags & CFG_FLATPAK_PORTAL) != 0
        && !cfg
            .dbus_talk
            .iter()
            .any(|t| t == "org.freedesktop.portal.Flatpak")
    {
        rules.push("--talk=org.freedesktop.portal.Flatpak".into());
    }
    if cfg.webcam == WebcamMode::Portal
        && !cfg
            .dbus_talk
            .iter()
            .any(|t| t == "org.local.PrivacyCameraShim")
    {
        rules.push("--talk=org.local.PrivacyCameraShim".into());
    }
    for own in &cfg.dbus_own {
        rules.push(format!("--own={own}"));
    }
    for see in &cfg.dbus_see {
        rules.push(format!("--see={see}"));
    }
    for call in &cfg.dbus_calls {
        if call.starts_with("--call=") {
            rules.push(call.clone());
        } else {
            rules.push(format!("--call={call}"));
        }
    }
    rules.extend(cfg.dbus_extra_args.iter().cloned());
    spawn_dbus_proxy_bwrap(
        cfg,
        &session_bus,
        proxy_sock,
        flatpak_info,
        sandbox_marker,
        &rules,
    )
}

fn start_system_dbus_proxy(
    cfg: &SandboxConfig,
    proxy_sock: &Path,
    flatpak_info: &Path,
    sandbox_marker: &Path,
) -> Option<DbusProxyHandle> {
    if !Path::new("/run/dbus/system_bus_socket").exists() {
        return None;
    }
    let mut rules = Vec::new();
    for talk in &cfg.system_dbus_talk {
        rules.push(format!("--talk={talk}"));
    }
    for own in &cfg.system_dbus_own {
        rules.push(format!("--own={own}"));
    }
    for see in &cfg.system_dbus_see {
        rules.push(format!("--see={see}"));
    }
    for call in &cfg.system_dbus_calls {
        if call.starts_with("--call=") {
            rules.push(call.clone());
        } else {
            rules.push(format!("--call={call}"));
        }
    }
    rules.extend(cfg.system_dbus_extra_args.iter().cloned());
    spawn_dbus_proxy_bwrap(
        cfg,
        "unix:path=/run/dbus/system_bus_socket",
        proxy_sock,
        flatpak_info,
        sandbox_marker,
        &rules,
    )
}

fn start_pasta(cfg: &SandboxConfig, child_pid: u32) -> Option<Child> {
    if cfg.network != "sandboxed" {
        return None;
    }
    let mut cmd = Command::new(&cfg.pasta_bin);
    if (cfg.flags & CFG_VERBOSE) == 0 {
        cmd.stdout(Stdio::null()).stderr(Stdio::null());
    }
    cmd.args(&cfg.pasta_args);
    cmd.arg(child_pid.to_string());
    unsafe {
        cmd.pre_exec(|| {
            restore_child_signals_pre_exec();
            Ok(())
        });
    }
    match cmd.spawn() {
        Ok(child) => Some(child),
        Err(err) => fail_exit(&format!("failed to spawn pasta: {err}")),
    }
}

fn resolve_sandbox_home(cfg: &SandboxConfig, runtime_base: &str) -> PathBuf {
    cfg.custom_dir.as_ref().map_or_else(
        || {
            if (cfg.flags & CFG_TMPFS) != 0 {
                let p = PathBuf::from(format!("{runtime_base}/sb-run/{}/home", cfg.app_id));
                let _ = fs::create_dir_all(&p);
                p
            } else {
                let home = env::var("HOME").unwrap_or_else(|_| "/home/user".into());
                let p = PathBuf::from(format!("{home}/.nixpak/{}/home", cfg.app_id));
                let _ = fs::create_dir_all(&p);
                p
            }
        },
        |dir| {
            let _ = fs::create_dir_all(dir);
            dir.clone()
        },
    )
}

fn start_host_xwayland_satellite(cfg: &SandboxConfig, paths: &SandboxPaths) -> Option<Child> {
    if cfg.wayland_mode != "off" || cfg.x11_mode != "sandboxed" {
        return None;
    }
    let _ = fs::remove_dir_all(&paths.xwayland_x11_dir);
    fs::create_dir_all(&paths.xwayland_x11_dir).unwrap_or_else(|e| {
        fail_exit(&format!(
            "failed to create X11 socket dir '{}': {e}",
            paths.xwayland_x11_dir.display()
        ))
    });
    let _ = fs::set_permissions(&paths.xwayland_x11_dir, fs::Permissions::from_mode(0o700));
    let x_sock_path = paths.xwayland_x11_dir.join("X0");
    let listener = UnixListener::bind(&x_sock_path).unwrap_or_else(|e| {
        fail_exit(&format!(
            "failed to bind X11 socket '{}': {e}",
            x_sock_path.display()
        ))
    });
    let _ = fs::set_permissions(&x_sock_path, fs::Permissions::from_mode(0o600));
    let listen_fd = listener.as_raw_fd();

    let mut cmd = Command::new(&cfg.xwayland_satellite_bin);
    cmd.args(["-nolisten", "local", "-listenfd", &listen_fd.to_string()])
        .env("WAYLAND_DISPLAY", &paths.xwayland_wl_sock)
        .env_remove("WAYLAND_SOCKET")
        .env_remove("DISPLAY")
        .stdin(Stdio::null())
        .process_group(0);
    unsafe {
        cmd.pre_exec(move || {
            restore_child_signals_pre_exec();
            let _ = fcntl(listen_fd, 2, 0);
            Ok(())
        });
    }
    let child = cmd
        .spawn()
        .unwrap_or_else(|e| fail_exit(&format!("failed to spawn xwayland-satellite: {e}")));
    drop(listener);
    Some(child)
}

struct RuntimeCleanupSpec {
    runtime: PathBuf,
    home: PathBuf,
    ipc_sock: PathBuf,
    ready_pipe: PathBuf,
    wayland_upstream_sock: PathBuf,
    xwayland_wl_sock: PathBuf,
    xwayland_x11_dir: PathBuf,
    flatpak_portal_sock: PathBuf,
    app_id: String,
    bridge_count: usize,
    is_tmpfs: bool,
}

impl RuntimeCleanupSpec {
    fn from_session(cfg: &SandboxConfig, paths: &SandboxPaths) -> Self {
        Self {
            runtime: paths.runtime.clone(),
            home: paths.home.clone(),
            ipc_sock: paths.ipc_sock.clone(),
            ready_pipe: paths.ready_pipe.clone(),
            wayland_upstream_sock: paths.wayland_upstream_sock.clone(),
            xwayland_wl_sock: paths.xwayland_wl_sock.clone(),
            xwayland_x11_dir: paths.xwayland_x11_dir.clone(),
            flatpak_portal_sock: paths.flatpak_portal_sock.clone(),
            app_id: cfg.app_id.clone(),
            bridge_count: cfg.bridges.len(),
            is_tmpfs: (cfg.flags & CFG_TMPFS) != 0,
        }
    }
}

fn cleanup_runtime_artifacts(spec: &RuntimeCleanupSpec) {
    for idx in 0..spec.bridge_count {
        let _ = fs::remove_file(spec.runtime.join(format!("bridge_{idx}.sock")));
    }
    for name in [
        "wayland-secure",
        "wayland-secure.lock",
        "migrator.sock",
        "sing-box.sock",
        "seccomp.sock",
    ] {
        let _ = fs::remove_file(spec.runtime.join(name));
    }
    let _ = fs::remove_dir_all(spec.runtime.join("fhs-etc"));
    let _ = fs::remove_file(&spec.wayland_upstream_sock);
    let _ = fs::remove_file(&spec.xwayland_wl_sock);
    let _ = fs::remove_dir_all(&spec.xwayland_x11_dir);
    let _ = fs::remove_file(&spec.flatpak_portal_sock);
    let _ = fs::remove_file(&spec.ipc_sock);
    let _ = fs::remove_file(&spec.ready_pipe);
    cleanup_token_for_app(&spec.app_id);

    let uid = libc_getuid();
    let runtime_base = env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| format!("/run/user/{uid}"));
    let _ = fs::remove_dir_all(format!(
        "{runtime_base}/.flatpak/nixpak-app-{}",
        spec.app_id
    ));
    if spec.is_tmpfs {
        let _ = fs::remove_dir_all(&spec.runtime);
        let _ = fs::remove_dir_all(&spec.home);
    }
}

fn stop_systemd_scope(systemctl_bin: &Path, scope: &str) -> bool {
    let mut stop_cmd = Command::new(systemctl_bin);
    stop_cmd
        .args(["--user", "--no-block", "stop", scope])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    unsafe {
        stop_cmd.pre_exec(|| {
            restore_child_signals_pre_exec();
            set_signal_disposition(SIGHUP, SIG_IGN, 0);
            Ok(())
        });
    }
    stop_cmd.status().is_ok_and(|s| s.success())
}

fn resolve_verified_scope_cgroup(scope: &str) -> Option<PathBuf> {
    let candidate = env::var("MY_CGROUP").ok().map(PathBuf::from).or_else(|| {
        let rel = read_self_scope_rel_path()?;
        Some(PathBuf::from(format!("/sys/fs/cgroup{rel}")))
    })?;
    if candidate.starts_with("/sys/fs/cgroup/")
        && candidate.file_name().and_then(|n| n.to_str()) == Some(scope)
    {
        Some(candidate)
    } else {
        None
    }
}

fn kill_scope_cgroup_fallback(cgroup_path: &Path) {
    let _ = fs::write(cgroup_path.join("inside/cgroup.kill"), "1\n");
    let _ = fs::write(cgroup_path.join("cgroup.kill"), "1\n");
}

fn cleanup_session(
    cfg: &SandboxConfig,
    paths: &SandboxPaths,
    mut helpers: HelperProcesses,
    seccomp_mon: Option<&mut SeccompMonitorHandle>,
    portal: Option<&mut FlatpakPortalHandle>,
) {
    if let Some(p) = portal {
        p.shutdown();
    }
    if let Some(mon) = seccomp_mon {
        mon.shutdown();
    }
    if let Some(mut xws) = helpers.xwayland_satellite.take() {
        if let Ok(pid_i32) = i32::try_from(xws.id()) {
            unsafe {
                kill(-pid_i32, 15);
                kill(pid_i32, 15);
            }
        }
        let _ = xws.kill();
        let _ = xws.wait();
    }
    if let Some(mut wp) = helpers.wayland_proxy.take() {
        wp.shutdown();
    }
    for p in [&mut helpers.dbus_proxy, &mut helpers.system_dbus_proxy]
        .into_iter()
        .flatten()
    {
        if let Ok(pid_i32) = i32::try_from(p.child.id()) {
            unsafe {
                kill(-pid_i32, 15);
                kill(pid_i32, 15);
            }
        }
        let _ = p.child.kill();
        let _ = p.child.wait();
    }
    for c in [&mut helpers.singbox_bridge, &mut helpers.pasta]
        .into_iter()
        .flatten()
        .chain(&mut helpers.bridges)
    {
        let _ = c.kill();
        let _ = c.wait();
    }
    cleanup_runtime_artifacts(&RuntimeCleanupSpec::from_session(cfg, paths));
    if let Some(scope) = resolve_scope_name(cfg) {
        let _ = stop_systemd_scope(&cfg.systemctl_bin, &scope);
    }
}

// ---------------------------------------------------------------------------
// Epoll, Cgroup Scope Monitor, Bwrap Sync
// ---------------------------------------------------------------------------

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct EpollEvent {
    events: u32,
    data: u64,
}

struct Epoll(i32);

impl Epoll {
    fn new() -> Option<Self> {
        let fd = unsafe { epoll_create1(0) };
        if fd >= 0 { Some(Self(fd)) } else { None }
    }

    fn add(&self, fd: i32) -> bool {
        let Ok(data) = u64::try_from(fd) else {
            return false;
        };
        let mut ev = EpollEvent {
            events: EPOLLIN,
            data,
        };
        unsafe { epoll_ctl(self.0, EPOLL_CTL_ADD, fd, &raw mut ev) == 0 }
    }

    fn add_pri(&self, fd: i32) -> bool {
        let Ok(data) = u64::try_from(fd) else {
            return false;
        };
        let mut ev = EpollEvent {
            events: EPOLLPRI | EPOLLERR,
            data,
        };
        unsafe { epoll_ctl(self.0, EPOLL_CTL_ADD, fd, &raw mut ev) == 0 }
    }

    fn add_events(&self, fd: i32, events: u32) -> bool {
        let Ok(data) = u64::try_from(fd) else {
            return false;
        };
        let mut ev = EpollEvent { events, data };
        unsafe { epoll_ctl(self.0, EPOLL_CTL_ADD, fd, &raw mut ev) == 0 }
    }

    fn set_events(&self, fd: i32, events: u32) -> bool {
        let Ok(data) = u64::try_from(fd) else {
            return false;
        };
        let mut ev = EpollEvent { events, data };
        unsafe { epoll_ctl(self.0, EPOLL_CTL_MOD, fd, &raw mut ev) == 0 }
    }

    fn del_and_close(&self, fd: i32) {
        unsafe {
            epoll_ctl(self.0, EPOLL_CTL_DEL, fd, std::ptr::null_mut());
            close(fd);
        }
    }

    fn wait(&self, events: &mut [EpollEvent], timeout_ms: i32) -> Result<usize, i32> {
        let Ok(len) = i32::try_from(events.len()) else {
            return Err(0);
        };
        let n = unsafe { epoll_wait(self.0, events.as_mut_ptr(), len, timeout_ms) };
        if n < 0 {
            Err(std::io::Error::last_os_error().raw_os_error().unwrap_or(0))
        } else {
            usize::try_from(n).map_err(|_| 0)
        }
    }
}

impl Drop for Epoll {
    fn drop(&mut self) {
        unsafe { close(self.0) };
    }
}

fn pidfd_open(pid: i32) -> Option<i32> {
    if pid <= 0 {
        return None;
    }
    let res = unsafe { syscall(SYS_PIDFD_OPEN, i64::from(pid), 0) };
    let fd = i32::try_from(res).ok()?;
    if fd >= 0 { Some(fd) } else { None }
}

fn read_pids_from_file(path: &Path) -> BTreeSet<i32> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.trim().parse().ok())
        .filter(|&p| p > 0)
        .collect()
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct UCred {
    pid: i32,
    uid: u32,
    gid: u32,
}

fn handle_migration(listener: &UnixListener, inside_procs: Option<&Path>) -> Option<i32> {
    let Ok((mut stream, _)) = listener.accept() else {
        return None;
    };
    let mut ucred = UCred::default();
    let mut len = u32::try_from(size_of::<UCred>()).unwrap_or(0);
    let res = unsafe {
        getsockopt(
            stream.as_raw_fd(),
            SOL_SOCKET,
            SO_PEERCRED,
            (&raw mut ucred).cast(),
            &raw mut len,
        )
    };
    if let Some(p) = inside_procs
        && res == 0
        && ucred.pid > 0
    {
        let _ = fs::write(p, format!("{}\n", ucred.pid));
    }
    let _ = stream.write_all(b"G");
    let _ = stream.flush();
    if res == 0 && ucred.pid > 0 {
        Some(ucred.pid)
    } else {
        None
    }
}

struct MonitorContext<'a> {
    epoll: &'a Epoll,
    cgroup_events_fd: i32,
    child_fd: i32,
    migrator_fd: i32,
    sig_fd: i32,
    watchdog_fd: i32,
    migrator_listener: &'a UnixListener,
    procs_path: &'a Path,
}

#[derive(Clone, Copy)]
enum MonitorExit {
    Normal,
    Signal(i32),
    WatchdogDied,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WatchdogExit {
    Code(i32),
    Signal(i32),
    Unknown,
}

#[derive(Clone, Copy)]
enum SessionExit {
    Code(i32),
    Watchdog(WatchdogExit),
}

#[derive(Clone, Copy)]
enum SupervisorInterrupt {
    Signal(i32),
    WatchdogDied,
}

#[derive(Clone, Copy)]
enum ChildWaitOutcome {
    Exited(i32),
    Signal(i32),
    WatchdogDied,
}

#[derive(Clone, Copy)]
enum DisarmPipeState {
    Disarmed,
    Closed,
    StillOpen,
}

const fn decode_wait_status(status: i32) -> WatchdogExit {
    let term_sig = status & 0x7f;
    if term_sig == 0 {
        WatchdogExit::Code((status >> 8) & 0xff)
    } else if term_sig != 0x7f {
        WatchdogExit::Signal(term_sig)
    } else {
        WatchdogExit::Unknown
    }
}

fn terminate_with_signal(sig: i32) -> ! {
    let zero_limit = RLimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    unsafe {
        setrlimit(RLIMIT_CORE, &raw const zero_limit);
    }
    set_signal_disposition(sig, SIG_DFL, 0);
    let mut unblock = SigSet([0u64; 16]);
    unsafe {
        sigemptyset(&raw mut unblock);
        sigaddset(&raw mut unblock, sig);
        sigprocmask(SIG_UNBLOCK, &raw const unblock, std::ptr::null_mut());
        raise(sig);
    }
    exit(128 + sig);
}

fn exit_with_watchdog_status(status: WatchdogExit) -> ! {
    match status {
        WatchdogExit::Code(code) => exit(code),
        WatchdogExit::Signal(sig) => terminate_with_signal(sig),
        WatchdogExit::Unknown => exit(128 + SIGTERM),
    }
}

struct WatchdogHandle {
    pid: i32,
    pidfd: OwnedFd,
    disarm_w: Option<OwnedFd>,
}

impl WatchdogHandle {
    fn pidfd_raw(&self) -> i32 {
        self.pidfd.as_raw_fd()
    }

    fn reap_status(mut self) -> WatchdogExit {
        drop(self.disarm_w.take());
        let mut status = 0i32;
        loop {
            let res = unsafe { waitpid(self.pid, &raw mut status, 0) };
            if res == self.pid {
                return decode_wait_status(status);
            }
            if res < 0 && std::io::Error::last_os_error().raw_os_error() == Some(EINTR) {
                continue;
            }
            return WatchdogExit::Unknown;
        }
    }

    fn try_reap_if_dead(mut self) -> Result<WatchdogExit, Self> {
        let mut status = 0i32;
        let res = unsafe { waitpid(self.pid, &raw mut status, WNOHANG) };
        if res == self.pid {
            drop(self.disarm_w.take());
            Ok(decode_wait_status(status))
        } else {
            Err(self)
        }
    }

    fn disarm_and_reap(mut self) {
        if let Some(w_fd) = self.disarm_w.take() {
            let byte = [WATCHDOG_DISARM_BYTE];
            let _ = unsafe { write(w_fd.as_raw_fd(), byte.as_ptr().cast(), byte.len()) };
            drop(w_fd);
        }
        let mut pfd = PollFd {
            fd: self.pidfd.as_raw_fd(),
            events: POLLIN,
            revents: 0,
        };
        let waited = loop {
            let n = unsafe { poll(&raw mut pfd, 1, 200) };
            if n < 0 && std::io::Error::last_os_error().raw_os_error() == Some(EINTR) {
                continue;
            }
            break n;
        };
        if waited <= 0 {
            unsafe { kill(self.pid, SIGKILL) };
        }
        let mut status = 0i32;
        while unsafe { waitpid(self.pid, &raw mut status, 0) } < 0 {
            if std::io::Error::last_os_error().raw_os_error() != Some(EINTR) {
                break;
            }
        }
    }
}

fn watchdog_fd_raw(watchdog: Option<&WatchdogHandle>) -> i32 {
    watchdog.map_or(-1, WatchdogHandle::pidfd_raw)
}

struct WatchdogSpec {
    cleanup: RuntimeCleanupSpec,
    scope: Option<String>,
    cgroup_path: Option<PathBuf>,
    systemctl_bin: PathBuf,
}

fn drain_disarm_pipe(disarm_r: i32) -> DisarmPipeState {
    let mut buf = [0u8; 32];
    loop {
        let n = unsafe { read(disarm_r, buf.as_mut_ptr().cast(), buf.len()) };
        if n > 0 {
            let count = usize::try_from(n).unwrap_or(0);
            if buf[..count].contains(&WATCHDOG_DISARM_BYTE) {
                return DisarmPipeState::Disarmed;
            }
            continue;
        }
        if n == 0 {
            return DisarmPipeState::Closed;
        }
        match std::io::Error::last_os_error().raw_os_error() {
            Some(EINTR) => {}
            Some(EAGAIN_ERR) => return DisarmPipeState::StillOpen,
            _ => return DisarmPipeState::Closed,
        }
    }
}

fn sanitize_watchdog_fds(
    pipe_read_fd: i32,
    pipe_write_fd: i32,
    parent_pfd_in: i32,
    sig_fd: i32,
) -> (i32, i32) {
    let tmp_disarm = unsafe { fcntl(pipe_read_fd, F_DUPFD_CLOEXEC, 10) };
    let tmp_parent = if parent_pfd_in >= 0 {
        unsafe { fcntl(parent_pfd_in, F_DUPFD_CLOEXEC, 10) }
    } else {
        -1
    };

    let devnull = unsafe { open(c"/dev/null".as_ptr(), O_RDWR | O_CLOEXEC) };
    if devnull >= 0 {
        unsafe {
            libc_dup2(devnull, 0);
            libc_dup2(devnull, 1);
            libc_dup2(devnull, 2);
        }
    }

    let disarm_fd = if tmp_disarm >= 0 {
        unsafe {
            libc_dup2(tmp_disarm, 3);
            fcntl(3, F_SETFD, FD_CLOEXEC);
        }
        3
    } else {
        pipe_read_fd
    };
    let parent_fd = if tmp_parent >= 0 {
        unsafe {
            libc_dup2(tmp_parent, 4);
            fcntl(4, F_SETFD, FD_CLOEXEC);
        }
        4
    } else {
        parent_pfd_in
    };

    let close_res = unsafe { syscall(SYS_CLOSE_RANGE, 5i64, i64::from(u32::MAX), 0i64) };
    if close_res < 0 {
        for fd in [
            pipe_read_fd,
            pipe_write_fd,
            parent_pfd_in,
            sig_fd,
            tmp_disarm,
            tmp_parent,
            devnull,
        ] {
            if fd >= 0 && fd != disarm_fd && fd != parent_fd && fd > 2 {
                unsafe { close(fd) };
            }
        }
    }

    let flags = unsafe { fcntl(disarm_fd, F_GETFL, 0) };
    if flags >= 0 {
        unsafe { fcntl(disarm_fd, F_SETFL, flags | O_NONBLOCK) };
    }
    (disarm_fd, parent_fd)
}

fn run_watchdog_process(
    spec: &WatchdogSpec,
    pipe_read_fd: i32,
    pipe_write_fd: i32,
    parent_pfd_in: i32,
    sig_fd: i32,
) -> ! {
    restore_child_signals_pre_exec();
    unsafe {
        prctl(PR_SET_NAME, c"sb-watchdog".as_ptr() as u64, 0, 0, 0);
        setsid();
    }
    let (disarm_r, parent_pfd) =
        sanitize_watchdog_fds(pipe_read_fd, pipe_write_fd, parent_pfd_in, sig_fd);

    loop {
        let mut pfds = [
            PollFd {
                fd: disarm_r,
                events: POLLIN,
                revents: 0,
            },
            PollFd {
                fd: parent_pfd,
                events: POLLIN,
                revents: 0,
            },
        ];
        let n = unsafe { poll(pfds.as_mut_ptr(), pfds.len(), -1) };
        if n < 0 {
            if std::io::Error::last_os_error().raw_os_error() == Some(EINTR) {
                continue;
            }
            break;
        }
        match drain_disarm_pipe(disarm_r) {
            DisarmPipeState::Disarmed => exit(0),
            DisarmPipeState::Closed => break,
            DisarmPipeState::StillOpen => {
                if parent_pfd >= 0 && pfds[1].revents != 0 {
                    break;
                }
            }
        }
    }

    set_signal_disposition(SIGHUP, SIG_IGN, 0);
    set_signal_disposition(SIGTERM, SIG_IGN, 0);
    cleanup_runtime_artifacts(&spec.cleanup);
    if let Some(ref scope) = spec.scope
        && !stop_systemd_scope(&spec.systemctl_bin, scope)
        && let Some(ref cg) = spec.cgroup_path
    {
        kill_scope_cgroup_fallback(cg);
    }
    exit(0);
}

fn spawn_mutual_watchdog(
    cfg: &SandboxConfig,
    paths: &SandboxPaths,
    sig_fd: i32,
) -> Option<WatchdogHandle> {
    let scope = resolve_scope_name(cfg);
    let cgroup_path = scope.as_deref().and_then(resolve_verified_scope_cgroup);
    let systemctl_bin =
        resolve_binary_path(&cfg.systemctl_bin).unwrap_or_else(|| cfg.systemctl_bin.clone());
    let spec = WatchdogSpec {
        cleanup: RuntimeCleanupSpec::from_session(cfg, paths),
        scope,
        cgroup_path,
        systemctl_bin,
    };

    let (pipe_reader, pipe_writer) = try_cloexec_pipe()?;
    let self_pid = unsafe { getpid() };
    let parent_pfd = pidfd_open(self_pid).map(|fd| unsafe { OwnedFd::from_raw_fd(fd) });

    let pid = unsafe { fork() };
    if pid < 0 {
        return None;
    }
    if pid == 0 {
        let read_raw = pipe_reader.into_raw_fd();
        let write_raw = pipe_writer.into_raw_fd();
        let parent_pfd_raw = parent_pfd.map_or(-1, IntoRawFd::into_raw_fd);
        run_watchdog_process(&spec, read_raw, write_raw, parent_pfd_raw, sig_fd);
    }

    drop(pipe_reader);
    drop(parent_pfd);
    let Some(wd_pfd_raw) = pidfd_open(pid) else {
        let byte = [WATCHDOG_DISARM_BYTE];
        let _ = unsafe { write(pipe_writer.as_raw_fd(), byte.as_ptr().cast(), byte.len()) };
        drop(pipe_writer);
        unsafe { kill(pid, SIGKILL) };
        let mut status = 0i32;
        while unsafe { waitpid(pid, &raw mut status, 0) } < 0 {
            if std::io::Error::last_os_error().raw_os_error() != Some(EINTR) {
                break;
            }
        }
        return None;
    };
    Some(WatchdogHandle {
        pid,
        pidfd: unsafe { OwnedFd::from_raw_fd(wd_pfd_raw) },
        disarm_w: Some(pipe_writer),
    })
}

fn resolve_binary_path(bin: &Path) -> Option<PathBuf> {
    if bin.as_os_str().is_empty() {
        return None;
    }
    if bin.to_string_lossy().contains('/') {
        return Some(bin.to_path_buf());
    }
    let path_env = env::var_os("PATH")?;
    for dir in env::split_paths(&path_env) {
        let cand = dir.join(bin);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn prepare_crash_stop_command(cfg: &SandboxConfig) {
    let Some(scope) = resolve_scope_name(cfg) else {
        return;
    };
    let Some(systemctl_path) = resolve_binary_path(&cfg.systemctl_bin) else {
        return;
    };
    let Ok(c_exe) = CString::new(systemctl_path.as_os_str().as_bytes()) else {
        return;
    };
    let Ok(c_scope) = CString::new(scope.as_bytes()) else {
        return;
    };
    let mut envp_ptrs: Vec<*const i8> = Vec::new();
    for (k, v) in env::vars_os() {
        let mut entry = k.as_bytes().to_vec();
        entry.push(b'=');
        entry.extend_from_slice(v.as_bytes());
        if let Ok(cs) = CString::new(entry) {
            envp_ptrs.push(cs.into_raw().cast_const());
        }
    }
    envp_ptrs.push(std::ptr::null());
    let envp_raw = Box::into_raw(envp_ptrs.into_boxed_slice()).cast::<*const i8>();

    let argv_boxed: Box<[*const i8; 6]> = Box::new([
        c_exe.into_raw().cast_const(),
        c"--user".as_ptr(),
        c"--no-block".as_ptr(),
        c"stop".as_ptr(),
        c_scope.into_raw().cast_const(),
        std::ptr::null(),
    ]);
    let argv_raw = Box::into_raw(argv_boxed).cast::<*const i8>();

    CRASH_STOP_ENVP.store(envp_raw, Ordering::Release);
    CRASH_STOP_ARGV.store(argv_raw, Ordering::Release);
}

fn install_supervisor_signals(cfg: &SandboxConfig) -> Option<OwnedFd> {
    set_signal_disposition(SIGPIPE, SIG_IGN, 0);

    let mut mask = SigSet([0u64; 16]);
    let mut old_mask = SigSet([0u64; 16]);
    fill_termination_sigset(&mut mask);
    unsafe {
        if sigprocmask(SIG_BLOCK, &raw const mask, &raw mut old_mask) != 0 {
            return None;
        }
    }
    for (dst, src) in ORIG_SIGMASK_WORDS.iter().zip(old_mask.0.iter()) {
        dst.store(*src, Ordering::Relaxed);
    }
    HAS_ORIG_SIGMASK.store(true, Ordering::Release);

    prepare_crash_stop_command(cfg);
    let handler_addr = crash_teardown_handler as *const () as usize;
    for &sig in FAULT_SIGNALS {
        set_signal_disposition(sig, handler_addr, SA_RESETHAND);
    }

    let fd = unsafe { signalfd(-1, &raw const mask, SFD_CLOEXEC | SFD_NONBLOCK) };
    if fd < 0 {
        return None;
    }
    Some(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn read_signal_from_fd(sig_fd: RawFd) -> Option<i32> {
    let mut buf = [0u8; 128];
    let n = unsafe { read(sig_fd, buf.as_mut_ptr().cast(), buf.len()) };
    if n < 4 {
        return None;
    }
    i32::try_from(u32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]])).ok()
}

fn wait_for_child_or_signal(child: &mut Child, sig_fd: i32, watchdog_fd: i32) -> ChildWaitOutcome {
    if sig_fd < 0 && watchdog_fd < 0 {
        return ChildWaitOutcome::Exited(child.wait().map_or(1, |s| s.code().unwrap_or(1)));
    }
    let Ok(pid_i32) = i32::try_from(child.id()) else {
        return ChildWaitOutcome::Exited(child.wait().map_or(1, |s| s.code().unwrap_or(1)));
    };
    let Some(child_pfd) = pidfd_open(pid_i32) else {
        return ChildWaitOutcome::Exited(child.wait().map_or(1, |s| s.code().unwrap_or(1)));
    };
    let mut pfds = [
        PollFd {
            fd: child_pfd,
            events: POLLIN,
            revents: 0,
        },
        PollFd {
            fd: sig_fd,
            events: POLLIN,
            revents: 0,
        },
        PollFd {
            fd: watchdog_fd,
            events: POLLIN,
            revents: 0,
        },
    ];
    let outcome = loop {
        pfds[0].revents = 0;
        pfds[1].revents = 0;
        pfds[2].revents = 0;
        let res = unsafe { poll(pfds.as_mut_ptr(), pfds.len(), -1) };
        if res < 0 {
            if std::io::Error::last_os_error().raw_os_error() == Some(EINTR) {
                continue;
            }
            break ChildWaitOutcome::Exited(1);
        }
        if sig_fd >= 0 && (pfds[1].revents & POLLIN) != 0 {
            let sig = read_signal_from_fd(sig_fd).unwrap_or(SIGTERM);
            break ChildWaitOutcome::Signal(sig);
        }
        if watchdog_fd >= 0 && pfds[2].revents != 0 {
            break ChildWaitOutcome::WatchdogDied;
        }
        if pfds[0].revents != 0 {
            let code = child.wait().map_or(1, |s| {
                s.code()
                    .unwrap_or_else(|| s.signal().map_or(1, |sig| 128 + sig))
            });
            break ChildWaitOutcome::Exited(code);
        }
    };
    unsafe { close(child_pfd) };
    outcome
}

fn process_epoll_events(
    ctx: &MonitorContext<'_>,
    events: &[EpollEvent],
    monitored: &mut BTreeSet<i32>,
) -> Option<MonitorExit> {
    for event in events {
        let Ok(fd) = i32::try_from(event.data) else {
            continue;
        };
        if ctx.sig_fd >= 0 && fd == ctx.sig_fd {
            let sig = read_signal_from_fd(ctx.sig_fd).unwrap_or(SIGTERM);
            return Some(MonitorExit::Signal(sig));
        }
        if ctx.watchdog_fd >= 0 && fd == ctx.watchdog_fd {
            return Some(MonitorExit::WatchdogDied);
        }
        if fd == ctx.child_fd {
            return Some(MonitorExit::Normal);
        }
        if fd == ctx.migrator_fd {
            if let Some(pid) = handle_migration(ctx.migrator_listener, Some(ctx.procs_path))
                && let Some(pfd) = pidfd_open(pid)
            {
                if ctx.epoll.add(pfd) {
                    monitored.insert(pid);
                } else {
                    unsafe { close(pfd) };
                }
            }
            continue;
        }
        if fd == ctx.cgroup_events_fd {
            let mut drain_buf = [0u8; 256];
            unsafe {
                lseek(ctx.cgroup_events_fd, 0, 0);
                read(
                    ctx.cgroup_events_fd,
                    drain_buf.as_mut_ptr().cast(),
                    drain_buf.len(),
                );
            };
            continue;
        }
        ctx.epoll.del_and_close(fd);
    }
    None
}

struct ScopeMonitorArgs<'a> {
    helpers: HelperProcesses,
    seccomp_mon: Option<SeccompMonitorHandle>,
    portal: Option<FlatpakPortalHandle>,
    watchdog: Option<WatchdogHandle>,
    child: &'a mut Child,
    migrator_listener: &'a UnixListener,
    initial_seen: bool,
}

fn monitor_cgroup_until_exit(
    cgroup_path: &str,
    child: &Child,
    migrator_listener: &UnixListener,
    mut has_seen_apps: bool,
    sig_fd: i32,
    watchdog_fd: i32,
) -> Option<MonitorExit> {
    let epoll = Epoll::new()?;
    let procs_path = PathBuf::from(cgroup_path).join("inside/cgroup.procs");
    let events_path = PathBuf::from(cgroup_path).join("inside/cgroup.events");
    let c_events = CString::new(events_path.into_os_string().as_bytes()).ok();
    let cgroup_events_fd = c_events.map_or(-1, |p| unsafe { open(p.as_ptr(), 0) });
    if cgroup_events_fd >= 0 {
        let mut drain_buf = [0u8; 256];
        unsafe {
            lseek(cgroup_events_fd, 0, 0);
            read(
                cgroup_events_fd,
                drain_buf.as_mut_ptr().cast(),
                drain_buf.len(),
            );
        };
        epoll.add_pri(cgroup_events_fd);
    }

    let child_i32 = i32::try_from(child.id()).unwrap_or(0);
    let child_fd = pidfd_open(child_i32).unwrap_or(-1);
    if child_fd >= 0 {
        epoll.add(child_fd);
    }
    let migrator_fd = migrator_listener.as_raw_fd();
    if migrator_fd >= 0 {
        epoll.add(migrator_fd);
    }
    if sig_fd >= 0 {
        epoll.add(sig_fd);
    }
    if watchdog_fd >= 0 {
        epoll.add(watchdog_fd);
    }

    let ctx = MonitorContext {
        epoll: &epoll,
        cgroup_events_fd,
        child_fd,
        migrator_fd,
        sig_fd,
        watchdog_fd,
        migrator_listener,
        procs_path: &procs_path,
    };
    let mut monitored = BTreeSet::new();
    let mut exit_reason = MonitorExit::Normal;

    loop {
        let inside_pids = read_pids_from_file(&procs_path);
        if inside_pids.is_empty() && has_seen_apps {
            break;
        }
        for &pid in &inside_pids {
            has_seen_apps = true;
            if monitored.contains(&pid) {
                continue;
            }
            if let Some(pfd) = pidfd_open(pid) {
                if epoll.add(pfd) {
                    monitored.insert(pid);
                } else {
                    unsafe { close(pfd) };
                }
            }
        }
        let mut events = [EpollEvent { events: 0, data: 0 }; 16];
        let n = match epoll.wait(&mut events, -1) {
            Ok(n) => n,
            Err(4) => continue,
            Err(_) => break,
        };
        if let Some(reason) = process_epoll_events(&ctx, &events[..n], &mut monitored) {
            exit_reason = reason;
            break;
        }
    }

    if cgroup_events_fd >= 0 {
        unsafe { close(cgroup_events_fd) };
    }
    Some(exit_reason)
}

fn monitor_scope_and_cleanup(
    cfg: &SandboxConfig,
    paths: &SandboxPaths,
    mut args: ScopeMonitorArgs<'_>,
    sig_fd: i32,
) -> ! {
    let watchdog_fd = watchdog_fd_raw(args.watchdog.as_ref());

    let exit_action = if let Ok(cgroup_path) = env::var("MY_CGROUP")
        && let Some(reason) = monitor_cgroup_until_exit(
            &cgroup_path,
            args.child,
            args.migrator_listener,
            args.initial_seen,
            sig_fd,
            watchdog_fd,
        ) {
        match reason {
            MonitorExit::Normal => SessionExit::Code(0),
            MonitorExit::Signal(sig) => SessionExit::Code(128 + sig),
            MonitorExit::WatchdogDied => {
                let status = args
                    .watchdog
                    .take()
                    .map_or(WatchdogExit::Unknown, WatchdogHandle::reap_status);
                SessionExit::Watchdog(status)
            }
        }
    } else {
        match wait_for_child_or_signal(args.child, sig_fd, watchdog_fd) {
            ChildWaitOutcome::Exited(status) => {
                SessionExit::Code(if status >= 128 { status } else { 0 })
            }
            ChildWaitOutcome::Signal(sig) => SessionExit::Code(128 + sig),
            ChildWaitOutcome::WatchdogDied => {
                let status = args
                    .watchdog
                    .take()
                    .map_or(WatchdogExit::Unknown, WatchdogHandle::reap_status);
                SessionExit::Watchdog(status)
            }
        }
    };

    cleanup_session(
        cfg,
        paths,
        args.helpers,
        args.seccomp_mon.as_mut(),
        args.portal.as_mut(),
    );
    match exit_action {
        SessionExit::Code(code) => {
            if let Some(wd) = args.watchdog {
                wd.disarm_and_reap();
            }
            exit(code);
        }
        SessionExit::Watchdog(wd_exit) => exit_with_watchdog_status(wd_exit),
    }
}

// ---------------------------------------------------------------------------
// Per-Sandbox org.freedesktop.portal.Flatpak Handler
// ---------------------------------------------------------------------------

const PORTAL_OP_SPAWN: u8 = 1;
const PORTAL_OP_SIGNAL: u8 = 2;
const PORTAL_OP_KILL: u8 = 3;
const PORTAL_EVT_STARTED: u8 = 1;
const PORTAL_EVT_EXITED: u8 = 2;

const FLATPAK_SPAWN_CLEAR_ENV: u32 = 1 << 0;
const FLATPAK_SPAWN_SANDBOX: u32 = 1 << 2;
const FLATPAK_SPAWN_NO_NETWORK: u32 = 1 << 3;
const FLATPAK_SPAWN_WATCH_BUS: u32 = 1 << 4;
const FLATPAK_SPAWN_EXPOSE_PIDS: u32 = 1 << 5;
const FLATPAK_SPAWN_NOTIFY_START: u32 = 1 << 6;
const FLATPAK_SPAWN_EMPTY_APP: u32 = 1 << 8;

const FLATPAK_SANDBOX_SHARE_DISPLAY: u32 = 1 << 0;
const FLATPAK_SANDBOX_SHARE_SOUND: u32 = 1 << 1;
const FLATPAK_SANDBOX_SHARE_GPU: u32 = 1 << 2;
const FLATPAK_SANDBOX_ALLOW_DBUS: u32 = 1 << 3;
const FLATPAK_SANDBOX_SHARE_INPUT: u32 = 1 << 5;
const FLATPAK_SANDBOX_SHARE_SHM: u32 = 1 << 8;

#[repr(C, align(8))]
struct PortalCmsgBuffer([u8; 1024]);

struct BufCursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> BufCursor<'a> {
    const fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn read_u8(&mut self) -> Result<u8, String> {
        let b = *self
            .data
            .get(self.pos)
            .ok_or_else(|| "unexpected EOF reading u8".to_string())?;
        self.pos += 1;
        Ok(b)
    }

    fn read_u32(&mut self) -> Result<u32, String> {
        if self.pos + 4 > self.data.len() {
            return Err("unexpected EOF reading u32".into());
        }
        let val = u32::from_le_bytes([
            self.data[self.pos],
            self.data[self.pos + 1],
            self.data[self.pos + 2],
            self.data[self.pos + 3],
        ]);
        self.pos += 4;
        Ok(val)
    }

    fn read_str(&mut self) -> Result<String, String> {
        let len = usize::try_from(self.read_u32()?).map_err(|_| "length overflow".to_string())?;
        if self.pos + len > self.data.len() {
            return Err("unexpected EOF reading string".into());
        }
        let s = String::from_utf8(self.data[self.pos..self.pos + len].to_vec())
            .map_err(|_| "invalid utf8 string".to_string())?;
        self.pos += len;
        Ok(s)
    }

    fn read_str_list(&mut self) -> Result<Vec<String>, String> {
        let count = usize::try_from(self.read_u32()?).map_err(|_| "count overflow".to_string())?;
        if count > 4096 {
            return Err("string list too large".into());
        }
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            out.push(self.read_str()?);
        }
        Ok(out)
    }
}

struct PortalSpawnReq {
    caller_pid: u32,
    flags: u32,
    sandbox_flags: u32,
    cwd: String,
    argv: Vec<String>,
    envs: Vec<String>,
    unset_env: Vec<String>,
    sandbox_expose: Vec<String>,
    sandbox_expose_ro: Vec<String>,
    fds: Vec<(i32, OwnedFd)>,
    expose_rw_fds: Vec<OwnedFd>,
    expose_ro_fds: Vec<OwnedFd>,
    usr_fd: Option<OwnedFd>,
    app_fd: Option<OwnedFd>,
}

struct PortalContext {
    cfg: SandboxConfig,
    paths: SandboxPaths,
    runner_pid: u32,
    seccomp_bpf: Option<Vec<u8>>,
    seccomp_sock_path: Option<PathBuf>,
    parent_userns_disabled: bool,
    flatpak_info_path: PathBuf,
    sandbox_marker_path: PathBuf,
}

struct PortalChild {
    pid: u32,
    child: Child,
    pidfd: i32,
    client_stream: UnixStream,
    watch_bus: bool,
}

struct FlatpakPortalHandle {
    stop_efd: OwnedFd,
    thread: Option<JoinHandle<()>>,
}

impl FlatpakPortalHandle {
    fn shutdown(&mut self) {
        if let Some(h) = self.thread.take() {
            let val = 1u64.to_ne_bytes();
            let _ = unsafe { write(self.stop_efd.as_raw_fd(), val.as_ptr().cast(), val.len()) };
            let _ = h.join();
        }
    }
}

impl Drop for FlatpakPortalHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn recv_portal_packet(stream: &mut UnixStream) -> std::io::Result<(Vec<u8>, Vec<OwnedFd>)> {
    let mut chunk = vec![0u8; 65536];
    let mut iov = LibcIovec {
        iov_base: chunk.as_mut_ptr().cast(),
        iov_len: chunk.len(),
    };
    let mut cmsg_buf = PortalCmsgBuffer([0u8; 1024]);
    let mut msg = LibcMsghdr {
        name: std::ptr::null_mut(),
        namelen: 0,
        _pad1: 0,
        iov: &raw mut iov,
        iovlen: 1,
        control: cmsg_buf.0.as_mut_ptr().cast(),
        controllen: cmsg_buf.0.len(),
        flags: 0,
        _pad2: 0,
    };

    let n = unsafe { recvmsg(stream.as_raw_fd(), &raw mut msg, MSG_CMSG_CLOEXEC) };
    if n <= 0 {
        return Err(std::io::Error::last_os_error());
    }
    let recvd = usize::try_from(n).unwrap_or(0);
    if recvd < 4 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "incomplete portal packet length",
        ));
    }

    let mut fds = Vec::new();
    if msg.controllen >= size_of::<LibcCmsghdr>() {
        let cmsg = msg.control.cast::<LibcCmsghdr>();
        unsafe {
            if !cmsg.is_null()
                && (*cmsg).len >= size_of::<LibcCmsghdr>()
                && (*cmsg).len <= msg.controllen
                && (*cmsg).level == SOL_SOCKET
                && (*cmsg).type_ == SCM_RIGHTS
            {
                let count = ((*cmsg).len - size_of::<LibcCmsghdr>()) / size_of::<RawFd>();
                let ptr = cmsg.add(1).cast::<RawFd>();
                for idx in 0..count {
                    let fd = *ptr.add(idx);
                    if fd >= 0 {
                        fds.push(OwnedFd::from_raw_fd(fd));
                    }
                }
            }
        }
    }

    let body_len =
        usize::try_from(u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])).unwrap_or(0);
    if body_len > 4 * 1024 * 1024 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "oversized portal packet",
        ));
    }

    let mut body = Vec::with_capacity(body_len);
    let initial_body = &chunk[4..recvd];
    if initial_body.len() >= body_len {
        body.extend_from_slice(&initial_body[..body_len]);
    } else {
        body.extend_from_slice(initial_body);
        let rem = body_len - body.len();
        let start = body.len();
        body.resize(body_len, 0);
        stream.read_exact(&mut body[start..start + rem])?;
    }
    Ok((body, fds))
}

fn parse_spawn_request(data: &[u8], fds: Vec<OwnedFd>) -> Result<PortalSpawnReq, String> {
    let mut cur = BufCursor::new(data);
    let caller_pid = cur.read_u32()?;
    let flags = cur.read_u32()?;
    let sandbox_flags = cur.read_u32()?;
    let cwd = cur.read_str()?;
    let argv = cur.read_str_list()?;
    let envs = cur.read_str_list()?;
    let unset_env = cur.read_str_list()?;
    let sandbox_expose = cur.read_str_list()?;
    let sandbox_expose_ro = cur.read_str_list()?;

    let fd_count = usize::try_from(cur.read_u32()?).map_err(|_| "fd count overflow".to_string())?;
    let mut dest_fds = Vec::with_capacity(fd_count);
    for _ in 0..fd_count {
        let d = cur.read_u32()?;
        let di = i32::try_from(d).map_err(|_| "dest fd out of range".to_string())?;
        dest_fds.push(di);
    }
    let rw_fd_count =
        usize::try_from(cur.read_u32()?).map_err(|_| "rw count overflow".to_string())?;
    let readonly_fd_count =
        usize::try_from(cur.read_u32()?).map_err(|_| "ro count overflow".to_string())?;
    let has_usr = cur.read_u8()? != 0;
    let has_app = cur.read_u8()? != 0;

    let expected_fds =
        fd_count + rw_fd_count + readonly_fd_count + usize::from(has_usr) + usize::from(has_app);
    if fds.len() != expected_fds {
        return Err(format!(
            "portal fd count mismatch: expected {expected_fds}, got {}",
            fds.len()
        ));
    }

    let mut fd_iter = fds.into_iter();
    let mut mapped_fds = Vec::with_capacity(fd_count);
    for dest in dest_fds {
        if let Some(f) = fd_iter.next() {
            mapped_fds.push((dest, f));
        }
    }
    let expose_rw_fds: Vec<OwnedFd> = fd_iter.by_ref().take(rw_fd_count).collect();
    let readonly_expose_fds: Vec<OwnedFd> = fd_iter.by_ref().take(readonly_fd_count).collect();
    let usr_fd = if has_usr { fd_iter.next() } else { None };
    let app_fd = if has_app { fd_iter.next() } else { None };

    Ok(PortalSpawnReq {
        caller_pid,
        flags,
        sandbox_flags,
        cwd,
        argv,
        envs,
        unset_env,
        sandbox_expose,
        sandbox_expose_ro,
        fds: mapped_fds,
        expose_rw_fds,
        expose_ro_fds: readonly_expose_fds,
        usr_fd,
        app_fd,
    })
}

fn read_proc_nspid(pid: u32) -> Vec<u32> {
    let Ok(content) = fs::read_to_string(format!("/proc/{pid}/status")) else {
        return Vec::new();
    };
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("NSpid:") {
            return rest
                .split_whitespace()
                .filter_map(|t| t.parse::<u32>().ok())
                .collect();
        }
    }
    Vec::new()
}

fn resolve_relpid(child_pid: u32, caller_depth: usize) -> u32 {
    if caller_depth == 0 {
        return 0;
    }
    let child_ns = read_proc_nspid(child_pid);
    child_ns.get(caller_depth - 1).copied().unwrap_or(0)
}

fn verify_caller_sandbox(caller_pid: u32, app_id: &str) -> Result<(), String> {
    let marker = fs::read_to_string(format!("/proc/{caller_pid}/root/.sb-sandbox"))
        .map_err(|e| format!("unable to verify caller sandbox: {e}"))?;
    if marker.trim() != app_id {
        return Err("caller sandbox app_id mismatch".into());
    }
    Ok(())
}

fn fd_dev_ino(fd: RawFd) -> Option<(u64, u64)> {
    let dup = unsafe { fcntl(fd, F_DUPFD_CLOEXEC, 0) };
    if dup < 0 {
        return None;
    }
    let file = unsafe { fs::File::from_raw_fd(dup) };
    let meta = file.metadata().ok()?;
    Some((meta.dev(), meta.ino()))
}

fn open_matching_inode(path: &str, expected: (u64, u64)) -> Option<OwnedFd> {
    let c_p = CString::new(path).ok()?;
    let raw = unsafe { open(c_p.as_ptr(), O_PATH | O_NOFOLLOW | O_CLOEXEC) };
    if raw < 0 {
        return None;
    }
    let owned = unsafe { OwnedFd::from_raw_fd(raw) };
    if fd_dev_ino(owned.as_raw_fd()) == Some(expected) {
        Some(owned)
    } else {
        None
    }
}

fn map_path_prefix(path: &str, pairs: &[(String, String)]) -> Option<String> {
    let mut best_len = 0usize;
    let mut best: Option<String> = None;
    for (from, to) in pairs {
        if path == from && from.len() >= best_len {
            best_len = from.len();
            best = Some(to.clone());
        } else if let Some(rest) = path.strip_prefix(from)
            && rest.starts_with('/')
            && from.len() >= best_len
        {
            best_len = from.len();
            best = Some(format!("{to}{rest}"));
        }
    }
    best
}

fn sandbox_mount_pairs(ctx: &PortalContext) -> Vec<(String, String)> {
    let home = env::var("HOME").unwrap_or_else(|_| "/home/user".into());
    let runtime = env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/run/user/1000".into());
    let mut pairs = Vec::new();
    if let RuntimeDirBind::Dir(tmp_dir) = resolve_runtime_dir_bind(
        ctx.cfg.tmp_dir.as_deref(),
        &ctx.cfg.tmp_mode,
        &ctx.paths.runtime,
        "tmp",
    ) {
        pairs.push((tmp_dir.to_string_lossy().into_owned(), "/tmp".into()));
    }
    if let RuntimeDirBind::Dir(shm_dir) = resolve_runtime_dir_bind(
        ctx.cfg.shm_dir.as_deref(),
        &ctx.cfg.shm_mode,
        &ctx.paths.runtime,
        "shm",
    ) {
        pairs.push((shm_dir.to_string_lossy().into_owned(), "/dev/shm".into()));
    }
    pairs.push((ctx.paths.runtime.to_string_lossy().into_owned(), runtime));
    pairs.push((ctx.paths.home.to_string_lossy().into_owned(), home));
    for spec in ctx.cfg.rw_binds.iter().chain(ctx.cfg.ro_binds.iter()) {
        if let Some((src, dst)) = spec.split_once(':') {
            pairs.push((src.to_string(), dst.to_string()));
        }
    }
    pairs
}

fn resolve_sandbox_fd(fd: RawFd, ctx: &PortalContext) -> Option<(OwnedFd, String)> {
    let resolved = fs::read_link(format!("/proc/self/fd/{fd}")).ok()?;
    let raw = resolved.to_string_lossy();
    if !raw.starts_with('/') || raw.ends_with(" (deleted)") {
        return None;
    }
    let expected = fd_dev_ino(fd)?;
    let host_to_guest = sandbox_mount_pairs(ctx);
    let mut guest_to_host: Vec<(String, String)> = host_to_guest
        .iter()
        .map(|(h, g)| (g.clone(), h.clone()))
        .collect();
    guest_to_host.sort_by_key(|a| std::cmp::Reverse(a.0.len()));

    for (guest_p, host_p) in &guest_to_host {
        let candidate = if raw.as_ref() == guest_p {
            Some(host_p.clone())
        } else if let Some(rest) = raw.strip_prefix(guest_p)
            && rest.starts_with('/')
        {
            Some(format!("{host_p}{rest}"))
        } else {
            None
        };
        if let Some(host_path) = candidate
            && let Some(host_fd) = open_matching_inode(&host_path, expected)
        {
            return Some((host_fd, raw.into_owned()));
        }
    }

    if let Some(host_fd) = open_matching_inode(&raw, expected) {
        let guest = map_path_prefix(&raw, &host_to_guest).unwrap_or_else(|| raw.into_owned());
        return Some((host_fd, guest));
    }
    None
}

fn is_descendant_of(mut pid: u32, ancestor: u32) -> bool {
    if pid == ancestor {
        return true;
    }
    for _ in 0..32 {
        let Ok(status) = fs::read_to_string(format!("/proc/{pid}/status")) else {
            return false;
        };
        let parent_pid = status
            .lines()
            .find_map(|l| l.strip_prefix("PPid:"))
            .and_then(|v| v.trim().parse::<u32>().ok())
            .unwrap_or(0);
        if parent_pid == ancestor {
            return true;
        }
        if parent_pid <= 1 || parent_pid == pid {
            return false;
        }
        pid = parent_pid;
    }
    false
}

fn collect_descendants_bfs(root: u32) -> Vec<u32> {
    let mut result = Vec::new();
    let mut visited = BTreeSet::new();
    let mut queue = std::collections::VecDeque::new();
    visited.insert(root);
    queue.push_back(root);
    while let Some(pid) = queue.pop_front() {
        let Ok(tasks) = fs::read_dir(format!("/proc/{pid}/task")) else {
            continue;
        };
        for entry in tasks.flatten() {
            let children_path = entry.path().join("children");
            let Ok(children) = fs::read_to_string(children_path) else {
                continue;
            };
            for tok in children.split_whitespace() {
                if let Ok(child_pid) = tok.parse::<u32>()
                    && visited.insert(child_pid)
                {
                    result.push(child_pid);
                    queue.push_back(child_pid);
                }
            }
        }
    }
    result
}

fn resolve_effective_caller_pid(ctx: &PortalContext, caller_pid: u32) -> u32 {
    if is_descendant_of(caller_pid, ctx.runner_pid) {
        return caller_pid;
    }

    let host_userns = fs::read_link("/proc/self/ns/user").ok();
    let runner_userns = fs::read_link(format!("/proc/{}/ns/user", ctx.runner_pid)).ok();
    let runner_u1 = fs::read_link(format!("/proc/{}/root/run/.userns", ctx.runner_pid)).ok();
    let runner_mntns = fs::read_link(format!("/proc/{}/ns/mnt", ctx.runner_pid)).ok();
    let mut candidates = collect_descendants_bfs(ctx.runner_pid);
    if let Ok(cg) = env::var("MY_CGROUP") {
        let mut inside: Vec<i32> =
            read_pids_from_file(&PathBuf::from(format!("{cg}/inside/cgroup.procs")))
                .into_iter()
                .collect();
        inside.sort_unstable();
        for p in inside {
            if let Ok(pu) = u32::try_from(p)
                && pu != ctx.runner_pid
                && !candidates.contains(&pu)
            {
                candidates.push(pu);
            }
        }
    }

    let mut fallback: Option<u32> = None;
    for pid in candidates {
        let p_userns = fs::read_link(format!("/proc/{pid}/ns/user")).ok();
        let comm = fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
        let name = comm.trim();
        let is_init_daemon =
            runner_u1.is_some() && runner_userns != runner_u1 && p_userns == runner_u1;
        if p_userns.is_none()
            || p_userns == host_userns
            || is_init_daemon
            || matches!(
                name,
                "bwrap"
                    | "sb-executor"
                    | "sing-box"
                    | "xwayland-satell"
                    | ".xwayland-satel"
                    | "Xwayland"
                    | "rust-bridge"
            )
        {
            continue;
        }
        let p_mntns = fs::read_link(format!("/proc/{pid}/ns/mnt")).ok();
        if p_mntns.is_some() && p_mntns != runner_mntns {
            return pid;
        }
        if fallback.is_none() {
            fallback = Some(pid);
        }
    }
    fallback.unwrap_or(ctx.runner_pid)
}

fn build_spawn_env(
    ctx: &PortalContext,
    req: &PortalSpawnReq,
    eff_pid: u32,
) -> Vec<(String, String)> {
    let mut map = BTreeMap::new();
    let is_sandbox = (req.flags & FLATPAK_SPAWN_SANDBOX) != 0;
    if (req.flags & FLATPAK_SPAWN_CLEAR_ENV) == 0
        && let Ok(bytes) = fs::read(format!("/proc/{eff_pid}/environ"))
    {
        for entry in bytes.split(|&b| b == 0) {
            if let Ok(s) = std::str::from_utf8(entry)
                && let Some((k, v)) = s.split_once('=')
            {
                if k == "LD_PRELOAD" {
                    continue;
                }
                if is_sandbox {
                    let allow_disp = (req.sandbox_flags & FLATPAK_SANDBOX_SHARE_DISPLAY) != 0;
                    let allow_snd = (req.sandbox_flags & FLATPAK_SANDBOX_SHARE_SOUND) != 0;
                    let allow_dbus = (req.sandbox_flags & FLATPAK_SANDBOX_ALLOW_DBUS) != 0;
                    if (!allow_disp && (k == "DISPLAY" || k == "WAYLAND_DISPLAY"))
                        || (!allow_snd && (k == "PULSE_SERVER" || k == "PULSE_COOKIE"))
                        || (!allow_dbus && k == "DBUS_SESSION_BUS_ADDRESS")
                    {
                        continue;
                    }
                }
                map.insert(k.to_string(), v.to_string());
            }
        }
    }
    for key in &req.unset_env {
        map.remove(key);
    }
    for entry in &req.envs {
        if let Some((k, v)) = entry.split_once('=') {
            map.insert(k.to_string(), v.to_string());
        }
    }
    map.insert("SB_SANDBOX".into(), ctx.cfg.app_id.clone());
    map.into_iter().collect()
}

fn alloc_high_fd(raw: RawFd, high_next: &mut i32, remaps: &mut Vec<(RawFd, i32)>) -> String {
    let target = *high_next;
    *high_next += 1;
    remaps.push((raw, target));
    target.to_string()
}

fn setup_usr_fd_mounts(
    cmd: &mut Command,
    ctx: &PortalContext,
    usr_fd: RawFd,
    no_network: bool,
    owned: &mut Vec<OwnedFd>,
    remaps: &mut Vec<(RawFd, i32)>,
    high_next: &mut i32,
) {
    let usr_proc = format!("/proc/self/fd/{usr_fd}");
    let usr_arg = alloc_high_fd(usr_fd, high_next, remaps);
    cmd.arg("--ro-bind-fd").arg(usr_arg).arg("/usr");

    for sub in ["bin", "lib", "lib32", "lib64", "sbin"] {
        if Path::new(&format!("{usr_proc}/{sub}")).exists() {
            cmd.arg("--symlink")
                .arg(format!("usr/{sub}"))
                .arg(format!("/{sub}"));
        }
    }

    let skip = [
        "passwd",
        "group",
        "machine-id",
        "resolv.conf",
        "host.conf",
        "hosts",
        "gai.conf",
        "localtime",
        "timezone",
        "pkcs11",
    ];
    let etc_dir = format!("{usr_proc}/etc");
    if let Ok(entries) = fs::read_dir(&etc_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if skip.contains(&name_str.as_ref()) {
                continue;
            }
            let p = entry.path();
            let dest = format!("/etc/{name_str}");
            if let Ok(target) = fs::read_link(&p) {
                cmd.arg("--symlink").arg(target).arg(&dest);
            } else if let Ok(c_p) = CString::new(p.as_os_str().as_bytes()) {
                let raw = unsafe { open(c_p.as_ptr(), O_PATH | O_NOFOLLOW | O_CLOEXEC) };
                if raw >= 0 {
                    let arg = alloc_high_fd(raw, high_next, remaps);
                    owned.push(unsafe { OwnedFd::from_raw_fd(raw) });
                    cmd.arg("--ro-bind-fd").arg(arg).arg(&dest);
                }
            }
        }
    }
    let has_usr_os_release = Path::new(&format!("{usr_proc}/etc/os-release")).exists()
        || Path::new(&format!("{usr_proc}/lib/os-release")).exists();
    for sys_etc in &ctx.cfg.portal_etc_paths {
        if sys_etc == "/etc/os-release" && has_usr_os_release {
            continue;
        }
        if sys_etc == "/etc/resolv.conf" {
            if no_network || ctx.cfg.network == "off" {
                continue;
            }
            if ctx.cfg.network == "sandboxed" {
                let r = ctx.paths.runtime.join("resolv.conf");
                if r.exists() {
                    cmd.arg("--ro-bind").arg(&r).arg("/etc/resolv.conf");
                    continue;
                }
            }
        }
        if Path::new(sys_etc).exists() {
            cmd.arg("--ro-bind-try").arg(sys_etc).arg(sys_etc);
        }
    }
    for sys_ro in ctx
        .cfg
        .ro_system_paths
        .iter()
        .filter(|p| {
            *p == "/etc/profiles" || (*p != "/bin" && *p != "/usr/bin" && !p.starts_with("/etc"))
        })
        .chain(
            ctx.cfg
                .gpu_ro_paths
                .iter()
                .filter(|p| !p.starts_with("/sys/")),
        )
    {
        if Path::new(sys_ro).exists() {
            cmd.arg("--ro-bind-try").arg(sys_ro).arg(sys_ro);
        }
    }
}

fn add_portal_isolated_sandbox_binds(
    cmd: &mut Command,
    ctx: &PortalContext,
    req: &PortalSpawnReq,
    home: &str,
    runtime: &str,
) {
    cmd.arg("--dir").arg(home);
    cmd.arg("--dir").arg(runtime);
    cmd.arg("--tmpfs").arg("/tmp");
    if (req.sandbox_flags & FLATPAK_SANDBOX_SHARE_SHM) != 0 {
        bind_runtime_dir_mount(
            cmd,
            resolve_runtime_dir_bind(
                ctx.cfg.shm_dir.as_deref(),
                &ctx.cfg.shm_mode,
                &ctx.paths.runtime,
                "shm",
            ),
            "/dev/shm",
        );
    }
    if (req.sandbox_flags & FLATPAK_SANDBOX_SHARE_DISPLAY) != 0 {
        if ctx.cfg.wayland_mode == "sandboxed" {
            let wd = env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "wayland-0".into());
            let wf = ctx.paths.runtime.join("wayland-secure");
            cmd.arg("--ro-bind-try")
                .arg(&wf)
                .arg(format!("{runtime}/{wd}"));
        } else if ctx.cfg.wayland_mode == "passthrough" {
            let wd = env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "wayland-0".into());
            let ws = format!("{runtime}/{wd}");
            cmd.arg("--ro-bind-try").arg(&ws).arg(&ws);
        }
        if ctx.cfg.x11_mode == "dir"
            && let Some(ref xdir) = ctx.cfg.x11_dir
        {
            cmd.arg("--ro-bind-try").arg(xdir).arg("/tmp/.X11-unix");
        } else if ctx.cfg.x11_mode == "passthrough" {
            cmd.arg("--ro-bind-try")
                .arg("/tmp/.X11-unix")
                .arg("/tmp/.X11-unix");
        } else if ctx.cfg.x11_mode == "sandboxed" {
            let x11_dir = if ctx.cfg.wayland_mode == "off" {
                ctx.paths.xwayland_x11_dir.clone()
            } else {
                ctx.paths.runtime.join("tmp/.X11-unix")
            };
            if x11_dir.exists() {
                cmd.arg("--ro-bind-try").arg(&x11_dir).arg("/tmp/.X11-unix");
            }
        }
    }
    if (req.sandbox_flags & FLATPAK_SANDBOX_SHARE_SOUND) != 0 {
        add_audio_display_binds(cmd, &ctx.cfg, runtime, &ctx.paths.runtime);
    }
    if (req.sandbox_flags & FLATPAK_SANDBOX_SHARE_GPU) != 0
        && (ctx.cfg.subsystems & SUBSYS_GPU) != 0
    {
        add_gpu_binds(cmd, &ctx.cfg);
    }
    if (req.sandbox_flags & FLATPAK_SANDBOX_ALLOW_DBUS) != 0 {
        add_session_dbus_binds(cmd, &ctx.cfg, runtime, &ctx.paths.runtime, false);
    }
    if (req.sandbox_flags & FLATPAK_SANDBOX_SHARE_INPUT) != 0
        && (ctx.cfg.subsystems & SUBSYS_GAMEPAD) != 0
    {
        add_gamepad_binds(cmd, &ctx.cfg);
    }
}

fn add_portal_sandbox_binds(cmd: &mut Command, ctx: &PortalContext, req: &PortalSpawnReq) {
    let home = env::var("HOME").unwrap_or_else(|_| "/home/user".into());
    let runtime = env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/run/user/1000".into());
    if (req.flags & FLATPAK_SPAWN_SANDBOX) != 0 {
        add_portal_isolated_sandbox_binds(cmd, ctx, req, &home, &runtime);
        return;
    }

    cmd.arg("--bind-try").arg(&ctx.paths.home).arg(&home);
    cmd.arg("--bind-try").arg(&ctx.paths.runtime).arg(&runtime);
    if req.usr_fd.is_some() {
        cmd.arg("--tmpfs")
            .arg(format!("{runtime}/pressure-vessel"))
            .arg("--dir")
            .arg(format!("{runtime}/pressure-vessel/ldso"));
        let host_ldso = ctx.paths.runtime.join("pressure-vessel/ldso");
        for name in ["runtime-ld.so.conf", "runtime-ld.so.cache"] {
            if let Ok(target) = fs::read_link(host_ldso.join(name)) {
                cmd.arg("--symlink")
                    .arg(target)
                    .arg(format!("{runtime}/pressure-vessel/ldso/{name}"));
            }
        }
    }
    let xdg_config = env::var("XDG_CONFIG_HOME").unwrap_or_else(|_| format!("{home}/.config"));
    let xdg_data = env::var("XDG_DATA_HOME").unwrap_or_else(|_| format!("{home}/.local/share"));
    add_user_theme_binds(cmd, &ctx.cfg, &home, &xdg_config, &xdg_data);
    add_custom_bind_flags(cmd, &ctx.cfg, req.usr_fd.is_some(), false);
    add_shared_runtime_binds(cmd, &ctx.cfg, &ctx.paths.runtime);
    add_sesatt_doc_mime_binds(cmd, &ctx.cfg, &runtime, &xdg_config);
    add_subsystem_binds(cmd, &ctx.cfg, &runtime, &ctx.paths.runtime);
    add_session_and_system_dbus_binds(cmd, &ctx.cfg, &runtime, &ctx.paths.runtime, false);
    for arg in &ctx.cfg.bwrap_extra_args {
        cmd.arg(arg);
    }
}

fn add_portal_exposed_items(
    cmd: &mut Command,
    ctx: &PortalContext,
    req: &PortalSpawnReq,
    owned: &mut Vec<OwnedFd>,
    remaps: &mut Vec<(RawFd, i32)>,
    high_next: &mut i32,
) -> Result<(), String> {
    let base_sandbox_dir = ctx
        .paths
        .home
        .parent()
        .unwrap_or(&ctx.paths.runtime)
        .join("sandbox");

    for (rel, rw) in req
        .sandbox_expose
        .iter()
        .map(|s| (s, true))
        .chain(req.sandbox_expose_ro.iter().map(|s| (s, false)))
    {
        if rel.is_empty() || rel == "." || rel.contains('/') || rel.contains("..") {
            return Err(format!("invalid sandbox-expose item '{rel}'"));
        }
        let host_item = base_sandbox_dir.join(rel);
        let Ok(c_item) = CString::new(host_item.as_os_str().as_bytes()) else {
            return Err(format!("invalid sandbox-expose item '{rel}'"));
        };
        let raw = unsafe { open(c_item.as_ptr(), O_PATH | O_NOFOLLOW | O_CLOEXEC) };
        if raw < 0 {
            if std::io::Error::last_os_error().raw_os_error() == Some(2) {
                continue;
            }
            return Err(format!("failed to open sandbox-expose item '{rel}'"));
        }
        let host_fd = unsafe { OwnedFd::from_raw_fd(raw) };
        let dup = unsafe { fcntl(host_fd.as_raw_fd(), F_DUPFD_CLOEXEC, 0) };
        if dup < 0 {
            return Err(format!("failed to inspect sandbox-expose item '{rel}'"));
        }
        let meta = unsafe { fs::File::from_raw_fd(dup) }
            .metadata()
            .map_err(|_| format!("failed to stat sandbox-expose item '{rel}'"))?;
        if meta.file_type().is_symlink() {
            return Err(format!("refusing symlink sandbox-expose item '{rel}'"));
        }
        let arg = alloc_high_fd(host_fd.as_raw_fd(), high_next, remaps);
        owned.push(host_fd);
        let flag = if rw { "--bind-fd" } else { "--ro-bind-fd" };
        cmd.arg(flag).arg(arg).arg(&host_item);
    }

    for (fd, rw) in req
        .expose_rw_fds
        .iter()
        .map(|f| (f.as_raw_fd(), true))
        .chain(req.expose_ro_fds.iter().map(|f| (f.as_raw_fd(), false)))
    {
        let Some((host_fd, dest)) = resolve_sandbox_fd(fd, ctx) else {
            continue;
        };
        if req.usr_fd.is_none() && (dest == "/nix/store" || dest.starts_with("/nix/store/")) {
            continue;
        }
        let arg = alloc_high_fd(host_fd.as_raw_fd(), high_next, remaps);
        owned.push(host_fd);
        let flag = if rw { "--bind-fd" } else { "--ro-bind-fd" };
        cmd.arg(flag).arg(arg).arg(dest);
    }
    Ok(())
}

fn make_seccomp_memfd(bpf: &[u8]) -> Option<OwnedFd> {
    let raw = unsafe { memfd_create(c"sb-seccomp".as_ptr(), MFD_CLOEXEC) };
    if raw < 0 {
        return None;
    }
    let mut file = unsafe { fs::File::from_raw_fd(raw) };
    if file.write_all(bpf).is_err() {
        return None;
    }
    let fd = file.into_raw_fd();
    unsafe { lseek(fd, 0, 0) };
    Some(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn open_ro_cloexec(path: &str) -> Option<OwnedFd> {
    let c_p = CString::new(path).ok()?;
    let fd = unsafe { open(c_p.as_ptr(), O_RDONLY | O_CLOEXEC) };
    if fd >= 0 {
        Some(unsafe { OwnedFd::from_raw_fd(fd) })
    } else {
        None
    }
}

struct PortalBwrapSetup {
    cmd: Command,
    owned: Vec<OwnedFd>,
    remaps: Vec<(RawFd, i32)>,
    info_r: OwnedFd,
    block_w: OwnedFd,
    u1_raw: i32,
    netns_raw: i32,
    ipcns_raw: i32,
    high_next: i32,
}

fn add_portal_ns_args(
    cmd: &mut Command,
    ctx: &PortalContext,
    req: &PortalSpawnReq,
    eff_pid: u32,
    owned: &mut Vec<OwnedFd>,
    remaps: &mut Vec<(RawFd, i32)>,
    high_next: &mut i32,
) -> (i32, i32, i32) {
    let is_sandbox = (req.flags & FLATPAK_SPAWN_SANDBOX) != 0;
    let u1_path = format!("/proc/{}/root/run/.userns", ctx.runner_pid);
    let u2_path = format!("/proc/{eff_pid}/ns/user");
    let pidns_path = format!("/proc/{eff_pid}/ns/pid");
    let netns_path = format!("/proc/{eff_pid}/ns/net");
    let ipcns_path = format!("/proc/{}/ns/ipc", ctx.runner_pid);

    let host_netns = fs::read_link("/proc/self/ns/net").ok();
    let eff_netns = fs::read_link(&netns_path).ok();
    let share_custom_net = (req.flags & FLATPAK_SPAWN_NO_NETWORK) == 0
        && eff_netns.is_some()
        && eff_netns != host_netns;

    let host_ipcns = fs::read_link("/proc/self/ns/ipc").ok();
    let runner_ipcns = fs::read_link(&ipcns_path).ok();
    let join_sandbox_ipc = !is_sandbox
        && (ctx.cfg.flags & CFG_SHARE_IPC) == 0
        && runner_ipcns.is_some()
        && runner_ipcns != host_ipcns;

    if (ctx.cfg.flags & CFG_VERBOSE) != 0 {
        safe_eprintln!(
            "[sb-run] portal eff_pid={eff_pid} caller_pid={} share_custom_net={share_custom_net} join_sandbox_ipc={join_sandbox_ipc} u1_exists={}",
            req.caller_pid,
            Path::new(&u1_path).exists()
        );
    }

    let mut preexec_u1 = -1;
    let mut preexec_net = -1;
    let mut preexec_ipc = -1;

    if (share_custom_net || join_sandbox_ipc)
        && let Some(u1) = open_ro_cloexec(&u1_path)
    {
        preexec_u1 = u1.as_raw_fd();
        let u1_id = fd_dev_ino(preexec_u1);
        owned.push(u1);
        if share_custom_net && let Some(nns) = open_ro_cloexec(&netns_path) {
            preexec_net = nns.as_raw_fd();
            owned.push(nns);
        }
        if join_sandbox_ipc && let Some(ipc) = open_ro_cloexec(&ipcns_path) {
            preexec_ipc = ipc.as_raw_fd();
            owned.push(ipc);
        }
        if let Some(u2) = open_ro_cloexec(&u2_path)
            && fd_dev_ino(u2.as_raw_fd()) != u1_id
        {
            cmd.arg("--userns2")
                .arg(alloc_high_fd(u2.as_raw_fd(), high_next, remaps));
            owned.push(u2);
            if ctx.parent_userns_disabled {
                cmd.arg("--assert-userns-disabled");
            }
        } else if !ctx.parent_userns_disabled {
            cmd.arg("--unshare-user")
                .arg("--uid")
                .arg(libc_getuid().to_string())
                .arg("--gid")
                .arg(libc_getgid().to_string());
        }
    } else if let Some(u1) = open_ro_cloexec(&u1_path) {
        let u1_id = fd_dev_ino(u1.as_raw_fd());
        cmd.arg("--userns")
            .arg(alloc_high_fd(u1.as_raw_fd(), high_next, remaps));
        owned.push(u1);
        if let Some(u2) = open_ro_cloexec(&u2_path)
            && fd_dev_ino(u2.as_raw_fd()) != u1_id
        {
            cmd.arg("--userns2")
                .arg(alloc_high_fd(u2.as_raw_fd(), high_next, remaps));
            owned.push(u2);
        }
        if ctx.parent_userns_disabled {
            cmd.arg("--assert-userns-disabled");
        }
    }

    if (req.flags & FLATPAK_SPAWN_NO_NETWORK) != 0 {
        cmd.arg("--unshare-net");
    }
    if is_sandbox && (ctx.cfg.flags & CFG_SHARE_IPC) == 0 {
        cmd.arg("--unshare-ipc");
    }

    let host_pidns = fs::read_link("/proc/self/ns/pid").ok();
    let eff_pidns = fs::read_link(&pidns_path).ok();
    if eff_pidns.is_some()
        && eff_pidns != host_pidns
        && let Some(pns) = open_ro_cloexec(&pidns_path)
    {
        cmd.arg("--pidns")
            .arg(alloc_high_fd(pns.as_raw_fd(), high_next, remaps));
        owned.push(pns);
    }
    if (req.flags & FLATPAK_SPAWN_EXPOSE_PIDS) != 0 || is_sandbox {
        cmd.arg("--unshare-pid");
    }
    cmd.arg("--unshare-uts")
        .arg("--unshare-cgroup-try")
        .arg("--proc")
        .arg("/proc")
        .arg("--dev")
        .arg("/dev");

    (preexec_u1, preexec_net, preexec_ipc)
}

fn add_parent_usr_mounts(
    cmd: &mut Command,
    eff_pid: u32,
    owned: &mut Vec<OwnedFd>,
    remaps: &mut Vec<(RawFd, i32)>,
    high_next: &mut i32,
) {
    let mut best_root: Option<String> = None;
    let mut glibc_etcs: Vec<String> = Vec::new();
    if let Ok(mi) = fs::read_to_string(format!("/proc/{eff_pid}/mountinfo")) {
        for line in mi.lines() {
            let fields: Vec<&str> = line.split(' ').collect();
            if fields.len() < 5 {
                continue;
            }
            if fields[4] == "/usr" {
                best_root = Some(fields[3].to_string());
            } else if fields[3] == "/"
                && fields[4].starts_with("/nix/store/")
                && fields[4].ends_with("/etc")
                && fields[4].contains("-glibc-")
                && !glibc_etcs.iter().any(|p| p == fields[4])
            {
                glibc_etcs.push(fields[4].to_string());
            }
        }
    }

    for g_etc in glibc_etcs {
        cmd.arg("--tmpfs")
            .arg(&g_etc)
            .arg("--symlink")
            .arg("/etc/ld.so.conf")
            .arg(format!("{g_etc}/ld.so.conf"))
            .arg("--symlink")
            .arg("/etc/ld.so.cache")
            .arg(format!("{g_etc}/ld.so.cache"));
        let rpc = format!("{g_etc}/rpc");
        if Path::new(&rpc).exists() {
            cmd.arg("--ro-bind").arg(&rpc).arg(&rpc);
        }
        cmd.arg("--remount-ro").arg(&g_etc);
    }

    let Ok(parent_usr_raw) = open_ro_path(&format!("/proc/{eff_pid}/root/usr")) else {
        return;
    };
    let expected = fd_dev_ino(parent_usr_raw.as_raw_fd());

    let mut candidates = Vec::new();
    if let Some(root) = best_root {
        if root.starts_with("/store/") {
            candidates.push(format!("/nix{root}"));
        } else if root == "/" {
            candidates.push("/usr".into());
        } else {
            candidates.push(root);
        }
    }
    candidates.push("/usr".into());

    let host_usr = expected.and_then(|exp| {
        candidates
            .into_iter()
            .find_map(|c| open_matching_inode(&c, exp))
    });
    let Some(host_fd) = host_usr else {
        return;
    };
    let proc_path = format!("/proc/self/fd/{}", host_fd.as_raw_fd());
    let arg = alloc_high_fd(host_fd.as_raw_fd(), high_next, remaps);
    cmd.arg("--ro-bind-fd").arg(arg).arg("/run/parent/usr");
    for sub in ["bin", "lib", "lib32", "lib64", "sbin", "etc"] {
        if Path::new(&format!("{proc_path}/{sub}")).exists() {
            cmd.arg("--symlink")
                .arg(format!("usr/{sub}"))
                .arg(format!("/run/parent/{sub}"));
        }
    }
    owned.push(host_fd);
}

fn open_ro_path(path: &str) -> Result<OwnedFd, std::io::Error> {
    let c_p = CString::new(path).map_err(|_| std::io::Error::from_raw_os_error(22))?;
    let raw = unsafe { open(c_p.as_ptr(), O_PATH | O_CLOEXEC) };
    if raw >= 0 {
        Ok(unsafe { OwnedFd::from_raw_fd(raw) })
    } else {
        Err(std::io::Error::last_os_error())
    }
}

fn add_portal_rootfs_and_metadata(
    cmd: &mut Command,
    ctx: &PortalContext,
    req: &PortalSpawnReq,
    owned: &mut Vec<OwnedFd>,
    remaps: &mut Vec<(RawFd, i32)>,
    high_next: &mut i32,
) -> Result<(), String> {
    let portal_net = if (req.flags & FLATPAK_SPAWN_NO_NETWORK) != 0 {
        "off"
    } else {
        ctx.cfg.network.as_str()
    };
    let resolv = (portal_net == "sandboxed").then(|| ctx.paths.runtime.join("resolv.conf"));
    if let Some(ref ufd) = req.usr_fd {
        let (host_ufd, _) = resolve_sandbox_fd(ufd.as_raw_fd(), ctx)
            .ok_or_else(|| "unable to resolve usr-fd on host".to_string())?;
        let raw = host_ufd.as_raw_fd();
        owned.push(host_ufd);
        setup_usr_fd_mounts(
            cmd,
            ctx,
            raw,
            (req.flags & FLATPAK_SPAWN_NO_NETWORK) != 0,
            owned,
            remaps,
            high_next,
        );
        add_parent_usr_mounts(cmd, ctx.runner_pid, owned, remaps, high_next);
    } else {
        let fhs_etc = ctx.paths.runtime.join("fhs-etc");
        add_system_and_fhs_binds(
            cmd,
            &ctx.cfg,
            None,
            Some(&fhs_etc),
            portal_net,
            resolv.as_deref(),
        );
        if ctx.cfg.fhs_env.is_none() {
            if let Some(ref r) = resolv
                && r.exists()
            {
                cmd.arg("--ro-bind").arg(r).arg("/etc/resolv.conf");
            } else if portal_net == "singbox" && Path::new("/etc/resolv.conf").exists() {
                cmd.arg("--ro-bind-try")
                    .arg("/etc/resolv.conf")
                    .arg("/etc/resolv.conf");
            }
        }
    }
    if let Some(ref afd) = req.app_fd {
        let (host_afd, _) = resolve_sandbox_fd(afd.as_raw_fd(), ctx)
            .ok_or_else(|| "unable to resolve app-fd on host".to_string())?;
        cmd.arg("--ro-bind-fd")
            .arg(alloc_high_fd(host_afd.as_raw_fd(), high_next, remaps))
            .arg("/app");
        owned.push(host_afd);
    } else if (req.flags & FLATPAK_SPAWN_EMPTY_APP) != 0 {
        cmd.arg("--dir").arg("/app");
    }

    add_portal_sandbox_binds(cmd, ctx, req);
    cmd.arg("--ro-bind")
        .arg(&ctx.sandbox_marker_path)
        .arg("/.sb-sandbox");
    if (ctx.cfg.flags & CFG_FLATPAK_INFO) != 0 {
        cmd.arg("--ro-bind")
            .arg(&ctx.flatpak_info_path)
            .arg("/.flatpak-info");
    }
    if (ctx.cfg.flags & (CFG_FLATPAK_INFO | CFG_FLATPAK_PORTAL)) != 0 {
        let run_host = ctx.paths.runtime.join("run-host");
        if run_host.is_dir() {
            cmd.arg("--ro-bind").arg(&run_host).arg("/run/host");
        }
    }
    add_portal_exposed_items(cmd, ctx, req, owned, remaps, high_next)
}

fn prepare_portal_bwrap(
    ctx: &PortalContext,
    req: &PortalSpawnReq,
    eff_pid: u32,
) -> Result<PortalBwrapSetup, String> {
    let (info_r, info_w) =
        try_cloexec_pipe().ok_or_else(|| "failed to create info pipe".to_string())?;
    let (block_r, block_w) =
        try_cloexec_pipe().ok_or_else(|| "failed to create block pipe".to_string())?;

    let mut owned: Vec<OwnedFd> = Vec::new();
    let mut remaps: Vec<(RawFd, i32)> = Vec::new();
    let max_dest = req.fds.iter().map(|(d, _)| *d).max().unwrap_or(2);
    let max_req_src = req
        .fds
        .iter()
        .map(|(_, f)| f.as_raw_fd())
        .max()
        .unwrap_or(2);
    let mut high_next = max_dest.max(max_req_src).max(63) + 64;

    let mut cmd = Command::new(&ctx.cfg.bwrap_bin);
    cmd.stdin(Stdio::null());
    if (ctx.cfg.flags & CFG_VERBOSE) == 0 {
        cmd.stdout(Stdio::null()).stderr(Stdio::null());
    }
    cmd.arg("--block-fd").arg(alloc_high_fd(
        block_r.as_raw_fd(),
        &mut high_next,
        &mut remaps,
    ));
    cmd.arg("--info-fd").arg(alloc_high_fd(
        info_w.as_raw_fd(),
        &mut high_next,
        &mut remaps,
    ));
    owned.push(block_r);
    owned.push(info_w);

    let (u1_raw, netns_raw, ipcns_raw) = add_portal_ns_args(
        &mut cmd,
        ctx,
        req,
        eff_pid,
        &mut owned,
        &mut remaps,
        &mut high_next,
    );
    add_portal_rootfs_and_metadata(&mut cmd, ctx, req, &mut owned, &mut remaps, &mut high_next)?;

    cmd.arg("--clearenv");
    for (k, v) in build_spawn_env(ctx, req, eff_pid) {
        cmd.arg("--setenv").arg(k).arg(v);
    }
    if !req.cwd.is_empty() {
        cmd.arg("--chdir").arg(&req.cwd);
    }
    if req.argv.is_empty() {
        return Err("portal spawn requires non-empty argv".into());
    }
    if let (Some(bpf), Some(sock_path)) = (&ctx.seccomp_bpf, &ctx.seccomp_sock_path) {
        let mfd =
            make_seccomp_memfd(bpf).ok_or_else(|| "failed to create seccomp memfd".to_string())?;
        let stream = UnixStream::connect(sock_path)
            .map_err(|e| format!("failed to connect seccomp socket: {e}"))?;
        let stream_fd = OwnedFd::from(stream);
        cmd.arg("--ro-bind")
            .arg(&ctx.cfg.executor_path)
            .arg("/.sb-executor");
        let bpf_arg = alloc_high_fd(mfd.as_raw_fd(), &mut high_next, &mut remaps);
        let sock_arg = alloc_high_fd(stream_fd.as_raw_fd(), &mut high_next, &mut remaps);
        owned.push(mfd);
        owned.push(stream_fd);
        cmd.arg("--")
            .arg("/.sb-executor")
            .arg("--seccomp-exec")
            .arg(bpf_arg)
            .arg(sock_arg)
            .arg("--");
    } else {
        if let Some(ref bpf) = ctx.seccomp_bpf
            && let Some(mfd) = make_seccomp_memfd(bpf)
        {
            cmd.arg("--seccomp")
                .arg(alloc_high_fd(mfd.as_raw_fd(), &mut high_next, &mut remaps));
            owned.push(mfd);
        }
        cmd.arg("--");
    }

    for a in &req.argv {
        cmd.arg(a);
    }

    Ok(PortalBwrapSetup {
        cmd,
        owned,
        remaps,
        info_r,
        block_w,
        u1_raw,
        netns_raw,
        ipcns_raw,
        high_next,
    })
}

fn safe_dup2_pairs(pairs: &[(i32, i32)], scratch_start: i32) -> std::io::Result<i32> {
    let mut work: Vec<(i32, i32)> = pairs.to_vec();
    let mut scratch = scratch_start;
    for idx in 0..work.len() {
        let to_fd = work[idx].0;
        for item in work.iter_mut().skip(idx + 1) {
            if item.1 == to_fd {
                let tmp = unsafe { fcntl(item.1, F_DUPFD_CLOEXEC, scratch) };
                if tmp < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                scratch = tmp + 1;
                item.1 = tmp;
            }
        }
    }
    for &(to_fd, from_fd) in &work {
        if from_fd != to_fd && unsafe { libc_dup2(from_fd, to_fd) } < 0 {
            return Err(std::io::Error::last_os_error());
        }
        unsafe { fcntl(to_fd, F_SETFD, 0) };
    }
    Ok(scratch)
}

fn spawn_portal_bwrap(
    ctx: &PortalContext,
    req: PortalSpawnReq,
) -> Result<(u32, Child, i32, u32), String> {
    verify_caller_sandbox(req.caller_pid, &ctx.cfg.app_id)?;
    let eff_pid = resolve_effective_caller_pid(ctx, req.caller_pid);
    let caller_depth = read_proc_nspid(eff_pid).len();
    let mut setup = prepare_portal_bwrap(ctx, &req, eff_pid)?;

    let child_fd_pairs: Vec<(i32, i32)> =
        req.fds.iter().map(|(d, f)| (*d, f.as_raw_fd())).collect();
    let remaps: Vec<(i32, i32)> = setup.remaps.drain(..).map(|(s, d)| (d, s)).collect();
    let max_remap = remaps.iter().map(|&(d, s)| d.max(s)).max().unwrap_or(0);
    let scratch_base = setup.high_next.max(max_remap) + 64;
    let u1_raw = setup.u1_raw;
    let netns_raw = setup.netns_raw;
    let ipcns_raw = setup.ipcns_raw;
    let is_sandbox = (req.flags & FLATPAK_SPAWN_SANDBOX) != 0;
    let use_landlock = (ctx.cfg.flags & CFG_LANDLOCK) != 0
        && (is_sandbox
            || ((ctx.cfg.flags & CFG_SHARE_PID) != 0
                && (req.flags & FLATPAK_SPAWN_EXPOSE_PIDS) == 0));

    unsafe {
        setup.cmd.pre_exec(move || {
            restore_child_signals_pre_exec();
            if u1_raw >= 0 && setns(u1_raw, CLONE_NEWUSER) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            if netns_raw >= 0 && setns(netns_raw, CLONE_NEWNET) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            if ipcns_raw >= 0 && setns(ipcns_raw, CLONE_NEWIPC) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            let next_scratch = safe_dup2_pairs(&remaps, scratch_base)?;
            let _ = safe_dup2_pairs(&child_fd_pairs, next_scratch)?;
            if use_landlock {
                apply_landlock_signal_scoping();
            }
            Ok(())
        });
    }

    let child = setup
        .cmd
        .spawn()
        .map_err(|e| format!("failed to spawn portal bwrap: {e}"))?;
    drop(setup.owned);
    drop(req.usr_fd);
    drop(req.app_fd);
    drop(req.expose_rw_fds);
    drop(req.expose_ro_fds);
    drop(req.fds);

    let data = read_info_fd_data(setup.info_r.into_raw_fd());
    let Some(child_pid) = parse_child_pid_from_info(&data) else {
        let mut child = child;
        let _ = child.kill();
        let _ = child.wait();
        return Err("portal bwrap failed before reporting child-pid".into());
    };
    if let Ok(cg) = env::var("MY_CGROUP") {
        let _ = fs::write(
            format!("{cg}/inside/cgroup.procs"),
            format!("{child_pid}\n"),
        );
    }
    let mut block_file = unsafe { fs::File::from_raw_fd(setup.block_w.into_raw_fd()) };
    let _ = block_file.write_all(b"1");
    drop(block_file);
    let relpid = if (req.flags & FLATPAK_SPAWN_NOTIFY_START) != 0 {
        resolve_relpid(child_pid, caller_depth)
    } else {
        0
    };
    let pidfd = pidfd_open(i32::try_from(child.id()).unwrap_or(0)).unwrap_or(-1);

    Ok((child_pid, child, pidfd, relpid))
}

fn write_portal_event(stream: &mut UnixStream, kind: u8, pid: u32, val: u32) {
    let mut buf = [0u8; 9];
    buf[0] = kind;
    buf[1..5].copy_from_slice(&pid.to_le_bytes());
    buf[5..9].copy_from_slice(&val.to_le_bytes());
    let _ = stream.write_all(&buf);
    let _ = stream.flush();
}

fn send_portal_err(stream: &mut UnixStream, msg: &str) {
    let bytes = msg.as_bytes();
    let mut err_buf = Vec::with_capacity(5 + bytes.len());
    err_buf.push(0);
    err_buf.extend_from_slice(&u32::try_from(bytes.len()).unwrap_or(0).to_le_bytes());
    err_buf.extend_from_slice(bytes);
    let _ = stream.write_all(&err_buf);
}

fn handle_portal_connection(
    mut stream: UnixStream,
    ctx: &PortalContext,
    epoll: &Epoll,
    children: &mut HashMap<u32, PortalChild>,
    pidfd_to_pid: &mut HashMap<i32, u32>,
    client_to_pid: &mut HashMap<i32, u32>,
) {
    let Ok((body, fds)) = recv_portal_packet(&mut stream) else {
        return;
    };
    if body.is_empty() {
        return;
    }
    match body[0] {
        PORTAL_OP_SPAWN => match parse_spawn_request(&body[1..], fds) {
            Ok(req) => {
                let notify_start = (req.flags & FLATPAK_SPAWN_NOTIFY_START) != 0;
                let watch_bus = (req.flags & FLATPAK_SPAWN_WATCH_BUS) != 0;
                match spawn_portal_bwrap(ctx, req) {
                    Ok((pid, child, pidfd, relpid)) => {
                        let mut ack = [0u8; 5];
                        ack[0] = 1;
                        ack[1..5].copy_from_slice(&pid.to_le_bytes());
                        let _ = stream.write_all(&ack);
                        let _ = stream.flush();
                        if notify_start {
                            write_portal_event(&mut stream, PORTAL_EVT_STARTED, pid, relpid);
                        }
                        let cfd = stream.as_raw_fd();
                        if pidfd >= 0 && epoll.add(pidfd) {
                            pidfd_to_pid.insert(pidfd, pid);
                        }
                        if epoll.add(cfd) {
                            client_to_pid.insert(cfd, pid);
                        }
                        children.insert(
                            pid,
                            PortalChild {
                                pid,
                                child,
                                pidfd,
                                client_stream: stream,
                                watch_bus,
                            },
                        );
                    }
                    Err(msg) => send_portal_err(&mut stream, &msg),
                }
            }
            Err(msg) => send_portal_err(&mut stream, &msg),
        },
        PORTAL_OP_SIGNAL if body.len() >= 10 => {
            let pid = u32::from_le_bytes([body[1], body[2], body[3], body[4]]);
            let sig = u32::from_le_bytes([body[5], body[6], body[7], body[8]]);
            let to_pg = body[9] != 0;
            let res: i32 = if let (Some(pc), Ok(pid_i), Ok(sig_i)) =
                (children.get(&pid), i32::try_from(pid), i32::try_from(sig))
            {
                let _ = pc;
                let r = unsafe { kill(if to_pg { -pid_i } else { pid_i }, sig_i) };
                if r == 0 { 0 } else { -1 }
            } else {
                -1
            };
            let _ = stream.write_all(&res.to_le_bytes());
        }
        _ => {}
    }
}

fn remove_portal_child(
    pid: u32,
    epoll: &Epoll,
    children: &mut HashMap<u32, PortalChild>,
    pidfd_to_pid: &mut HashMap<i32, u32>,
    client_to_pid: &mut HashMap<i32, u32>,
    kill_it: bool,
) {
    let Some(mut pc) = children.remove(&pid) else {
        return;
    };
    let cfd = pc.client_stream.as_raw_fd();
    client_to_pid.remove(&cfd);
    epoll_del_only(epoll.0, cfd);
    if pc.pidfd >= 0 {
        pidfd_to_pid.remove(&pc.pidfd);
        epoll.del_and_close(pc.pidfd);
    }
    if kill_it {
        if let Ok(p_i) = i32::try_from(pc.pid) {
            unsafe { kill(-p_i, 9) };
        }
        let _ = pc.child.kill();
    }
    let wait_status = pc.child.wait().map_or(0, |s| s.into_raw().cast_unsigned());
    if !kill_it {
        write_portal_event(
            &mut pc.client_stream,
            PORTAL_EVT_EXITED,
            pc.pid,
            wait_status,
        );
    }
}

fn epoll_del_only(epfd: i32, fd: i32) {
    unsafe { epoll_ctl(epfd, EPOLL_CTL_DEL, fd, std::ptr::null_mut()) };
}

fn run_portal_loop(listener: &UnixListener, stop_raw: i32, ctx: &PortalContext) {
    let Some(epoll) = Epoll::new() else {
        return;
    };
    let listen_fd = listener.as_raw_fd();
    epoll.add(listen_fd);
    epoll.add(stop_raw);

    let mut children: HashMap<u32, PortalChild> = HashMap::new();
    let mut pidfd_to_pid: HashMap<i32, u32> = HashMap::new();
    let mut client_to_pid: HashMap<i32, u32> = HashMap::new();
    let mut events = [EpollEvent { events: 0, data: 0 }; 32];
    let mut stopping = false;

    while !stopping {
        let n = match epoll.wait(&mut events, -1) {
            Ok(n) => n,
            Err(4) => continue,
            Err(_) => break,
        };
        for ev in &events[..n] {
            let Ok(fd) = i32::try_from(ev.data) else {
                continue;
            };
            if fd == stop_raw {
                stopping = true;
                break;
            }
            if fd == listen_fd {
                while let Ok((s, _)) = listener.accept() {
                    handle_portal_connection(
                        s,
                        ctx,
                        &epoll,
                        &mut children,
                        &mut pidfd_to_pid,
                        &mut client_to_pid,
                    );
                }
                continue;
            }
            if let Some(&pid) = pidfd_to_pid.get(&fd) {
                remove_portal_child(
                    pid,
                    &epoll,
                    &mut children,
                    &mut pidfd_to_pid,
                    &mut client_to_pid,
                    false,
                );
                continue;
            }
            if let Some(&pid) = client_to_pid.get(&fd) {
                let mut byte = [0u8; 1];
                let should_kill = if let Some(pc) = children.get_mut(&pid) {
                    let r = unsafe { read(fd, byte.as_mut_ptr().cast(), 1) };
                    (r == 1 && byte[0] == PORTAL_OP_KILL) || (r <= 0 && pc.watch_bus)
                } else {
                    false
                };
                if should_kill {
                    remove_portal_child(
                        pid,
                        &epoll,
                        &mut children,
                        &mut pidfd_to_pid,
                        &mut client_to_pid,
                        true,
                    );
                } else {
                    client_to_pid.remove(&fd);
                    epoll_del_only(epoll.0, fd);
                }
            }
        }
    }
}

fn start_flatpak_portal(
    cfg: &SandboxConfig,
    paths: &SandboxPaths,
    runner_pid: u32,
    seccomp_bpf: Option<Vec<u8>>,
    has_seccomp_mon: bool,
) -> Option<FlatpakPortalHandle> {
    if (cfg.flags & CFG_FLATPAK_PORTAL) == 0 {
        return None;
    }
    let sock_path = &paths.flatpak_portal_sock;
    let _ = fs::remove_file(sock_path);
    let listener = UnixListener::bind(sock_path)
        .unwrap_or_else(|e| fail_exit(&format!("failed to bind flatpak portal socket: {e}")));
    let _ = fs::set_permissions(sock_path, fs::Permissions::from_mode(0o600));
    let _ = listener.set_nonblocking(true);

    let efd_raw = unsafe { eventfd(0, EFD_CLOEXEC | EFD_NONBLOCK) };
    if efd_raw < 0 {
        fail_exit("failed to create portal stop eventfd");
    }
    let stop_efd = unsafe { OwnedFd::from_raw_fd(efd_raw) };
    let stop_raw = stop_efd.as_raw_fd();

    let ctx = PortalContext {
        cfg: cfg.clone(),
        paths: paths.clone(),
        runner_pid,
        seccomp_bpf,
        seccomp_sock_path: has_seccomp_mon.then(|| paths.runtime.join("seccomp.sock")),
        parent_userns_disabled: !seccomp_allows_userns(cfg) && cfg.network != "singbox",
        flatpak_info_path: paths.runtime.join("flatpak-info"),
        sandbox_marker_path: paths.runtime.join(".sb-sandbox"),
    };
    let handle = thread::spawn(move || run_portal_loop(&listener, stop_raw, &ctx));
    Some(FlatpakPortalHandle {
        stop_efd,
        thread: Some(handle),
    })
}

fn parse_child_pid_from_info(buf: &[u8]) -> Option<u32> {
    let s = std::str::from_utf8(buf).ok()?;
    let idx = s.find("\"child-pid\":")?;
    let rem = s[idx + "\"child-pid\":".len()..].trim_start();
    let num_str: String = rem.chars().take_while(char::is_ascii_digit).collect();
    num_str.parse().ok()
}

fn write_bwrap_info(app_id: &str, data: &[u8]) {
    let instance_id = format!("nixpak-app-{app_id}");
    let uid = libc_getuid();
    let runtime_base = env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| format!("/run/user/{uid}"));
    let flatpak_dir = PathBuf::from(format!("{runtime_base}/.flatpak/{instance_id}"));
    let _ = fs::create_dir_all(&flatpak_dir);
    let _ = fs::write(flatpak_dir.join("bwrapinfo.json"), data);
}

fn read_info_fd_data(r_fd: i32) -> Vec<u8> {
    read_info_fd_data_interruptible(r_fd, -1, -1).unwrap_or_default()
}

fn read_info_fd_data_interruptible(
    r_fd: i32,
    sig_fd: i32,
    watchdog_fd: i32,
) -> Result<Vec<u8>, SupervisorInterrupt> {
    let mut data = Vec::new();
    let mut chunk = [0u8; 256];
    while !data.contains(&b'}') {
        if sig_fd >= 0 || watchdog_fd >= 0 {
            let mut pfds = [
                PollFd {
                    fd: r_fd,
                    events: POLLIN,
                    revents: 0,
                },
                PollFd {
                    fd: sig_fd,
                    events: POLLIN,
                    revents: 0,
                },
                PollFd {
                    fd: watchdog_fd,
                    events: POLLIN,
                    revents: 0,
                },
            ];
            let res = unsafe { poll(pfds.as_mut_ptr(), pfds.len(), -1) };
            if res < 0 {
                if std::io::Error::last_os_error().raw_os_error() == Some(EINTR) {
                    continue;
                }
                break;
            }
            if sig_fd >= 0 && (pfds[1].revents & POLLIN) != 0 {
                unsafe { close(r_fd) };
                return Err(SupervisorInterrupt::Signal(
                    read_signal_from_fd(sig_fd).unwrap_or(SIGTERM),
                ));
            }
            if watchdog_fd >= 0 && pfds[2].revents != 0 {
                unsafe { close(r_fd) };
                return Err(SupervisorInterrupt::WatchdogDied);
            }
            if pfds[0].revents == 0 {
                continue;
            }
        }
        let n = unsafe { read(r_fd, chunk.as_mut_ptr().cast(), chunk.len()) };
        if n < 0 && std::io::Error::last_os_error().raw_os_error() == Some(EINTR) {
            continue;
        }
        if n <= 0 {
            break;
        }
        if let Ok(u_len) = usize::try_from(n) {
            data.extend_from_slice(&chunk[..u_len]);
        }
    }
    unsafe { close(r_fd) };
    Ok(data)
}

fn handle_pasta_sync(
    pasta_sync_fds: Option<([i32; 2], [i32; 2])>,
    cfg: &SandboxConfig,
    sig_fd: i32,
    watchdog_fd: i32,
) -> Result<(Option<Child>, u32), SupervisorInterrupt> {
    let Some(([r_block, w_block], [r_info, w_info])) = pasta_sync_fds else {
        return Ok((None, 0));
    };
    unsafe {
        close(r_block);
        close(w_info);
    };
    let data = match read_info_fd_data_interruptible(r_info, sig_fd, watchdog_fd) {
        Ok(d) => d,
        Err(interrupt) => {
            unsafe { close(w_block) };
            return Err(interrupt);
        }
    };
    let runner_pid = parse_child_pid_from_info(&data).unwrap_or(0);
    if runner_pid > 0 {
        write_bwrap_info(&cfg.app_id, &data);
    }
    let pasta_child = if runner_pid > 0 {
        start_pasta(cfg, runner_pid)
    } else {
        None
    };
    let _ = unsafe { write(w_block, b"x".as_ptr().cast(), 1) };
    unsafe { close(w_block) };
    Ok((pasta_child, runner_pid))
}

#[derive(Clone)]
struct SandboxPaths {
    runtime: PathBuf,
    home: PathBuf,
    ipc_sock: PathBuf,
    ready_pipe: PathBuf,
    wayland_upstream_sock: PathBuf,
    xwayland_wl_sock: PathBuf,
    xwayland_x11_dir: PathBuf,
    flatpak_portal_sock: PathBuf,
}

fn prepare_sandbox_paths(cfg: &SandboxConfig) -> SandboxPaths {
    let uid = libc_getuid();
    let runtime_base = env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| format!("/run/user/{uid}"));
    let sandbox_dir = PathBuf::from(format!("{runtime_base}/.nixpak/{}", cfg.app_id));
    let sandbox_runtime = sandbox_dir.join("runtime");
    let _ = fs::create_dir_all(&sandbox_runtime);
    let mut ipc_sock = sandbox_runtime.join("ipc.sock");
    if !ipc_sock.exists() {
        let alt = PathBuf::from(format!("{runtime_base}/sb-run/{}/ipc.sock", cfg.app_id));
        if alt.exists() {
            ipc_sock = alt;
        }
    }
    let sandbox_home = resolve_sandbox_home(cfg, &runtime_base);
    let ready_pipe = sandbox_runtime.join("ready_pipe");
    let _ = fs::remove_file(&ready_pipe);
    if let Ok(c_pipe) = CString::new(ready_pipe.as_os_str().as_bytes()) {
        unsafe { mkfifo(c_pipe.as_ptr(), 0o600) };
    }
    SandboxPaths {
        runtime: sandbox_runtime,
        home: sandbox_home,
        ipc_sock,
        ready_pipe,
        wayland_upstream_sock: sandbox_dir.join("wayland-upstream.sock"),
        xwayland_wl_sock: sandbox_dir.join("wayland-xwl.sock"),
        xwayland_x11_dir: sandbox_dir.join("x11"),
        flatpak_portal_sock: sandbox_dir.join("flatpak-portal.sock"),
    }
}

fn spawn_initial_helpers(cfg: &SandboxConfig, paths: &SandboxPaths) -> HelperProcesses {
    let sandbox_runtime = &paths.runtime;
    let mut helpers = HelperProcesses::default();
    let flatpak_info_path = create_flatpak_info(sandbox_runtime, cfg);
    let sandbox_marker_path = sandbox_runtime.join(".sb-sandbox");
    let _ = fs::write(&sandbox_marker_path, format!("{}\n", cfg.app_id));

    if cfg.dbus_mode == "sandboxed" {
        let proxy_sock = sandbox_runtime.join("nixpak-bus");
        helpers.dbus_proxy =
            start_session_dbus_proxy(cfg, &proxy_sock, &flatpak_info_path, &sandbox_marker_path);
    }
    if (cfg.flags & CFG_SYSTEM_DBUS) != 0 {
        let sys_proxy_sock = sandbox_runtime.join("nixpak-system-bus");
        helpers.system_dbus_proxy = start_system_dbus_proxy(
            cfg,
            &sys_proxy_sock,
            &flatpak_info_path,
            &sandbox_marker_path,
        );
    }
    helpers.wayland_proxy = start_wayland_proxy(cfg, paths);
    helpers.xwayland_satellite = start_host_xwayland_satellite(cfg, paths);

    if cfg.network == "singbox" {
        let sb_bridge_sock = sandbox_runtime.join("sing-box.sock");
        let _ = fs::remove_file(&sb_bridge_sock);
        let mut bridge_cmd = Command::new(&cfg.rust_bridge_bin);
        bridge_cmd.args(["-r", "pass", "--address", "127.0.0.1:[1919,2121]", "-s"]);
        bridge_cmd.arg(&sb_bridge_sock);
        unsafe {
            bridge_cmd.pre_exec(|| {
                restore_child_signals_pre_exec();
                Ok(())
            });
        }
        helpers.singbox_bridge = Some(
            bridge_cmd
                .spawn()
                .unwrap_or_else(|e| fail_exit(&format!("failed to spawn rust-bridge: {e}"))),
        );
    }
    helpers
}

const SYS_LANDLOCK_CREATE_RULESET: i64 = 444;
const SYS_LANDLOCK_RESTRICT_SELF: i64 = 446;
const LANDLOCK_SCOPE_SIGNAL: u64 = 1 << 0;
const PR_SET_NO_NEW_PRIVS: i32 = 38;

#[repr(C)]
struct LandlockRulesetAttr {
    handled_access_fs: u64,
    handled_access_net: u64,
    scoped: u64,
}

fn apply_landlock_signal_scoping() {
    let attr = LandlockRulesetAttr {
        handled_access_fs: 0,
        handled_access_net: 0,
        scoped: LANDLOCK_SCOPE_SIGNAL,
    };
    let fd = unsafe {
        syscall(
            SYS_LANDLOCK_CREATE_RULESET,
            (&raw const attr as usize).cast_signed(),
            size_of::<LandlockRulesetAttr>(),
            0,
        )
    };
    if fd >= 0
        && let Ok(fd_i32) = i32::try_from(fd)
    {
        unsafe {
            let _ = prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0);
            let _ = syscall(SYS_LANDLOCK_RESTRICT_SELF, fd, 0);
            close(fd_i32);
        }
    }
}

fn systemd_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' && chars.peek() == Some(&'x') {
            chars.next();
            if let (Some(c1), Some(c2)) = (chars.next(), chars.next()) {
                let buf = [c1 as u8, c2 as u8];
                if let Ok(hex_str) = std::str::from_utf8(&buf)
                    && let Ok(byte) = u8::from_str_radix(hex_str, 16)
                {
                    out.push(byte as char);
                    continue;
                }
                out.push_str("\\x");
                out.push(c1);
                out.push(c2);
                continue;
            }
        }
        out.push(ch);
    }
    out
}

fn read_self_scope_rel_path() -> Option<String> {
    let cgroup_content = fs::read_to_string("/proc/self/cgroup").ok()?;
    let line = cgroup_content.lines().next().unwrap_or("");
    let mut rel = line.strip_prefix("0::").unwrap_or(line).trim();
    while let Some(parent) = rel.strip_suffix("/helpers") {
        rel = parent;
    }
    while let Some(parent) = rel.strip_suffix("/inside") {
        rel = parent;
    }
    (!rel.is_empty() && rel != "/").then(|| rel.to_string())
}

fn scope_matches_app(scope_str: &str, cfg: &SandboxConfig) -> bool {
    systemd_unescape(scope_str).contains(&cfg.app_id)
}

fn resolve_scope_name(cfg: &SandboxConfig) -> Option<String> {
    if let Ok(scope) = env::var("MY_SCOPE")
        && scope_matches_app(&scope, cfg)
    {
        return Some(scope);
    }
    let rel_path = read_self_scope_rel_path()?;
    let scope = Path::new(&rel_path).file_name()?.to_str()?;
    scope_matches_app(scope, cfg).then(|| scope.to_string())
}

fn ensure_app2unit_scope(cfg: &SandboxConfig) {
    if let Some(rel_path) = read_self_scope_rel_path()
        && scope_matches_app(&rel_path, cfg)
    {
        return;
    }

    let args: Vec<String> = env::args().collect();
    let current_exe = env::current_exe().unwrap_or_else(|_| PathBuf::from(&args[0]));
    let c_app2unit = CString::new(cfg.app2unit_bin.as_os_str().as_bytes())
        .unwrap_or_else(|_| fail_exit("invalid app2unit binary path"));
    let c_a = CString::new("-a").unwrap_or_else(|_| fail_exit("invalid C string"));
    let c_app_id = CString::new(cfg.app_id.as_bytes())
        .unwrap_or_else(|_| fail_exit("invalid app_id containing NUL byte"));
    let c_dashdash = CString::new("--").unwrap_or_else(|_| fail_exit("invalid C string"));
    let c_exe = CString::new(current_exe.as_os_str().as_bytes())
        .unwrap_or_else(|_| fail_exit("invalid current executable path"));

    let mut c_args = vec![c_app2unit.clone(), c_a, c_app_id.clone(), c_dashdash, c_exe];
    if (cfg.flags & CFG_VERBOSE) != 0
        && !args.iter().any(|a| a == "-v" || a == "--verbose")
        && let Ok(c_v_flag) = CString::new("-v")
    {
        c_args.push(c_v_flag);
    }
    if !args.iter().any(|a| a == "--id" || a.starts_with("--id="))
        && let Ok(c_id_flag) = CString::new("--id")
    {
        c_args.push(c_id_flag);
        c_args.push(c_app_id);
    }
    for a in &args[1..] {
        if let Ok(ca) = CString::new(a.as_bytes()) {
            c_args.push(ca);
        }
    }
    let mut c_ptrs: Vec<*const i8> = c_args.iter().map(|cs| cs.as_ptr()).collect();
    c_ptrs.push(std::ptr::null());
    unsafe { execvp(c_app2unit.as_ptr(), c_ptrs.as_ptr()) };
    fail_exit(&format!(
        "failed to execute app2unit '{}': {}",
        cfg.app2unit_bin.display(),
        std::io::Error::last_os_error()
    ));
}

fn setup_cgroup_and_scope(cfg: &SandboxConfig) {
    if let (Ok(cg), Ok(sc)) = (env::var("MY_CGROUP"), env::var("MY_SCOPE"))
        && scope_matches_app(&sc, cfg)
        && Path::new(&cg).is_dir()
    {
        return;
    }
    let Some(rel_path) = read_self_scope_rel_path().filter(|p| scope_matches_app(p, cfg)) else {
        fail_exit(&format!(
            "sb-run requires a systemd .scope matching '{}'",
            cfg.app_id
        ));
    };

    let cgroup_path = PathBuf::from(format!("/sys/fs/cgroup{rel_path}"));
    let scope_name = cgroup_path
        .file_name()
        .and_then(|n| n.to_str())
        .map_or_else(
            || fail_exit("invalid systemd .scope cgroup path"),
            String::from,
        );

    let helpers_dir = cgroup_path.join("helpers");
    let inside_dir = cgroup_path.join("inside");
    let _ = fs::create_dir_all(&helpers_dir);
    let _ = fs::create_dir_all(&inside_dir);

    for p in read_pids_from_file(&cgroup_path.join("cgroup.procs")) {
        let _ = fs::write(helpers_dir.join("cgroup.procs"), format!("{p}\n"));
    }
    let pid = unsafe { getpid() };
    let _ = fs::write(helpers_dir.join("cgroup.procs"), format!("{pid}\n"));

    if let Some(parent) = cgroup_path.parent() {
        let _ = fs::write(
            parent.join("cgroup.subtree_control"),
            "+memory +pids +cpu +io\n",
        );
    }
    let _ = fs::write(
        cgroup_path.join("cgroup.subtree_control"),
        "+memory +pids +cpu +io\n",
    );

    unsafe {
        env::set_var("MY_CGROUP", &cgroup_path);
        env::set_var("MY_SCOPE", &scope_name);
    }
}

fn ensure_start_time() {
    if env::var_os("START_TIME").is_none() {
        let now_ns = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        unsafe { env::set_var("START_TIME", now_ns.to_string()) };
    }
}

fn wait_ready_pipe_or_signal(
    ready_pipe: &Path,
    child: &Child,
    sig_fd: i32,
    watchdog_fd: i32,
) -> Result<(), SupervisorInterrupt> {
    let Ok(c_pipe) = CString::new(ready_pipe.as_os_str().as_bytes()) else {
        return Ok(());
    };
    // Open O_RDWR | O_NONBLOCK | O_CLOEXEC so open never blocks before child opens writer.
    let pipe_fd = unsafe { open(c_pipe.as_ptr(), 0x8_0802) };
    if pipe_fd < 0 {
        return Ok(());
    }
    let child_pfd = i32::try_from(child.id())
        .ok()
        .and_then(pidfd_open)
        .unwrap_or(-1);

    let mut result = Ok(());
    loop {
        let mut pfds = [
            PollFd {
                fd: pipe_fd,
                events: POLLIN,
                revents: 0,
            },
            PollFd {
                fd: child_pfd,
                events: POLLIN,
                revents: 0,
            },
            PollFd {
                fd: sig_fd,
                events: POLLIN,
                revents: 0,
            },
            PollFd {
                fd: watchdog_fd,
                events: POLLIN,
                revents: 0,
            },
        ];
        let res = unsafe { poll(pfds.as_mut_ptr(), pfds.len(), -1) };
        if res < 0 {
            if std::io::Error::last_os_error().raw_os_error() == Some(EINTR) {
                continue;
            }
            break;
        }
        if sig_fd >= 0 && (pfds[2].revents & POLLIN) != 0 {
            result = Err(SupervisorInterrupt::Signal(
                read_signal_from_fd(sig_fd).unwrap_or(SIGTERM),
            ));
            break;
        }
        if watchdog_fd >= 0 && pfds[3].revents != 0 {
            result = Err(SupervisorInterrupt::WatchdogDied);
            break;
        }
        if (pfds[0].revents & POLLIN) != 0 {
            let mut buf = [0u8; 16];
            let _ = unsafe { read(pipe_fd, buf.as_mut_ptr().cast(), buf.len()) };
            break;
        }
        if (child_pfd >= 0 && pfds[1].revents != 0) || pfds[0].revents != 0 {
            break;
        }
    }

    if child_pfd >= 0 {
        unsafe { close(child_pfd) };
    }
    unsafe { close(pipe_fd) };
    result
}

fn spawn_bwrap_session(
    cfg: &SandboxConfig,
    paths: &SandboxPaths,
    token_hex: &str,
    has_seccomp_socket: bool,
    helpers: &mut HelperProcesses,
    sig_fd: i32,
    watchdog_fd: i32,
) -> Result<(Child, u32), (Child, SupervisorInterrupt)> {
    let pasta_sync_fds = if cfg.network == "sandboxed" {
        let mut block_fds = [0i32; 2];
        let mut info_fds = [0i32; 2];
        let _ = unsafe { pipe(block_fds.as_mut_ptr()) };
        let _ = unsafe { pipe(info_fds.as_mut_ptr()) };
        Some((block_fds, info_fds))
    } else {
        None
    };
    let pasta_sync_pass = pasta_sync_fds.map(|([r_b, _], [_, w_i])| (r_b, w_i));
    let (extra_info_r, extra_info_w) = if pasta_sync_fds.is_none() {
        let mut fds = [0i32; 2];
        if unsafe { pipe(fds.as_mut_ptr()) } == 0 {
            (Some(fds[0]), Some(fds[1]))
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };

    let mut bwrap = build_bwrap_command(
        cfg,
        &paths.runtime,
        &paths.home,
        token_hex,
        BwrapLaunchOpts {
            pasta_sync: pasta_sync_pass,
            extra_info_fd: extra_info_w,
            has_seccomp: has_seccomp_socket,
        },
    );
    let child = bwrap.spawn().unwrap_or_else(|err| {
        cleanup_token_for_app(&cfg.app_id);
        fail_exit(&format!("failed to spawn bwrap: {err}"));
    });
    let extra_runner_pid = if let Some(r_fd) = extra_info_r {
        if let Some(w) = extra_info_w {
            unsafe { close(w) };
        }
        let data = match read_info_fd_data_interruptible(r_fd, sig_fd, watchdog_fd) {
            Ok(d) => d,
            Err(interrupt) => return Err((child, interrupt)),
        };
        if data.is_empty() {
            0
        } else {
            write_bwrap_info(&cfg.app_id, &data);
            parse_child_pid_from_info(&data).unwrap_or(0)
        }
    } else {
        0
    };

    let (pasta_child, pasta_runner_pid) =
        match handle_pasta_sync(pasta_sync_fds, cfg, sig_fd, watchdog_fd) {
            Ok(res) => res,
            Err(interrupt) => return Err((child, interrupt)),
        };
    helpers.pasta = pasta_child;
    let runner_pid = if pasta_runner_pid > 0 {
        pasta_runner_pid
    } else {
        extra_runner_pid
    };

    let ready_res = wait_ready_pipe_or_signal(&paths.ready_pipe, &child, sig_fd, watchdog_fd);
    let _ = fs::remove_file(&paths.ready_pipe);
    if let Err(interrupt) = ready_res {
        return Err((child, interrupt));
    }

    if let Ok(cgroup) = env::var("MY_CGROUP")
        && runner_pid > 0
    {
        let _ = fs::write(
            format!("{cgroup}/helpers/cgroup.procs"),
            format!("{runner_pid}\n"),
        );
    }

    Ok((child, runner_pid))
}

fn setup_migrator_and_handle_initial(runtime: &Path) -> UnixListener {
    let migrator_sock = runtime.join("migrator.sock");
    let _ = fs::remove_file(&migrator_sock);
    let listener = UnixListener::bind(&migrator_sock)
        .unwrap_or_else(|e| fail_exit(&format!("failed to bind migrator socket: {e}")));
    let _ = listener.set_nonblocking(true);
    listener
}

fn migrate_first_process(
    listener: &UnixListener,
    sig_fd: i32,
    stop_fd: i32,
    child_pfd: i32,
    watchdog_fd: i32,
) -> Result<bool, SupervisorInterrupt> {
    let inside_procs = env::var("MY_CGROUP")
        .ok()
        .map(|cg| PathBuf::from(format!("{cg}/inside/cgroup.procs")));
    let mut pfds = [
        PollFd {
            fd: listener.as_raw_fd(),
            events: POLLIN,
            revents: 0,
        },
        PollFd {
            fd: sig_fd,
            events: POLLIN,
            revents: 0,
        },
        PollFd {
            fd: stop_fd,
            events: POLLIN,
            revents: 0,
        },
        PollFd {
            fd: child_pfd,
            events: POLLIN,
            revents: 0,
        },
        PollFd {
            fd: watchdog_fd,
            events: POLLIN,
            revents: 0,
        },
    ];
    loop {
        let res = unsafe { poll(pfds.as_mut_ptr(), pfds.len(), -1) };
        if res < 0 {
            if std::io::Error::last_os_error().raw_os_error() == Some(4) {
                continue;
            }
            return Ok(false);
        }
        if sig_fd >= 0 && (pfds[1].revents & POLLIN) != 0 {
            return Err(SupervisorInterrupt::Signal(
                read_signal_from_fd(sig_fd).unwrap_or(SIGTERM),
            ));
        }
        if watchdog_fd >= 0 && pfds[4].revents != 0 {
            return Err(SupervisorInterrupt::WatchdogDied);
        }
        if stop_fd >= 0 && (pfds[2].revents & POLLIN) != 0 {
            return Ok(false);
        }
        if (pfds[0].revents & POLLIN) != 0 {
            return Ok(handle_migration(listener, inside_procs.as_deref()).is_some());
        }
        if child_pfd >= 0 && (pfds[3].revents & (POLLIN | 0x0018)) != 0 {
            return Ok(false);
        }
    }
}

fn init_config(raw_args: &[String]) -> SandboxConfig {
    for arg in raw_args.iter().skip(1) {
        if arg == "--" {
            break;
        }
        if arg == "-h" || arg == "--help" {
            print_help_and_exit();
        }
    }
    let (json_cfg, has_explicit_config) = load_single_source_config_json();
    let mut cfg = parse_cli_args(json_cfg.as_ref(), has_explicit_config);
    if (cfg.flags & CFG_VERBOSE) != 0 && raw_args.len() > 1 {
        safe_eprintln!("[sb-run] Flags: {}", raw_args[1..].join(" "));
    }
    validate_required_binaries(&cfg);

    if cfg.webcam == WebcamMode::Portal {
        if cfg.pipewire_mode == "off" {
            cfg.pipewire_mode = "sandboxed".into();
        }
        cfg.command
            .insert(0, cfg.pw_v4l2_bin.to_string_lossy().into_owned());
    }
    if let Some(ref fhs) = cfg.fhs_env {
        let init_str = fhs.container_init.to_string_lossy().into_owned();
        for arg in &mut cfg.command {
            let matches_bwrap = fhs.bwrap_scripts.iter().any(|b| b == arg)
                || fs::canonicalize(&*arg).is_ok_and(|c| {
                    let cs = c.to_string_lossy();
                    fhs.bwrap_scripts.iter().any(|b| b == cs.as_ref())
                });
            if matches_bwrap {
                arg.clone_from(&init_str);
            }
        }
    }
    cfg
}

struct PreparedSeccomp {
    table: Option<Arc<SyscallTable>>,
    policy: Option<Arc<SeccompPolicy>>,
    bpf: Option<Vec<u8>>,
}

fn prepare_seccomp_state(cfg: &mut SandboxConfig) -> PreparedSeccomp {
    if (cfg.flags & CFG_SECCOMP) == 0 {
        if (cfg.flags & CFG_SECCOMP_LIST) != 0 {
            print_seccomp_list(cfg);
            if cfg.command.is_empty() {
                exit(0);
            }
        }
        return PreparedSeccomp {
            table: None,
            policy: None,
            bpf: None,
        };
    }

    let table = Arc::new(SyscallTable::load(&cfg.syscalls_file));
    if (cfg.flags & CFG_SECCOMP_LIST) != 0
        && (cfg.flags & CFG_EDIT_SECCOMP) == 0
        && cfg.command.is_empty()
    {
        let _ = resolve_seccomp_policy(cfg, &table, Path::new("/tmp"));
        exit(0);
    }
    let paths_tmp = prepare_sandbox_paths(cfg);
    let policy = Arc::new(resolve_seccomp_policy(cfg, &table, &paths_tmp.runtime));
    if policy.needs_notify_send() {
        require_binary(&cfg.notify_send_bin, "notify-send");
    }
    let bpf = compile_seccomp_bpf(&policy);
    PreparedSeccomp {
        table: Some(table),
        policy: Some(policy),
        bpf: Some(bpf),
    }
}

fn start_seccomp_monitor_if_needed(
    cfg: &SandboxConfig,
    paths: &SandboxPaths,
    table: Option<Arc<SyscallTable>>,
    policy: Option<Arc<SeccompPolicy>>,
) -> Option<SeccompMonitorHandle> {
    match (table, policy) {
        (Some(t), Some(p)) if p.needs_monitor() => {
            let log_path = paths
                .home
                .parent()
                .unwrap_or(&paths.runtime)
                .join("logs/seccomp.log");
            Some(start_seccomp_monitor(SeccompMonitorArgs {
                runtime: paths.runtime.clone(),
                table: t,
                policy: p,
                notify_bin: cfg.notify_send_bin.clone(),
                notify_settings: cfg.seccomp_notify_settings.clone(),
                log_path,
                app_id: cfg.app_id.clone(),
                fields: cfg.seccomp_fields,
            }))
        }
        _ => None,
    }
}

struct SessionResources {
    child: Child,
    helpers: HelperProcesses,
    seccomp_mon: Option<SeccompMonitorHandle>,
    portal: Option<FlatpakPortalHandle>,
    watchdog: Option<WatchdogHandle>,
}

fn teardown_session_resources(
    cfg: &SandboxConfig,
    paths: &SandboxPaths,
    mut res: SessionResources,
    exit_action: SessionExit,
) -> ! {
    cleanup_session(
        cfg,
        paths,
        res.helpers,
        res.seccomp_mon.as_mut(),
        res.portal.as_mut(),
    );
    match exit_action {
        SessionExit::Code(code) => {
            if let Some(wd) = res.watchdog {
                wd.disarm_and_reap();
            }
            exit(code);
        }
        SessionExit::Watchdog(wd_exit) => exit_with_watchdog_status(wd_exit),
    }
}

fn teardown_for_interrupt(
    cfg: &SandboxConfig,
    paths: &SandboxPaths,
    mut res: SessionResources,
    interrupt: SupervisorInterrupt,
) -> ! {
    let exit_action = match interrupt {
        SupervisorInterrupt::Signal(sig) => SessionExit::Code(128 + sig),
        SupervisorInterrupt::WatchdogDied => {
            let status = res
                .watchdog
                .take()
                .map_or(WatchdogExit::Unknown, WatchdogHandle::reap_status);
            SessionExit::Watchdog(status)
        }
    };
    teardown_session_resources(cfg, paths, res, exit_action);
}

fn run_commandless_session(
    cfg: &SandboxConfig,
    paths: &SandboxPaths,
    mut res: SessionResources,
    sig_fd: i32,
) -> ! {
    let watchdog_fd = watchdog_fd_raw(res.watchdog.as_ref());
    let exit_action = match wait_for_child_or_signal(&mut res.child, sig_fd, watchdog_fd) {
        ChildWaitOutcome::Exited(status) => SessionExit::Code(if status < 0 { 1 } else { status }),
        ChildWaitOutcome::Signal(sig) => SessionExit::Code(128 + sig),
        ChildWaitOutcome::WatchdogDied => {
            let status = res
                .watchdog
                .take()
                .map_or(WatchdogExit::Unknown, WatchdogHandle::reap_status);
            SessionExit::Watchdog(status)
        }
    };
    teardown_session_resources(cfg, paths, res, exit_action);
}

fn run_cli_session(
    cfg: &SandboxConfig,
    paths: &SandboxPaths,
    seccomp_bpf: Option<&[u8]>,
    migrator_listener: UnixListener,
    mut res: SessionResources,
) -> ! {
    let stop_efd = {
        let raw = unsafe { eventfd(0, EFD_CLOEXEC | EFD_NONBLOCK) };
        (raw >= 0).then(|| Arc::new(unsafe { OwnedFd::from_raw_fd(raw) }))
    };
    let stop_clone = stop_efd.clone();
    let migrator_thread = thread::spawn(move || {
        let stop_raw = stop_clone.as_ref().map_or(-1, AsRawFd::as_raw_fd);
        migrate_first_process(&migrator_listener, -1, stop_raw, -1, -1)
    });
    let watchdog_fd = watchdog_fd_raw(res.watchdog.as_ref());
    let wait_res = try_connect_running_sandbox_watched(
        &paths.ipc_sock,
        cfg,
        seccomp_bpf,
        false,
        watchdog_fd,
        false,
    );
    if let Some(efd) = stop_efd {
        let val = 1u64.to_ne_bytes();
        let _ = unsafe { write(efd.as_raw_fd(), val.as_ptr().cast(), val.len()) };
    }
    let _ = migrator_thread.join();
    let exit_action = match wait_res {
        Some(CliWaitResult::Exited(code)) => SessionExit::Code(code),
        Some(CliWaitResult::WatchdogDied) => {
            let status = res
                .watchdog
                .take()
                .map_or(WatchdogExit::Unknown, WatchdogHandle::reap_status);
            SessionExit::Watchdog(status)
        }
        None => {
            if let Some(wd) = res.watchdog.take() {
                match wd.try_reap_if_dead() {
                    Ok(status) => SessionExit::Watchdog(status),
                    Err(alive_wd) => {
                        res.watchdog = Some(alive_wd);
                        SessionExit::Code(1)
                    }
                }
            } else {
                SessionExit::Code(1)
            }
        }
    };
    teardown_session_resources(cfg, paths, res, exit_action);
}

fn migrate_initial_process(
    cfg: &SandboxConfig,
    paths: &SandboxPaths,
    seccomp_bpf: Option<&[u8]>,
    migrator_listener: &UnixListener,
    sig_fd: i32,
    child_pid: u32,
    watchdog_fd: i32,
) -> Result<bool, SupervisorInterrupt> {
    if try_connect_running_sandbox(&paths.ipc_sock, cfg, seccomp_bpf, false, false).is_none() {
        return Ok(false);
    }
    let pidfd = i32::try_from(child_pid)
        .ok()
        .and_then(pidfd_open)
        .map(|fd| unsafe { OwnedFd::from_raw_fd(fd) });
    migrate_first_process(
        migrator_listener,
        sig_fd,
        -1,
        pidfd.as_ref().map_or(-1, AsRawFd::as_raw_fd),
        watchdog_fd,
    )
}

fn run_supervisor_session(
    cfg: &SandboxConfig,
    paths: &SandboxPaths,
    seccomp_bpf: Option<&[u8]>,
    seccomp_mon: Option<SeccompMonitorHandle>,
    sig_fd: i32,
    watchdog: Option<WatchdogHandle>,
) -> ! {
    let watchdog_fd = watchdog_fd_raw(watchdog.as_ref());
    let mut helpers = spawn_initial_helpers(cfg, paths);
    let migrator_listener = setup_migrator_and_handle_initial(&paths.runtime);

    let auth_token = create_token_for_app(&cfg.app_id);
    let token_hex = bytes_to_hex(&auth_token);
    let (child, runner_pid) = match spawn_bwrap_session(
        cfg,
        paths,
        &token_hex,
        seccomp_mon.is_some(),
        &mut helpers,
        sig_fd,
        watchdog_fd,
    ) {
        Ok(res) => res,
        Err((c, interrupt)) => teardown_for_interrupt(
            cfg,
            paths,
            SessionResources {
                child: c,
                helpers,
                seccomp_mon,
                portal: None,
                watchdog,
            },
            interrupt,
        ),
    };
    let flatpak_portal = start_flatpak_portal(
        cfg,
        paths,
        runner_pid,
        seccomp_bpf.map(<[u8]>::to_vec),
        seccomp_mon.is_some(),
    );

    if !cfg.bridges.is_empty() {
        helpers.bridges = setup_bridges(cfg, &paths.runtime, &paths.ipc_sock);
    }

    let mut res = SessionResources {
        child,
        helpers,
        seccomp_mon,
        portal: flatpak_portal,
        watchdog,
    };
    if cfg.command.is_empty() {
        run_commandless_session(cfg, paths, res, sig_fd);
    }
    if (cfg.flags & CFG_IS_CLI) != 0 {
        run_cli_session(cfg, paths, seccomp_bpf, migrator_listener, res);
    }

    let initial_seen = match migrate_initial_process(
        cfg,
        paths,
        seccomp_bpf,
        &migrator_listener,
        sig_fd,
        res.child.id(),
        watchdog_fd,
    ) {
        Ok(seen) => seen,
        Err(interrupt) => teardown_for_interrupt(cfg, paths, res, interrupt),
    };

    monitor_scope_and_cleanup(
        cfg,
        paths,
        ScopeMonitorArgs {
            helpers: res.helpers,
            seccomp_mon: res.seccomp_mon,
            portal: res.portal,
            watchdog: res.watchdog,
            child: &mut res.child,
            migrator_listener: &migrator_listener,
            initial_seen,
        },
        sig_fd,
    );
}

fn main() {
    ensure_start_time();
    let raw_args: Vec<String> = env::args().collect();
    let mut cfg = init_config(&raw_args);
    let PreparedSeccomp {
        table: syscall_table,
        policy: seccomp_policy,
        bpf: seccomp_bpf,
    } = prepare_seccomp_state(&mut cfg);
    let paths = prepare_sandbox_paths(&cfg);
    prepare_singbox_config(&mut cfg, &paths.runtime);

    if let Some(exit_code) =
        try_connect_running_sandbox(&paths.ipc_sock, &cfg, seccomp_bpf.as_deref(), true, true)
    {
        exit(exit_code);
    }

    ensure_app2unit_scope(&cfg);
    setup_cgroup_and_scope(&cfg);

    let sig_owned = install_supervisor_signals(&cfg);
    let sig_fd = sig_owned.as_ref().map_or(-1, AsRawFd::as_raw_fd);
    let watchdog = spawn_mutual_watchdog(&cfg, &paths, sig_fd);

    let seccomp_mon = start_seccomp_monitor_if_needed(&cfg, &paths, syscall_table, seccomp_policy);
    run_supervisor_session(
        &cfg,
        &paths,
        seccomp_bpf.as_deref(),
        seccomp_mon,
        sig_fd,
        watchdog,
    );
}

unsafe extern "C" {
    fn syscall(number: i64, ...) -> i64;
    fn getuid() -> u32;
    fn getgid() -> u32;
    fn getpid() -> i32;
    fn open(path: *const i8, flags: i32, ...) -> i32;
    fn write(fd: i32, buf: *const c_void, count: usize) -> isize;
    fn close(fd: i32) -> i32;
    fn lseek(fd: i32, offset: i64, whence: i32) -> i64;
    fn read(fd: i32, buf: *mut c_void, count: usize) -> isize;
    fn pread(fd: i32, buf: *mut c_void, count: usize, offset: i64) -> isize;
    fn pipe(pipefd: *mut i32) -> i32;
    fn poll(fds: *mut PollFd, nfds: usize, timeout: i32) -> i32;
    fn fcntl(fd: i32, cmd: i32, arg: i32) -> i32;
    fn prctl(option: i32, arg2: u64, arg3: u64, arg4: u64, arg5: u64) -> i32;
    fn epoll_create1(flags: i32) -> i32;
    fn epoll_ctl(epfd: i32, op: i32, fd: i32, event: *mut EpollEvent) -> i32;
    fn epoll_wait(epfd: i32, events: *mut EpollEvent, maxevents: i32, timeout: i32) -> i32;
    fn execvp(file: *const i8, argv: *const *const i8) -> i32;
    fn sendmsg(sockfd: i32, msg: *const LibcMsghdr, flags: i32) -> isize;
    fn recvmsg(sockfd: i32, msg: *mut LibcMsghdr, flags: i32) -> isize;
    fn isatty(fd: i32) -> i32;
    fn raise(sig: i32) -> i32;
    fn mkfifo(pathname: *const i8, mode: u32) -> i32;
    fn ioctl(fd: i32, request: usize, ...) -> i32;
    fn eventfd(initval: u32, flags: i32) -> i32;
    fn memfd_create(name: *const i8, flags: u32) -> i32;
    fn setns(fd: i32, nstype: i32) -> i32;
    #[link_name = "dup2"]
    fn libc_dup2(oldfd: i32, newfd: i32) -> i32;
    fn sigemptyset(set: *mut SigSet) -> i32;
    fn sigaddset(set: *mut SigSet, signum: i32) -> i32;
    fn sigprocmask(how: i32, set: *const SigSet, oldset: *mut SigSet) -> i32;
    fn sigaction(signum: i32, act: *const SigAction, oldact: *mut SigAction) -> i32;
    fn signalfd(fd: i32, mask: *const SigSet, flags: i32) -> i32;
    fn fork() -> i32;
    fn setsid() -> i32;
    fn setrlimit(resource: i32, rlim: *const RLimit) -> i32;
    fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
    fn kill(pid: i32, sig: i32) -> i32;
    fn getsockopt(
        sockfd: i32,
        level: i32,
        optname: i32,
        optval: *mut c_void,
        optlen: *mut u32,
    ) -> i32;
}

#[repr(C)]
struct RLimit {
    rlim_cur: u64,
    rlim_max: u64,
}

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

fn libc_getuid() -> u32 {
    unsafe { getuid() }
}

fn libc_getgid() -> u32 {
    unsafe { getgid() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_combo_parsing() {
        let combos = parse_combo_list(&[
            "Ctrl + V".into(),
            "Ctrl + Shift + Insert".into(),
            "MouseMiddle".into(),
            "Super + key:47".into(),
        ])
        .expect("valid combos");
        assert_eq!(combos.len(), 4);
        assert_eq!(combos[0].mods, MOD_BIT_CTRL);
        assert_eq!(combos[0].trigger, ComboTrigger::Key(47));
        assert_eq!(combos[1].mods, MOD_BIT_CTRL | MOD_BIT_SHIFT);
        assert_eq!(combos[1].trigger, ComboTrigger::Key(110));
        assert_eq!(combos[2].mods, 0);
        assert_eq!(combos[2].trigger, ComboTrigger::Button(0x112));
        assert_eq!(combos[3].mods, MOD_BIT_SUPER);
        assert_eq!(combos[3].trigger, ComboTrigger::Key(47));
        assert!(parse_combo_list(&["Ctrl + UnknownKey".into()]).is_err());
        assert!(parse_combo_list(&["Ctrl".into()]).is_err());
    }

    #[test]
    fn test_wire_string_and_bind_extract() {
        let bind_frame = build_wl_bind_frame(2, 17, "wl_seat", 7, 42);
        let s = read_wl_str(&bind_frame, 12).expect("iface string");
        assert_eq!(s.0, "wl_seat");
        assert_eq!(read_wl_u32(&bind_frame, s.1 + 4), Some(42));

        let mut ids = HashMap::new();
        ids.insert("wl_registry".into(), 0u16);
        ids.insert("wl_seat".into(), 1u16);
        let sig = WaylandProtoTable::parse_sig_str("|4,N", &ids);
        let table = WaylandProtoTable {
            ids,
            ifaces: vec![WlIfaceSig {
                req: vec![sig.clone()],
                ev: Vec::new(),
            }],
            known: KnownWlIfaces {
                wl_display: None,
                wl_keyboard: None,
                wl_pointer: None,
                wl_data_device: None,
                wl_data_source: None,
                wl_data_offer: None,
                primary_dev: None,
                primary_src: None,
                primary_offer: None,
            },
        };
        assert_eq!(table.extract_created_id(&bind_frame, &sig), Some((42, 1)));
    }

    #[test]
    fn test_one_off_grant_distinct_mimes_and_duplicate_block() {
        let mut slot = Some(OneOffGrant::new(99, 5000));
        assert_eq!(try_grant_once(&mut slot, 99, "text/html"), Some(true));
        assert_eq!(
            try_grant_once(&mut slot, 99, "text/plain;charset=utf-8"),
            Some(false)
        );
        // Duplicate MIME must consume/invalidate
        assert_eq!(try_grant_once(&mut slot, 99, "text/html"), None);
        assert!(slot.is_none());
    }

    #[test]
    fn test_portal_grant_allows_repeat_reads_and_expires() {
        let deadline = Instant::now() + Duration::from_millis(5000);
        let mut grant = PortalGrant::with_deadline(42, deadline);
        assert_eq!(grant.offer_id, 42);
        assert!(!grant.is_expired());
        assert!(!grant.notified);
        grant.notified = true;
        // Repeated read on same offer within timeout stays valid
        assert!(!grant.is_expired());
        assert!(grant.notified);

        // Deadline inherited from approval time does not extend past original expiry
        let expired = PortalGrant::with_deadline(42, Instant::now());
        assert!(expired.is_expired());
    }

    #[test]
    fn test_xkb_mod_map() {
        let mm = XkbModMap::default_xkb();
        // Shift(1) + Control(4) + NumLock(16)
        assert_eq!(mm.logical_mods(1 | 4 | 16), MOD_BIT_SHIFT | MOD_BIT_CTRL);
        assert_eq!(mm.logical_mods(8 | 64), MOD_BIT_ALT | MOD_BIT_SUPER);
    }

    #[test]
    fn test_pipe_peer_closed_detection() {
        let (r, w) = create_cloexec_pipe();
        assert!(!is_pipe_peer_closed(w.as_raw_fd()));
        drop(r);
        assert!(is_pipe_peer_closed(w.as_raw_fd()));
    }

    #[test]
    fn test_decode_wait_status() {
        assert_eq!(decode_wait_status(0), WatchdogExit::Code(0));
        assert_eq!(decode_wait_status(42 << 8), WatchdogExit::Code(42));
        assert_eq!(decode_wait_status(255 << 8), WatchdogExit::Code(255));
        assert_eq!(decode_wait_status(SIGTERM), WatchdogExit::Signal(SIGTERM));
        assert_eq!(decode_wait_status(SIGKILL), WatchdogExit::Signal(SIGKILL));
        assert_eq!(
            decode_wait_status(0x80 | SIGABRT),
            WatchdogExit::Signal(SIGABRT)
        );
        assert_eq!(
            decode_wait_status((SIGTRAP << 8) | 0x7f),
            WatchdogExit::Unknown
        );
    }

    #[test]
    fn test_env_overrides_and_attach_env() {
        let Ok(parsed) = parse_json(
            r#"{
                "x11": "off",
                "wayland": { "mode": "sandboxed" },
                "dbus": { "mode": "off" },
                "env": {
                    "FOO": "bar",
                    "EMPTY": "",
                    "UNSET_ME": null,
                    "DISPLAY": ":9"
                }
            }"#,
        ) else {
            panic!("valid json");
        };
        let mut cfg = SandboxConfig::from_optional_json(Some(&parsed));
        cfg.app_id = "test.app".into();
        cfg.has_explicit_config = true;

        assert_eq!(cfg.env_overrides.get("FOO"), Some(&Some("bar".into())));
        assert_eq!(cfg.env_overrides.get("EMPTY"), Some(&Some(String::new())));
        assert_eq!(cfg.env_overrides.get("UNSET_ME"), Some(&None));

        let attach_env = build_attach_env_vars(&cfg, "/run/user/1000");
        assert!(attach_env.iter().any(|e| e == "FOO=bar"));
        assert!(attach_env.iter().any(|e| e == "EMPTY="));
        assert!(attach_env.iter().any(|e| e == "UNSET_ME"));
        assert!(!attach_env.iter().any(|e| e.starts_with("UNSET_ME=")));
        assert!(attach_env.iter().any(|e| e == "DISPLAY=:9"));
        assert!(attach_env.iter().any(|e| e == "DBUS_SESSION_BUS_ADDRESS"));
        assert!(
            !attach_env
                .iter()
                .any(|e| e.starts_with("DBUS_SESSION_BUS_ADDRESS="))
        );
        assert!(attach_env.iter().any(|e| e == "SB_SANDBOX=test.app"));

        // Without explicit --config, global config.json env/x11 rules must not clobber attach env.
        cfg.has_explicit_config = false;
        cfg.env_overrides
            .insert("PATH".into(), Some("/only/portal/bin".into()));
        let implicit_env = build_attach_env_vars(&cfg, "/run/user/1000");
        assert!(!implicit_env.iter().any(|e| e == "PATH=/only/portal/bin"));
        assert!(
            !implicit_env
                .iter()
                .any(|e| e == "DISPLAY" || e.starts_with("DISPLAY="))
        );
        assert!(
            !implicit_env
                .iter()
                .any(|e| e == "DBUS_SESSION_BUS_ADDRESS"
                    || e.starts_with("DBUS_SESSION_BUS_ADDRESS="))
        );
        assert!(!implicit_env.iter().any(|e| e.starts_with("SB_SANDBOX=")));

        cfg.cli_attach_env_mask |= CLI_ENV_X11;
        cfg.x11_mode = "sandboxed".into();
        let cli_x11_env = build_attach_env_vars(&cfg, "/run/user/1000");
        assert!(cli_x11_env.iter().any(|e| e == "DISPLAY=:0"));
    }

    #[test]
    fn test_custom_dir_overrides_and_env() {
        let Ok(parsed) = parse_json(
            r#"{
                "x11": "off",
                "x11_dir": "$XDG_RUNTIME_DIR/steam-x11",
                "shm": "sandboxed",
                "shm_dir": "$XDG_RUNTIME_DIR/steam-shm",
                "tmp": "sandboxed",
                "tmp_dir": "$XDG_RUNTIME_DIR/steam-tmp"
            }"#,
        ) else {
            panic!("valid json");
        };
        let mut cfg = SandboxConfig::from_optional_json(Some(&parsed));
        cfg.has_explicit_config = true;
        assert_eq!(cfg.x11_mode, "dir");
        assert_eq!(cfg.shm_mode, "dir");
        assert_eq!(cfg.tmp_mode, "dir");
        assert!(cfg.x11_dir.is_some());
        assert!(cfg.shm_dir.is_some());
        assert!(cfg.tmp_dir.is_some());
        let rt = Path::new("/run/user/1000/.nixpak/test/runtime");
        assert!(matches!(
            resolve_runtime_dir_bind(cfg.shm_dir.as_deref(), &cfg.shm_mode, rt, "shm"),
            RuntimeDirBind::Dir(ref p) if Some(p.as_path()) == cfg.shm_dir.as_deref()
        ));
        assert!(matches!(
            resolve_runtime_dir_bind(cfg.tmp_dir.as_deref(), &cfg.tmp_mode, rt, "tmp"),
            RuntimeDirBind::Dir(ref p) if Some(p.as_path()) == cfg.tmp_dir.as_deref()
        ));
        let attach_env = build_attach_env_vars(&cfg, "/run/user/1000");
        assert!(attach_env.iter().any(|e| e == "DISPLAY=:0"));
    }

    #[test]
    fn test_expand_env_path_with_fallbacks_and_boundaries() {
        let home = env::var("HOME").unwrap_or_else(|_| "/home/user".into());
        assert_eq!(
            expand_env_path("$HOME/bin:$HOME_EXTRA:${HOME:-/fallback}"),
            format!("{home}/bin:$HOME_EXTRA:{home}")
        );
        assert_eq!(
            expand_env_path("/prefix:${SB_TEST_UNSET_VAR:-/a:/b}:$1:$$"),
            "/prefix:/a:/b:$1:$$"
        );
    }

    #[test]
    fn test_per_arch_seccomp_policy_and_cli() {
        let def_cfg = SandboxConfig::from_optional_json(None);
        assert!(def_cfg.seccomp_arch[&SeccompArch::X86_64].enable);
        assert!(!def_cfg.seccomp_arch[&SeccompArch::X86].enable);

        let Ok(parsed) = parse_json(
            r#"{
                "seccomp": {
                    "enable": true,
                    "arch": {
                        "x86_64": {
                            "enable": true,
                            "action": "eperm",
                            "notify": "notify",
                            "allow": ["read"]
                        },
                        "x86": {
                            "enable": false,
                            "action": "kill",
                            "notify": "none",
                            "allow": ["read"]
                        }
                    }
                }
            }"#,
        ) else {
            panic!("valid json");
        };
        let mut cfg = SandboxConfig::from_optional_json(Some(&parsed));
        assert!((cfg.flags & CFG_SECCOMP) != 0);

        let mut arches = BTreeMap::new();
        let mut x64_by_name = HashMap::new();
        x64_by_name.insert("read".into(), 0u32);
        x64_by_name.insert("write".into(), 1u32);
        let mut x64_by_nr = HashMap::new();
        x64_by_nr.insert(0u32, "read".into());
        x64_by_nr.insert(1u32, "write".into());
        arches.insert(
            SeccompArch::X86_64,
            ArchSyscallTable {
                by_name: x64_by_name,
                by_nr: x64_by_nr,
            },
        );

        let mut x86_by_name = HashMap::new();
        x86_by_name.insert("read".into(), 3u32);
        x86_by_name.insert("write".into(), 4u32);
        let mut x86_by_nr = HashMap::new();
        x86_by_nr.insert(3u32, "read".into());
        x86_by_nr.insert(4u32, "write".into());
        arches.insert(
            SeccompArch::X86,
            ArchSyscallTable {
                by_name: x86_by_name,
                by_nr: x86_by_nr,
            },
        );
        let table = SyscallTable { arches };

        let policy = SeccompPolicy::from_config(&cfg, &table);
        assert_eq!(
            policy.match_verdict(AUDIT_ARCH_X86_64, 0, [0; 6]),
            SeccompVerdict::Allow
        );
        assert_eq!(
            policy.match_verdict(AUDIT_ARCH_X86_64, 1, [0; 6]),
            SeccompVerdict::Deny {
                notify: SeccompNotify::Notify,
                action: SeccompAction::Eperm,
            }
        );
        // Disabling an arch blocks all syscalls on that arch using its configured verdict.
        assert_eq!(
            policy.match_verdict(AUDIT_ARCH_I386, 3, [0; 6]),
            SeccompVerdict::Deny {
                notify: SeccompNotify::None,
                action: SeccompAction::Kill,
            }
        );

        let bpf = compile_seccomp_bpf(&policy);
        assert!(!bpf.is_empty() && bpf.len().is_multiple_of(8));

        // Verify CLI --seccomp-arch scoping.
        let args: Vec<String> = [
            "--seccomp-arch",
            "x86",
            "--seccomp",
            "--seccomp-arch",
            "x86_64",
            "--no-seccomp",
            "--seccomp-arch",
            "all",
            "--seccomp-allow",
            "write",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let mut idx = 0usize;
        while idx < args.len() {
            assert!(parse_seccomp_arg(&mut cfg, &args, &mut idx));
        }
        assert!((cfg.flags & CFG_SECCOMP) != 0);
        assert!(cfg.seccomp_arch[&SeccompArch::X86].enable);
        assert!(!cfg.seccomp_arch[&SeccompArch::X86_64].enable);
        assert_eq!(cfg.seccomp_cli_ops.len(), 1);
        assert_eq!(cfg.seccomp_cli_ops[0].arch, None);
    }
}
