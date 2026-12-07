use std::ffi::c_void;
use std::fs;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::time::Instant;

const AF_NETLINK: i32 = 16;
const SOCK_RAW: i32 = 3;
const SOCK_CLOEXEC: i32 = 0x80000;
const SOCK_NONBLOCK: i32 = 0x800;
const NETLINK_ROUTE: i32 = 0;
const RTMGRP_LINK: u32 = 1;

const POLLIN: i16 = 0x0001;
const EINTR: i32 = 4;

const SIGINT: i32 = 2;
const SIGTERM: i32 = 15;
const SIG_BLOCK: i32 = 0;
const SIG_UNBLOCK: i32 = 1;
const SFD_NONBLOCK: i32 = 0x800;
const SFD_CLOEXEC: i32 = 0x80000;

#[repr(C)]
#[derive(Clone, Copy)]
struct SigSet([u64; 16]);

#[repr(C)]
struct SockAddrNl {
    family: u16,
    pad: u16,
    pid: u32,
    groups: u32,
}

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

unsafe extern "C" {
    fn socket(domain: i32, sock_type: i32, protocol: i32) -> i32;
    fn bind(sockfd: i32, addr: *const SockAddrNl, addrlen: u32) -> i32;
    fn poll(fds: *mut PollFd, nfds: u64, timeout: i32) -> i32;
    fn recv(sockfd: i32, buf: *mut c_void, len: usize, flags: i32) -> isize;
    fn read(fd: i32, buf: *mut c_void, count: usize) -> isize;
    fn close(fd: i32) -> i32;
    fn sigemptyset(set: *mut SigSet) -> i32;
    fn sigaddset(set: *mut SigSet, signum: i32) -> i32;
    fn sigprocmask(how: i32, set: *const SigSet, oldset: *mut SigSet) -> i32;
    fn signalfd(fd: i32, mask: *const SigSet, flags: i32) -> i32;
}

fn make_signal_set() -> SigSet {
    let mut set = SigSet([0; 16]);
    unsafe {
        sigemptyset(&raw mut set);
        sigaddset(&raw mut set, SIGTERM);
        sigaddset(&raw mut set, SIGINT);
    }
    set
}

fn unblock_signals() {
    let set = make_signal_set();
    unsafe { sigprocmask(SIG_UNBLOCK, &raw const set, std::ptr::null_mut()) };
}

fn init_signalfd() -> i32 {
    let set = make_signal_set();
    if unsafe { sigprocmask(SIG_BLOCK, &raw const set, std::ptr::null_mut()) } < 0 {
        eprintln!("Failed to block signals");
        std::process::exit(1);
    }
    let sfd = unsafe { signalfd(-1, &raw const set, SFD_NONBLOCK | SFD_CLOEXEC) };
    if sfd < 0 {
        eprintln!("Failed to create signalfd");
        std::process::exit(1);
    }
    sfd
}

fn drain_signalfd(sig_fd: i32) -> bool {
    let mut buf = [0u8; 128];
    let mut got_sig = false;
    while unsafe { read(sig_fd, buf.as_mut_ptr().cast(), buf.len()) } > 0 {
        got_sig = true;
    }
    got_sig
}

fn init_netlink_socket() -> i32 {
    let nl_fd = unsafe {
        socket(
            AF_NETLINK,
            SOCK_RAW | SOCK_CLOEXEC | SOCK_NONBLOCK,
            NETLINK_ROUTE,
        )
    };
    if nl_fd < 0 {
        eprintln!("Failed to open netlink socket");
        std::process::exit(1);
    }

    let Ok(sockaddr_len) = u32::try_from(size_of::<SockAddrNl>()) else {
        unsafe { close(nl_fd) };
        std::process::exit(1);
    };

    let sa_nl = SockAddrNl {
        family: u16::try_from(AF_NETLINK).unwrap_or(0),
        pad: 0,
        pid: 0,
        groups: RTMGRP_LINK,
    };

    if unsafe { bind(nl_fd, &raw const sa_nl, sockaddr_len) } < 0 {
        eprintln!("Failed to bind netlink socket");
        unsafe { close(nl_fd) };
        std::process::exit(1);
    }

    nl_fd
}

fn run_systemctl(action: &str) {
    let mut cmd = Command::new("systemctl");
    cmd.args([action, "sing-box-init.service"]);
    unsafe {
        cmd.pre_exec(|| {
            unblock_signals();
            Ok(())
        });
    }
    let _ = cmd.status();
}

fn has_physical_carrier() -> bool {
    let Ok(entries) = fs::read_dir("/sys/class/net") else {
        return false;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.join("device").exists() {
            continue;
        }

        if let Ok(carrier) = fs::read_to_string(path.join("carrier"))
            && carrier.trim() == "1"
        {
            return true;
        }

        if let Ok(oper) = fs::read_to_string(path.join("operstate"))
            && oper.trim().starts_with("up")
        {
            return true;
        }
    }

    false
}

fn drain_netlink(fd: i32) {
    const MSG_DONTWAIT: i32 = 0x40;
    let mut buf = [0u8; 4096];
    while unsafe { recv(fd, buf.as_mut_ptr().cast(), buf.len(), MSG_DONTWAIT) } > 0 {}
}

fn debounce_link_events(nl_fd: i32, sig_fd: i32) -> bool {
    let mut remaining_ms = 1500i32;
    while remaining_ms > 0 {
        let start = Instant::now();
        let mut pfds = [
            PollFd {
                fd: nl_fd,
                events: POLLIN,
                revents: 0,
            },
            PollFd {
                fd: sig_fd,
                events: POLLIN,
                revents: 0,
            },
        ];
        let d_ret = unsafe { poll(pfds.as_mut_ptr(), 2, remaining_ms) };
        if d_ret < 0 {
            if std::io::Error::last_os_error().raw_os_error() == Some(EINTR) {
                continue;
            }
            return false;
        }
        if d_ret > 0 && (pfds[1].revents & POLLIN) != 0 && drain_signalfd(sig_fd) {
            return false;
        }
        if d_ret > 0 && (pfds[0].revents & POLLIN) != 0 {
            drain_netlink(nl_fd);
            remaining_ms = 1500;
        } else {
            let Ok(elapsed) = i32::try_from(start.elapsed().as_millis()) else {
                break;
            };
            remaining_ms = remaining_ms.saturating_sub(elapsed);
        }
    }
    true
}

fn run_watcher_loop(nl_fd: i32, sig_fd: i32) {
    let mut last_state: Option<bool> = None;

    loop {
        let connected = has_physical_carrier();

        if last_state != Some(connected) {
            last_state = Some(connected);
            if connected {
                eprintln!("[sing-box-watcher] Physical link UP. Starting sing-box-init...");
                run_systemctl("start");
            } else {
                eprintln!("[sing-box-watcher] Physical link DOWN. Stopping sing-box-init...");
                run_systemctl("stop");
            }
        }

        let mut pfds = [
            PollFd {
                fd: nl_fd,
                events: POLLIN,
                revents: 0,
            },
            PollFd {
                fd: sig_fd,
                events: POLLIN,
                revents: 0,
            },
        ];

        let ret = unsafe { poll(pfds.as_mut_ptr(), 2, -1) };
        if ret < 0 {
            if std::io::Error::last_os_error().raw_os_error() == Some(EINTR) {
                continue;
            }
            break;
        }
        if (pfds[1].revents & POLLIN) != 0 && drain_signalfd(sig_fd) {
            break;
        }
        if (pfds[0].revents & POLLIN) != 0 {
            drain_netlink(nl_fd);
            if !debounce_link_events(nl_fd, sig_fd) {
                break;
            }
        }
    }
}

fn main() {
    let sig_fd = init_signalfd();
    let nl_fd = init_netlink_socket();
    run_watcher_loop(nl_fd, sig_fd);
    unsafe {
        close(nl_fd);
        close(sig_fd);
    }
}
