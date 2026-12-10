use std::collections::BTreeSet;
use std::env;
use std::ffi::{CString, c_void};
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::io::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::process::{Command, exit};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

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

static HAS_PRINTED_STARTUP: AtomicBool = AtomicBool::new(false);
static FALLBACK_START_TIME: AtomicU64 = AtomicU64::new(0);

const IPC_MAGIC: [u8; 4] = *b"SBEX";
const IPC_VERSION: u16 = 1;

const MSG_EXEC_REQUEST: u16 = 1;
const MSG_WINSIZE: u16 = 2;
const MSG_SIGNAL: u16 = 3;
const MSG_EXIT_RESPONSE: u16 = 4;

const FLAG_WAIT_EXIT: u32 = 1 << 0;
const FLAG_HELPER: u32 = 1 << 2;
const FLAG_SECCOMP: u32 = 1 << 3;

const SOL_SOCKET: i32 = 1;
const SCM_RIGHTS: i32 = 1;
const SIGHUP: i32 = 1;
const SIGINT: i32 = 2;
const SIGQUIT: i32 = 3;
const SIGKILL: i32 = 9;
const SIGTERM: i32 = 15;
const PR_SET_PDEATHSIG: i32 = 1;
const PR_SET_NO_NEW_PRIVS: i32 = 38;
const SYS_SECCOMP: i64 = 317;
const SECCOMP_SET_MODE_FILTER: usize = 1;
const SECCOMP_FILTER_FLAG_NEW_LISTENER: usize = 1 << 3;
const SECCOMP_FILTER_FLAG_WAIT_KILLABLE_RECV: usize = 1 << 5;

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
#[derive(Clone, Copy, Debug)]
struct WinSizePayload {
    row: u16,
    col: u16,
    xpixel: u16,
    ypixel: u16,
}

#[repr(C)]
struct PollFd {
    fd: RawFd,
    events: i16,
    revents: i16,
}

const POLLIN: i16 = 0x0001;
const POLLHUP: i16 = 0x0010;
const POLLERR: i16 = 0x0008;

const WNOHANG: i32 = 1;
const EINTR: i32 = 4;
const ECHILD: i32 = 10;
const TIOCSWINSZ: usize = 0x5414;
const PR_SET_CHILD_SUBREAPER: i32 = 36;
const SYS_PIDFD_OPEN: i64 = 434;

const SIG_BLOCK: i32 = 0;
const SIG_UNBLOCK: i32 = 1;
const SIGCHLD: i32 = 17;
const SFD_CLOEXEC: i32 = 0x8_0000;
const SFD_NONBLOCK: i32 = 0x800;

#[repr(C)]
#[derive(Clone, Copy)]
struct SigSet([u64; 16]);

unsafe extern "C" {
    fn syscall(number: i64, ...) -> i64;
    fn prctl(option: i32, arg2: usize, arg3: usize, arg4: usize, arg5: usize) -> i32;
    fn close(fd: i32) -> i32;
    fn read(fd: i32, buf: *mut c_void, count: usize) -> isize;
    fn fork() -> i32;
    fn execvp(file: *const i8, argv: *const *const i8) -> i32;
    fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
    fn dup2(oldfd: i32, newfd: i32) -> i32;
    fn chdir(path: *const i8) -> i32;
    fn setenv(name: *const i8, val: *const i8, overwrite: i32) -> i32;
    fn unsetenv(name: *const i8) -> i32;
    fn setsid() -> i32;
    fn kill(pid: i32, sig: i32) -> i32;
    fn ioctl(fd: i32, request: usize, ...) -> i32;
    fn poll(fds: *mut PollFd, nfds: usize, timeout: i32) -> i32;
    fn recvmsg(sockfd: i32, msg: *mut LibcMsghdr, flags: i32) -> isize;
    fn sendmsg(sockfd: i32, msg: *const LibcMsghdr, flags: i32) -> isize;
    fn unshare(flags: i32) -> i32;
    fn sigemptyset(set: *mut SigSet) -> i32;
    fn sigaddset(set: *mut SigSet, signum: i32) -> i32;
    fn sigprocmask(how: i32, set: *const SigSet, oldset: *mut SigSet) -> i32;
    fn signalfd(fd: i32, mask: *const SigSet, flags: i32) -> i32;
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

fn recv_header_with_fds(sock: &UnixStream) -> std::io::Result<(IpcHeader, Vec<OwnedFd>)> {
    let mut header_buf = [0u8; size_of::<IpcHeader>()];
    let mut iov = LibcIovec {
        iov_base: header_buf.as_mut_ptr().cast(),
        iov_len: header_buf.len(),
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
    if n < 0 {
        return Err(std::io::Error::last_os_error());
    }

    let Ok(recvd_len) = usize::try_from(n) else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "negative read size",
        ));
    };
    if recvd_len < size_of::<IpcHeader>() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "incomplete header",
        ));
    }

    let Some(header) = IpcHeader::from_bytes(&header_buf) else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "invalid header magic or version",
        ));
    };

    let mut received_fds = Vec::new();
    if msg.controllen >= size_of::<LibcCmsghdr>() {
        let cmsghdr_ptr = msg.control.cast::<LibcCmsghdr>();
        unsafe {
            if !cmsghdr_ptr.is_null()
                && (*cmsghdr_ptr).len >= size_of::<LibcCmsghdr>()
                && (*cmsghdr_ptr).len <= msg.controllen
                && (*cmsghdr_ptr).level == SOL_SOCKET
                && (*cmsghdr_ptr).type_ == SCM_RIGHTS
            {
                let data_ptr = cmsghdr_ptr.add(1).cast::<i32>();
                let data_len = (*cmsghdr_ptr).len - size_of::<LibcCmsghdr>();
                let fd_count = (data_len / size_of::<i32>()).min(16);
                for i in 0..fd_count {
                    let fd = *data_ptr.add(i);
                    if fd >= 0 {
                        received_fds.push(OwnedFd::from_raw_fd(fd));
                    }
                }
            }
        }
    }

    Ok((header, received_fds))
}

struct ExecPayload {
    cwd: String,
    args: Vec<String>,
    env: Vec<String>,
    seccomp_bpf: Vec<u8>,
}

fn parse_exec_payload(buf: &[u8], has_seccomp: bool) -> Option<ExecPayload> {
    let mut cursor = 0;
    let read_u32 = |c: &mut usize| -> Option<u32> {
        if *c + 4 > buf.len() {
            return None;
        }
        let val = u32::from_le_bytes(buf[*c..*c + 4].try_into().ok()?);
        *c += 4;
        Some(val)
    };

    let read_string = |c: &mut usize| -> Option<String> {
        let len = usize::try_from(read_u32(c)?).ok()?;
        if *c + len > buf.len() {
            return None;
        }
        let s = String::from_utf8(buf[*c..*c + len].to_vec()).ok()?;
        *c += len;
        Some(s)
    };

    let cwd = read_string(&mut cursor)?;
    let arg_count = usize::try_from(read_u32(&mut cursor)?).ok()?;
    if arg_count > 65536 {
        return None;
    }
    let mut args = Vec::with_capacity(arg_count);
    for _ in 0..arg_count {
        args.push(read_string(&mut cursor)?);
    }

    let env_count = usize::try_from(read_u32(&mut cursor)?).ok()?;
    if env_count > 65536 {
        return None;
    }
    let mut env = Vec::with_capacity(env_count);
    for _ in 0..env_count {
        env.push(read_string(&mut cursor)?);
    }

    let seccomp_bpf = if has_seccomp {
        let bpf_len = usize::try_from(read_u32(&mut cursor)?).ok()?;
        if bpf_len > 4096 * 8 || bpf_len % 8 != 0 || cursor + bpf_len > buf.len() {
            return None;
        }
        buf[cursor..cursor + bpf_len].to_vec()
    } else {
        Vec::new()
    };

    Some(ExecPayload {
        cwd,
        args,
        env,
        seccomp_bpf,
    })
}

#[repr(C)]
struct SockFprog {
    len: u16,
    filter: *const u8,
}

fn send_fd_with_byte(sock: &UnixStream, fd_to_send: RawFd) -> std::io::Result<()> {
    let mut byte = [b'S'; 1];
    let mut iov = LibcIovec {
        iov_base: byte.as_mut_ptr().cast(),
        iov_len: 1,
    };
    let mut cmsg_buf = CmsgBuffer([0u8; 128]);
    let raw_len = size_of::<LibcCmsghdr>() + size_of::<RawFd>();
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
        *cmsghdr_ptr.add(1).cast::<RawFd>() = fd_to_send;
    }
    let n = unsafe { sendmsg(sock.as_raw_fd(), &raw const msg, 0) };
    if n < 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn install_seccomp_with_stream(bpf_bytes: &[u8], stream: &mut UnixStream) {
    let Ok(insn_count) = u16::try_from(bpf_bytes.len() / 8) else {
        safe_eprintln!("[sb-executor] Seccomp BPF exceeds maximum instruction count");
        exit(1);
    };
    if insn_count == 0 {
        return;
    }

    if unsafe { prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } != 0 {
        safe_eprintln!(
            "[sb-executor] prctl(PR_SET_NO_NEW_PRIVS) failed: {}",
            std::io::Error::last_os_error()
        );
        exit(1);
    }

    let prog = SockFprog {
        len: insn_count,
        filter: bpf_bytes.as_ptr(),
    };

    let flags = SECCOMP_FILTER_FLAG_NEW_LISTENER | SECCOMP_FILTER_FLAG_WAIT_KILLABLE_RECV;
    let res = unsafe {
        syscall(
            SYS_SECCOMP,
            SECCOMP_SET_MODE_FILTER,
            flags,
            (&raw const prog).cast::<c_void>(),
        )
    };
    let Ok(notif_fd) = i32::try_from(res) else {
        safe_eprintln!(
            "[sb-executor] seccomp(SECCOMP_SET_MODE_FILTER) failed: {}",
            std::io::Error::last_os_error()
        );
        exit(1);
    };
    if notif_fd < 0 {
        safe_eprintln!(
            "[sb-executor] seccomp(SECCOMP_SET_MODE_FILTER) failed: {}",
            std::io::Error::last_os_error()
        );
        exit(1);
    }

    if let Err(err) = send_fd_with_byte(stream, notif_fd) {
        unsafe { close(notif_fd) };
        safe_eprintln!("[sb-executor] Failed to hand off seccomp listener fd: {err}");
        exit(1);
    }
    unsafe { close(notif_fd) };

    let mut ack = [0u8; 1];
    if let Err(err) = stream.read_exact(&mut ack) {
        safe_eprintln!("[sb-executor] Failed waiting for seccomp supervisor ack: {err}");
        exit(1);
    }
}

fn install_seccomp_and_handoff(bpf_bytes: &[u8], seccomp_socket: &str) {
    if bpf_bytes.is_empty() {
        return;
    }
    if seccomp_socket.is_empty() {
        let Ok(insn_count) = u16::try_from(bpf_bytes.len() / 8) else {
            safe_eprintln!("[sb-executor] Seccomp BPF exceeds maximum instruction count");
            exit(1);
        };
        if insn_count == 0 {
            return;
        }
        if unsafe { prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } != 0 {
            safe_eprintln!(
                "[sb-executor] prctl(PR_SET_NO_NEW_PRIVS) failed: {}",
                std::io::Error::last_os_error()
            );
            exit(1);
        }
        let prog = SockFprog {
            len: insn_count,
            filter: bpf_bytes.as_ptr(),
        };
        let res = unsafe {
            syscall(
                SYS_SECCOMP,
                SECCOMP_SET_MODE_FILTER,
                0usize,
                (&raw const prog).cast::<c_void>(),
            )
        };
        if res < 0 {
            safe_eprintln!(
                "[sb-executor] seccomp(SECCOMP_SET_MODE_FILTER) failed: {}",
                std::io::Error::last_os_error()
            );
            exit(1);
        }
        return;
    }

    let mut stream = match UnixStream::connect(seccomp_socket) {
        Ok(s) => s,
        Err(err) => {
            safe_eprintln!(
                "[sb-executor] Failed to connect seccomp socket '{seccomp_socket}': {err}"
            );
            exit(1);
        }
    };
    install_seccomp_with_stream(bpf_bytes, &mut stream);
}

fn execvp_argv(args: &[String]) -> ! {
    let Ok(c_argv) = args
        .iter()
        .map(|arg| CString::new(arg.as_bytes()))
        .collect::<Result<Vec<CString>, _>>()
    else {
        safe_eprintln!("[sb-executor] Argument contains invalid null byte");
        exit(1);
    };
    let mut c_ptrs: Vec<*const i8> = c_argv.iter().map(|cs| cs.as_ptr()).collect();
    c_ptrs.push(std::ptr::null());

    if let Some(first) = c_argv.first() {
        unsafe {
            execvp(first.as_ptr(), c_ptrs.as_ptr());
        }
    }

    let cmd_name = args.first().map_or("unknown", |s| s.as_str());
    safe_eprintln!(
        "[sb-executor] execvp failed for '{cmd_name}': {}",
        std::io::Error::last_os_error()
    );
    exit(127);
}

fn run_seccomp_exec(args: &[String]) -> ! {
    if args.len() < 4 || args[2] != "--" {
        safe_eprintln!("[sb-executor] Usage: --seccomp-exec <bpf-fd> <sock-fd> -- <cmd...>");
        exit(1);
    }
    let Ok(bpf_fd) = args[0].parse::<i32>() else {
        safe_eprintln!("[sb-executor] Invalid seccomp bpf fd '{}'", args[0]);
        exit(1);
    };
    let Ok(sock_fd) = args[1].parse::<i32>() else {
        safe_eprintln!("[sb-executor] Invalid seccomp socket fd '{}'", args[1]);
        exit(1);
    };
    let mut bpf_file = unsafe { fs::File::from_raw_fd(bpf_fd) };
    let mut bpf_bytes = Vec::new();
    if let Err(err) = bpf_file.read_to_end(&mut bpf_bytes) {
        safe_eprintln!("[sb-executor] Failed to read seccomp bpf fd: {err}");
        exit(1);
    }
    drop(bpf_file);

    let mut stream = unsafe { UnixStream::from_raw_fd(sock_fd) };
    install_seccomp_with_stream(&bpf_bytes, &mut stream);
    drop(stream);

    execvp_argv(&args[3..]);
}

fn run_child_process(
    payload: &ExecPayload,
    fds: &[OwnedFd],
    is_cli: bool,
    is_helper: bool,
    seccomp_socket: &str,
) -> ! {
    if fds.len() >= 3 {
        unsafe {
            dup2(fds[0].as_raw_fd(), 0);
            dup2(fds[1].as_raw_fd(), 1);
            dup2(fds[2].as_raw_fd(), 2);
        }
        if is_cli {
            unsafe {
                setsid();
                ioctl(0, 0x540E, 0);
            }
        }
    }

    if !is_cli {
        unsafe { setsid() };
    }

    if let Ok(c_cwd) = CString::new(payload.cwd.as_bytes()) {
        unsafe { chdir(c_cwd.as_ptr()) };
    }

    for item in &payload.env {
        if let Some((k, v)) = item.split_once('=') {
            if let (Ok(ck), Ok(cv)) = (CString::new(k), CString::new(v)) {
                unsafe { setenv(ck.as_ptr(), cv.as_ptr(), 1) };
            }
        } else if let Ok(ck) = CString::new(item.as_str()) {
            unsafe { unsetenv(ck.as_ptr()) };
        }
    }

    if !is_helper {
        install_seccomp_and_handoff(&payload.seccomp_bpf, seccomp_socket);
    }

    unblock_signals();
    execvp_argv(&payload.args);
}

fn make_signal_set() -> SigSet {
    let mut set = SigSet([0u64; 16]);
    unsafe {
        sigemptyset(&raw mut set);
        sigaddset(&raw mut set, SIGCHLD);
        sigaddset(&raw mut set, SIGTERM);
        sigaddset(&raw mut set, SIGINT);
        sigaddset(&raw mut set, SIGHUP);
        sigaddset(&raw mut set, SIGQUIT);
    }
    set
}

fn unblock_signals() {
    let set = make_signal_set();
    unsafe { sigprocmask(SIG_UNBLOCK, &raw const set, std::ptr::null_mut()) };
}

fn setup_signal_fd() -> OwnedFd {
    let set = make_signal_set();
    if unsafe { sigprocmask(SIG_BLOCK, &raw const set, std::ptr::null_mut()) } != 0 {
        safe_eprintln!(
            "[sb-executor] Failed to block signals: {}",
            std::io::Error::last_os_error()
        );
        exit(1);
    }
    let fd = unsafe { signalfd(-1, &raw const set, SFD_CLOEXEC | SFD_NONBLOCK) };
    if fd < 0 {
        safe_eprintln!(
            "[sb-executor] Failed to create signalfd: {}",
            std::io::Error::last_os_error()
        );
        exit(1);
    }
    unsafe { OwnedFd::from_raw_fd(fd) }
}

fn drain_signalfd(sig_fd: RawFd) -> Option<i32> {
    let mut buf = [0u8; 128];
    let mut term_sig = None;
    loop {
        let n = unsafe { read(sig_fd, buf.as_mut_ptr().cast(), buf.len()) };
        if n < 4 {
            break;
        }
        if let Ok(sig) = i32::try_from(u32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]))
            && sig != SIGCHLD
        {
            term_sig = Some(sig);
        }
    }
    term_sig
}

fn pidfd_open(pid: i32) -> Option<OwnedFd> {
    if pid <= 0 {
        return None;
    }
    let res = unsafe { syscall(SYS_PIDFD_OPEN, i64::from(pid), 0) };
    let fd = i32::try_from(res).ok()?;
    if fd >= 0 {
        Some(unsafe { OwnedFd::from_raw_fd(fd) })
    } else {
        None
    }
}

fn reap_children(gui_roots: &mut BTreeSet<i32>, stopping: bool) -> bool {
    let mut status: i32 = 0;
    loop {
        let pid = unsafe { waitpid(-1, &raw mut status, WNOHANG) };
        if pid > 0 {
            if gui_roots.remove(&pid) && !stopping && status != 0 {
                unsafe { kill(-pid, SIGKILL) };
            }
            continue;
        }
        if pid == 0 {
            return true;
        }
        return std::io::Error::last_os_error().raw_os_error() != Some(ECHILD);
    }
}

fn kill_process_tree(root_pid: i32, sig: i32) {
    let mut to_visit = vec![root_pid];
    let mut all_pids = Vec::new();

    while let Some(pid) = to_visit.pop() {
        all_pids.push(pid);
        let path = format!("/proc/{pid}/task/{pid}/children");
        if let Ok(content) = fs::read_to_string(&path) {
            for part in content.split_whitespace() {
                if let Ok(child) = part.parse::<i32>() {
                    to_visit.push(child);
                }
            }
        }
    }

    for &pid in all_pids.iter().rev() {
        unsafe {
            kill(-pid, sig);
            kill(pid, sig);
        }
    }
}

fn send_cli_exit_response(stream: &mut UnixStream, status: i32) {
    if let Ok(len_u32) = u32::try_from(size_of::<i32>()) {
        let resp_header = IpcHeader::new(MSG_EXIT_RESPONSE, len_u32, 0);
        let _ = stream.write_all(&resp_header.to_bytes());
        let _ = stream.write_all(&status.to_le_bytes());
        let _ = stream.flush();
    }
}

fn handle_cli_stream_readable(stream: &mut UnixStream, child_pid: i32) -> bool {
    let mut ctl_buf = [0u8; size_of::<IpcHeader>()];
    let Ok(()) = stream.read_exact(&mut ctl_buf) else {
        return false;
    };
    if let Some(ctl_hdr) = IpcHeader::from_bytes(&ctl_buf) {
        match ctl_hdr.msg_type {
            MSG_SIGNAL => {
                let mut sig_bytes = [0u8; 4];
                if stream.read_exact(&mut sig_bytes).is_ok() {
                    let sig = i32::from_le_bytes(sig_bytes);
                    kill_process_tree(child_pid, sig);
                }
            }
            MSG_WINSIZE => {
                let mut ws_bytes = [0u8; size_of::<WinSizePayload>()];
                if stream.read_exact(&mut ws_bytes).is_ok() {
                    unsafe { ioctl(0, TIOCSWINSZ, ws_bytes.as_ptr().cast::<c_void>()) };
                }
            }
            _ => {}
        }
    }
    true
}

fn monitor_cli_child(mut stream: UnixStream, child_pid: i32, sig_fd: RawFd) -> bool {
    let mut status: i32 = 0;
    let stream_fd = stream.as_raw_fd();
    let pid_fd = pidfd_open(child_pid);
    let mut got_term_signal = false;

    if pid_fd.is_none() && unsafe { waitpid(child_pid, &raw mut status, WNOHANG) } == child_pid {
        send_cli_exit_response(&mut stream, status);
        return false;
    }

    loop {
        let mut poll_fds = [
            PollFd {
                fd: stream_fd,
                events: POLLIN,
                revents: 0,
            },
            PollFd {
                fd: pid_fd.as_ref().map_or(-1, AsRawFd::as_raw_fd),
                events: POLLIN,
                revents: 0,
            },
            PollFd {
                fd: sig_fd,
                events: POLLIN,
                revents: 0,
            },
        ];

        let n = unsafe { poll(poll_fds.as_mut_ptr(), poll_fds.len(), -1) };
        if n < 0 {
            if std::io::Error::last_os_error().raw_os_error() == Some(EINTR) {
                continue;
            }
            break;
        }

        if (poll_fds[2].revents & POLLIN) != 0 && drain_signalfd(sig_fd).is_some() {
            got_term_signal = true;
        }

        let child_ready = if pid_fd.is_some() {
            poll_fds[1].revents != 0
        } else {
            (poll_fds[2].revents & POLLIN) != 0
        };
        if child_ready {
            let res = unsafe { waitpid(child_pid, &raw mut status, WNOHANG) };
            if res == child_pid {
                send_cli_exit_response(&mut stream, status);
                break;
            }
            if res < 0 {
                break;
            }
        }

        let rev = poll_fds[0].revents;
        if (rev & POLLIN) != 0 && !handle_cli_stream_readable(&mut stream, child_pid) {
            kill_process_tree(child_pid, SIGTERM);
            let _ = unsafe { waitpid(child_pid, &raw mut status, 0) };
            break;
        }
        if (rev & POLLIN) == 0 && (rev & (POLLHUP | POLLERR)) != 0 {
            kill_process_tree(child_pid, SIGTERM);
            let _ = unsafe { waitpid(child_pid, &raw mut status, 0) };
            break;
        }
    }

    got_term_signal
}

fn print_startup_timing(payload: &ExecPayload) {
    let is_verbose = payload.env.iter().any(|e| e == "SB_RUN_VERBOSE=1")
        || env::var("SB_RUN_VERBOSE").as_deref() == Ok("1");
    if !is_verbose {
        return;
    }

    if !HAS_PRINTED_STARTUP.swap(true, Ordering::AcqRel) {
        let now_ms = u64::try_from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis()),
        )
        .unwrap_or(0);

        let start_ms = payload
            .env
            .iter()
            .find_map(|e| e.strip_prefix("START_TIME="))
            .map(str::to_owned)
            .or_else(|| env::var("START_TIME").ok())
            .and_then(|s| s.trim().parse::<u128>().ok())
            .map_or_else(
                || FALLBACK_START_TIME.load(Ordering::Relaxed),
                |ns| u64::try_from(ns / 1_000_000).unwrap_or(0),
            );

        if start_ms > 0 && now_ms >= start_ms {
            let elapsed_ms = now_ms - start_ms;
            let app_id = payload
                .env
                .iter()
                .find_map(|e| e.strip_prefix("APP_ID="))
                .map(str::to_owned)
                .or_else(|| env::var("APP_ID").ok())
                .or_else(|| env::var("SB_SANDBOX").ok())
                .unwrap_or_else(|| "sandbox".into());
            safe_println!("[{app_id}] Startup: {elapsed_ms} ms");
        }
    }
}

fn handle_connection(
    mut stream: UnixStream,
    listener_fd: RawFd,
    sig_fd: RawFd,
    auth_token: Option<[u8; 16]>,
    migrator_socket: &str,
    seccomp_socket: &str,
    gui_roots: &mut BTreeSet<i32>,
) -> bool {
    let (header, fds) = match recv_header_with_fds(&stream) {
        Ok(res) => res,
        Err(err) => {
            safe_eprintln!("[sb-executor] Failed to receive header: {err}");
            return false;
        }
    };

    if let Some(expected) = auth_token
        && header.extra != expected
    {
        safe_eprintln!("[sb-executor] Rejected connection: invalid auth token");
        return false;
    }

    if header.msg_type != MSG_EXEC_REQUEST {
        safe_eprintln!(
            "[sb-executor] Expected EXEC_REQUEST, got {}",
            header.msg_type
        );
        return false;
    }

    let Ok(payload_len) = usize::try_from(header.payload_len) else {
        return false;
    };
    if payload_len > 16 * 1024 * 1024 {
        safe_eprintln!("[sb-executor] Rejected oversized payload: {payload_len} bytes");
        return false;
    }

    let mut payload_buf = vec![0u8; payload_len];
    if let Err(err) = stream.read_exact(&mut payload_buf) {
        safe_eprintln!("[sb-executor] Failed to read payload: {err}");
        return false;
    }

    let has_seccomp = (header.flags & FLAG_SECCOMP) != 0;
    let Some(payload) = parse_exec_payload(&payload_buf, has_seccomp) else {
        safe_eprintln!("[sb-executor] Malformed payload");
        return false;
    };

    if payload.args.is_empty() {
        safe_eprintln!("[sb-executor] Empty argv");
        return false;
    }

    let is_helper = (header.flags & FLAG_HELPER) != 0;
    let is_cli = (header.flags & FLAG_WAIT_EXIT) != 0;

    let child_pid = unsafe { fork() };
    if child_pid < 0 {
        safe_eprintln!(
            "[sb-executor] fork failed: {}",
            std::io::Error::last_os_error()
        );
        return false;
    }

    if child_pid == 0 {
        unsafe {
            close(listener_fd);
            close(sig_fd);
        }
        drop(stream);
        if !is_helper && !migrator_socket.is_empty() {
            migrate_to_inside(migrator_socket);
        }
        run_child_process(&payload, &fds, is_cli, is_helper, seccomp_socket);
    }

    drop(fds);

    print_startup_timing(&payload);

    if is_cli {
        return monitor_cli_child(stream, child_pid, sig_fd);
    }
    if !is_helper {
        gui_roots.insert(child_pid);
    }
    false
}

fn migrate_to_inside(migrator_socket: &str) {
    if let Ok(mut stream) = UnixStream::connect(migrator_socket) {
        let mut ack = [0u8; 1];
        let _ = stream.read_exact(&mut ack);
    }
}

fn signal_pipe(pipe_path: &str, msg: &str) {
    if let Ok(mut f) = fs::OpenOptions::new().write(true).open(pipe_path) {
        let _ = f.write_all(msg.as_bytes());
        let _ = f.flush();
    }
}

fn start_singbox_services(
    bin_path: &str,
    config_path: &str,
    sock_path: &str,
    bridge_addr: &str,
    no_scope: bool,
) {
    let pdeath = usize::try_from(SIGKILL).unwrap_or(9);
    if !sock_path.is_empty() && !bridge_addr.is_empty() {
        let mut bridge_cmd = Command::new("rust-bridge");
        bridge_cmd.args(["-r", "listen", "-s", sock_path, "--address", bridge_addr]);
        unsafe {
            bridge_cmd.pre_exec(move || {
                unblock_signals();
                if no_scope {
                    prctl(PR_SET_PDEATHSIG, pdeath, 0, 0, 0);
                }
                Ok(())
            });
        }
        if let Err(err) = bridge_cmd.spawn() {
            safe_eprintln!("[sb-executor] Failed to spawn rust-bridge: {err}");
        }
    }

    let mut sb_cmd = Command::new(bin_path);
    sb_cmd.arg("run").arg("-c").arg(config_path);
    sb_cmd.env("GOMAXPROCS", "1");
    sb_cmd.env("GOMEMLIMIT", "16MiB");
    sb_cmd.env("GOGC", "15");
    sb_cmd.env("GODEBUG", "madvdontneed=1");
    unsafe {
        sb_cmd.pre_exec(move || {
            unblock_signals();
            if no_scope {
                prctl(PR_SET_PDEATHSIG, pdeath, 0, 0, 0);
            }
            Ok(())
        });
    }
    if let Err(err) = sb_cmd.spawn() {
        safe_eprintln!("[sb-executor] Failed to spawn sing-box: {err}");
    }
}

fn enter_user_namespace(user_id: u32, group_id: u32) {
    const CLONE_NEWUSER: i32 = 0x1000_0000;
    if user_id == 0 {
        return;
    }
    unsafe {
        if unshare(CLONE_NEWUSER) != 0 {
            safe_eprintln!(
                "[sb-executor] Failed to unshare user namespace: {}",
                std::io::Error::last_os_error()
            );
            exit(1);
        }
    }

    if let Err(err) = fs::write("/proc/self/setgroups", "deny\n") {
        safe_eprintln!("[sb-executor] Failed to write setgroups: {err}");
        exit(1);
    }
    if let Err(err) = fs::write("/proc/self/gid_map", format!("{group_id} 0 1\n")) {
        safe_eprintln!("[sb-executor] Failed to write gid_map: {err}");
        exit(1);
    }
    if let Err(err) = fs::write("/proc/self/uid_map", format!("{user_id} 0 1\n")) {
        safe_eprintln!("[sb-executor] Failed to write uid_map: {err}");
        exit(1);
    }
}

fn hex_to_16_bytes(hex: &str) -> Result<[u8; 16], ()> {
    if hex.len() != 32 {
        return Err(());
    }
    let mut bytes = [0u8; 16];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).map_err(|_| ())?;
    }
    Ok(bytes)
}

#[derive(Default)]
struct ExecutorCli {
    socket_path: String,
    ready_pipe: String,
    migrator_socket: String,
    seccomp_socket: String,
    inside_init: Vec<String>,
    auth_token: Option<[u8; 16]>,
    singbox_bin: String,
    singbox_config: String,
    singbox_sock: String,
    singbox_bridge: String,
    x11_mode: String,
    xwayland_bin: String,
    user_id: u32,
    group_id: u32,
    no_scope: bool,
}

fn parse_executor_cli() -> ExecutorCli {
    let args: Vec<String> = env::args().collect();
    let mut cli = ExecutorCli::default();

    let mut i = 1;
    while i < args.len() {
        let next = args.get(i + 1);
        match (args[i].as_str(), next) {
            ("--socket", Some(v)) => {
                cli.socket_path.clone_from(v);
                i += 2;
            }
            ("--ready-pipe", Some(v)) => {
                cli.ready_pipe.clone_from(v);
                i += 2;
            }
            ("--migrator-socket", Some(v)) => {
                cli.migrator_socket.clone_from(v);
                i += 2;
            }
            ("--seccomp-socket", Some(v)) => {
                cli.seccomp_socket.clone_from(v);
                i += 2;
            }
            ("--inside-init", Some(v)) => {
                cli.inside_init.push(v.clone());
                i += 2;
            }
            ("--token", Some(v)) => {
                if let Ok(bytes) = hex_to_16_bytes(v) {
                    cli.auth_token = Some(bytes);
                }
                i += 2;
            }
            ("--singbox-bin", Some(v)) => {
                cli.singbox_bin.clone_from(v);
                i += 2;
            }
            ("--singbox-config", Some(v)) => {
                cli.singbox_config.clone_from(v);
                i += 2;
            }
            ("--singbox-sock", Some(v)) => {
                cli.singbox_sock.clone_from(v);
                i += 2;
            }
            ("--singbox-bridge", Some(v)) => {
                cli.singbox_bridge.clone_from(v);
                i += 2;
            }
            ("--x11-mode", Some(v)) => {
                cli.x11_mode.clone_from(v);
                i += 2;
            }
            ("--xwayland-bin", Some(v)) => {
                cli.xwayland_bin.clone_from(v);
                i += 2;
            }
            ("--orig-uid", Some(v)) => {
                cli.user_id = v.parse().unwrap_or(0);
                i += 2;
            }
            ("--orig-gid", Some(v)) => {
                cli.group_id = v.parse().unwrap_or(0);
                i += 2;
            }
            ("--no-scope", _) => {
                cli.no_scope = true;
                i += 1;
            }
            _ => i += 1,
        }
    }

    if cli.socket_path.is_empty() {
        cli.socket_path =
            env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into()) + "/ipc.sock";
    }

    cli
}

fn start_initial_services(cli: &ExecutorCli) {
    for init_cmd in &cli.inside_init {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", init_cmd]);
        unsafe {
            cmd.pre_exec(|| {
                unblock_signals();
                Ok(())
            });
        }
        let _ = cmd.status();
    }

    if !cli.singbox_bin.is_empty() && !cli.singbox_config.is_empty() {
        start_singbox_services(
            &cli.singbox_bin,
            &cli.singbox_config,
            &cli.singbox_sock,
            &cli.singbox_bridge,
            cli.no_scope,
        );
    }

    if cli.x11_mode == "sandboxed" {
        let x_bin = if cli.xwayland_bin.is_empty() {
            "xwayland-satellite"
        } else {
            &cli.xwayland_bin
        };
        let mut x_cmd = Command::new(x_bin);
        x_cmd.args(["-nolisten", "local"]);
        let no_scope = cli.no_scope;
        let pdeath = usize::try_from(SIGKILL).unwrap_or(9);
        unsafe {
            x_cmd.pre_exec(move || {
                unblock_signals();
                if no_scope {
                    prctl(PR_SET_PDEATHSIG, pdeath, 0, 0, 0);
                }
                Ok(())
            });
        }
        let _ = x_cmd.spawn();
    }
}

fn run_event_loop(listener: &UnixListener, sig_raw_fd: RawFd, cli: &ExecutorCli) {
    let listener_fd = listener.as_raw_fd();
    let _ = listener.set_nonblocking(true);
    let mut poll_fds = [
        PollFd {
            fd: listener_fd,
            events: POLLIN,
            revents: 0,
        },
        PollFd {
            fd: sig_raw_fd,
            events: POLLIN,
            revents: 0,
        },
    ];

    let mut gui_roots = BTreeSet::new();
    let mut stopping = false;
    loop {
        if !reap_children(&mut gui_roots, stopping) && stopping {
            break;
        }
        poll_fds[0].fd = if stopping { -1 } else { listener_fd };
        poll_fds[0].revents = 0;
        poll_fds[1].revents = 0;

        let res = unsafe { poll(poll_fds.as_mut_ptr(), 2, -1) };
        if res < 0 {
            if std::io::Error::last_os_error().raw_os_error() == Some(EINTR) {
                continue;
            }
            break;
        }
        if (poll_fds[1].revents & POLLIN) != 0 {
            if drain_signalfd(sig_raw_fd).is_some() {
                stopping = true;
            }
            if !reap_children(&mut gui_roots, stopping) && stopping {
                break;
            }
        }
        if !stopping && (poll_fds[0].revents & POLLIN) != 0 {
            loop {
                match listener.accept() {
                    Ok((s, _)) => {
                        if handle_connection(
                            s,
                            listener_fd,
                            sig_raw_fd,
                            cli.auth_token,
                            &cli.migrator_socket,
                            &cli.seccomp_socket,
                            &mut gui_roots,
                        ) {
                            stopping = true;
                            break;
                        }
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(err) => {
                        safe_eprintln!("[sb-executor] Error accepting connection: {err}");
                        break;
                    }
                }
            }
        }
    }
}

fn main() {
    let raw_args: Vec<String> = env::args().collect();
    if raw_args.get(1).map(String::as_str) == Some("--seccomp-exec") {
        run_seccomp_exec(&raw_args[2..]);
    }

    let now_ms = u64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis()),
    )
    .unwrap_or(0);
    FALLBACK_START_TIME.store(now_ms, Ordering::Relaxed);

    let cli = parse_executor_cli();
    let sig_fd = setup_signal_fd();

    unsafe {
        prctl(PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0);
    }

    start_initial_services(&cli);
    enter_user_namespace(cli.user_id, cli.group_id);

    let _ = fs::remove_file(&cli.socket_path);
    let listener = match UnixListener::bind(&cli.socket_path) {
        Ok(l) => l,
        Err(err) => {
            safe_eprintln!(
                "[sb-executor] Failed to bind Unix socket '{}': {err}",
                cli.socket_path
            );
            exit(1);
        }
    };

    let _ = fs::set_permissions(&cli.socket_path, fs::Permissions::from_mode(0o600));

    // Notify host runner that socket is listening and ready
    if !cli.ready_pipe.is_empty() {
        signal_pipe(&cli.ready_pipe, "ready\n");
    }

    run_event_loop(&listener, sig_fd.as_raw_fd(), &cli);
}
