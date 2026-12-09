import codecs
import fcntl
import json
import os
import pty
import re
import select
import shutil
import signal
import subprocess
import sys
import tempfile
import termios
import tty

HASH_BODY_RE = re.compile(
    r"^(?:"
    r"(?:md5|sha1|sha256|sha384|sha512|blake3)-[A-Za-z0-9+/]{16,}={0,2}"
    r"|(?:md5|sha1|sha256|sha384|sha512|blake3):[0-9a-zA-Z]{20,128}"
    r"|[0-9a-fA-F]{32}|[0-9a-fA-F]{40}|[0-9a-fA-F]{64}|[0-9a-fA-F]{128}"
    r"|[0-9a-df-np-sv-z]{32}|[0-9a-df-np-sv-z]{52}|[0-9a-df-np-sv-z]{103}"
    r")$"
)
STRONG_HASH_RE = re.compile(
    r"^(?:"
    r"(?:md5|sha1|sha256|sha384|sha512|blake3)-[A-Za-z0-9+/]{16,}={0,2}"
    r"|(?:md5|sha1|sha256|sha384|sha512|blake3):[0-9a-zA-Z]{20,128}"
    r")$"
)
MISMATCH_HDR_RE = re.compile(
    r"\b(?:ca\s+|nar\s+)?(?:hash|checksum)\s+mismatch\b",
    re.IGNORECASE,
)
DRV_NAME_RE = re.compile(r"/nix/store/[0-9a-z]{32}-([^\s'\"]+?)\.drv\b")
QUOTED_CTX_RE = re.compile(r"['\"]([^'\"]{2,200})['\"]")
URL_CTX_RE = re.compile(
    r"\b(?:from|for)\s+(https?://[^\s'\";,]+)",
    re.IGNORECASE,
)
GOT_EXP_RE = re.compile(
    r"\bgot\b[:\s'\"]+([^\s'\";,]+).*?\bexpected\b[:\s'\"]+([^\s'\";,]+)",
    re.IGNORECASE,
)
EXP_GOT_RE = re.compile(
    r"\bexpected\b[:\s'\"]+([^\s'\";,]+).*?\bgot\b[:\s'\"]+([^\s'\";,]+)",
    re.IGNORECASE,
)
CHKSUM_GOT_EXP_RE = re.compile(
    r"\bchecksum\s+([^\s'\";,]+)\s*,?\s*expected\s+([^\s'\";,]+)",
    re.IGNORECASE,
)
SPECIFIED_LINE_RE = re.compile(
    r"(?:^|\s)(?:specified|wanted|expected)\s*:\s*['\"]?([^\s'\"]+)['\"]?",
    re.IGNORECASE,
)
GOT_LINE_RE = re.compile(
    r"(?:^|\s)(?:got|actual)\s*:\s*['\"]?([^\s'\"]+)['\"]?",
    re.IGNORECASE,
)
LOG_PREFIX_RE = re.compile(r"^\s*(?:[^>\s:]{1,64})?>+\s*")
BARE_HEX_ALGO = {32: "md5", 40: "sha1", 64: "sha256", 128: "sha512"}
BARE_NIX32_ALGO = {32: "sha1", 52: "sha256", 103: "sha512"}
KNOWN_ALGOS = ("md5", "sha1", "sha256", "sha384", "sha512", "blake3")

_CONV_CACHE: dict[tuple[str, str], str | None] = {}


def clean_token(raw: str) -> str:
    """Strip surrounding quotes and punctuation from a candidate hash."""
    return raw.strip("`'\",.;:")


def is_valid_hash(tok: str, allow_bare: bool) -> bool:
    """Check whether tok matches a strong Nix hash or (optionally) bare."""
    if STRONG_HASH_RE.match(tok):
        return True
    return allow_bare and bool(HASH_BODY_RE.match(tok))


def extract_context(line: str) -> str | None:
    """Extract derivation name, quoted target, or URL from an error line."""
    m = DRV_NAME_RE.search(line)
    if m:
        return m.group(1)
    m = QUOTED_CTX_RE.search(line)
    if m:
        ctx = m.group(1)
        if not HASH_BODY_RE.match(ctx):
            return ctx
    m = URL_CTX_RE.search(line)
    if m:
        return m.group(1)
    return None


class LineStreamCleaner:
    """Incrementally strip ANSI/terminal controls and yield complete lines."""

    def __init__(self, on_line):
        self.on_line = on_line
        self.state = "NORMAL"
        self.cur = bytearray()
        self.csi = bytearray()
        self.osc_esc = False
        self.pending_cr = False
        self.decoder = codecs.getincrementaldecoder("utf-8")(errors="replace")

    def _emit_cur(self):
        text = self.decoder.decode(bytes(self.cur), final=False)
        self.decoder.reset()
        self.cur.clear()
        self.on_line(text)

    def feed(self, data: bytes):
        """Process raw terminal bytes across arbitrary chunk boundaries."""
        for b in data:
            if self.state == "NORMAL":
                if b == 0x1B:
                    self.state = "ESC"
                elif b == 0x0A:
                    self.pending_cr = False
                    self._emit_cur()
                elif b == 0x0D:
                    self.pending_cr = True
                elif b == 0x09 or (b >= 0x20 and b != 0x7F):
                    if self.pending_cr:
                        if self.cur:
                            self._emit_cur()
                        self.pending_cr = False
                    self.cur.append(b)
            elif self.state == "ESC":
                if b == 0x5B:  # '['
                    self.csi.clear()
                    self.state = "CSI"
                elif b == 0x5D:  # ']'
                    self.osc_esc = False
                    self.state = "OSC"
                elif b in (0x50, 0x58, 0x5E, 0x5F):
                    self.osc_esc = False
                    self.state = "ST_STR"
                else:
                    self.state = "NORMAL"
            elif self.state == "CSI":
                if 0x40 <= b <= 0x7E:
                    params = self.csi.decode("ascii", errors="ignore")
                    if b == 0x4B and params in ("", "0", "2"):  # EL
                        self.cur.clear()
                        self.pending_cr = False
                    elif b == 0x47 and params in ("", "1"):  # CHA 1
                        self.pending_cr = True
                    elif b == 0x4A and params in ("2", "3"):  # ED
                        self.cur.clear()
                        self.pending_cr = False
                    self.state = "NORMAL"
                else:
                    self.csi.append(b)
                    if len(self.csi) > 64:
                        self.state = "NORMAL"
            elif self.state == "OSC":
                if b == 0x07 or (self.osc_esc and b == 0x5C):
                    self.state = "NORMAL"
                else:
                    self.osc_esc = b == 0x1B
            elif self.state == "ST_STR":
                if self.osc_esc and b == 0x5C:
                    self.state = "NORMAL"
                else:
                    self.osc_esc = b == 0x1B

    def flush(self):
        """Emit any trailing partial line at EOF."""
        if self.cur:
            self._emit_cur()


class HashMismatchParser:
    """Detect single-line and multiline Nix hash mismatches."""

    def __init__(self, on_match):
        self.on_match = on_match
        self.in_mismatch = 0
        self.context: str | None = None
        self.pending_old: str | None = None
        self.pending_old_ttl = 0

    def feed_line(self, raw_line: str):
        """Inspect one cleaned log line for hash mismatch errors."""
        line = LOG_PREFIX_RE.sub("", raw_line.strip("\r\n"))
        if not line.strip():
            return

        if MISMATCH_HDR_RE.search(line):
            self.context = extract_context(line)
            self.in_mismatch = 10
            self.pending_old = None
            self.pending_old_ttl = 0

            for pat, swapped in (
                (GOT_EXP_RE, True),
                (CHKSUM_GOT_EXP_RE, True),
                (EXP_GOT_RE, False),
            ):
                m = pat.search(line)
                if m:
                    a = clean_token(m.group(1))
                    b = clean_token(m.group(2))
                    old_tok, new_tok = (b, a) if swapped else (a, b)
                    if (
                        old_tok != new_tok
                        and is_valid_hash(old_tok, True)
                        and is_valid_hash(new_tok, True)
                    ):
                        self.on_match(old_tok, new_tok, self.context)
                        self.in_mismatch = 0
                        self.context = None
                        return

        m_spec = SPECIFIED_LINE_RE.search(line)
        if m_spec:
            tok = clean_token(m_spec.group(1))
            if is_valid_hash(tok, self.in_mismatch > 0):
                self.pending_old = tok
                self.pending_old_ttl = 6
                return

        if self.pending_old is not None:
            m_got = GOT_LINE_RE.search(line)
            if m_got:
                tok = clean_token(m_got.group(1))
                allow_bare = self.in_mismatch > 0 or bool(
                    STRONG_HASH_RE.match(self.pending_old)
                )
                if is_valid_hash(tok, allow_bare) and tok != self.pending_old:
                    self.on_match(self.pending_old, tok, self.context)
                    self.pending_old = None
                    self.pending_old_ttl = 0
                    self.in_mismatch = 0
                    self.context = None
                    return

        if self.in_mismatch > 0:
            self.in_mismatch -= 1
            if self.in_mismatch == 0:
                self.context = None
        if self.pending_old_ttl > 0:
            self.pending_old_ttl -= 1
            if self.pending_old_ttl == 0:
                self.pending_old = None


def write_all(fd: int, data: bytes):
    """Write all bytes to fd, handling EINTR and non-blocking writes."""
    view = memoryview(data)
    written = 0
    while written < len(view):
        try:
            n = os.write(fd, view[written:])
            if n == 0:
                break
            written += n
        except InterruptedError:
            continue
        except BlockingIOError:
            select.select([], [fd], [])
        except OSError:
            break


def find_tty_fd() -> int | None:
    """Return the first standard file descriptor attached to a terminal."""
    for fd in (0, 2, 1):
        try:
            if os.isatty(fd):
                return fd
        except OSError:
            pass
    return None


def copy_winsize(src_fd: int, dst_fd: int):
    """Propagate terminal window dimensions from src_fd to dst_fd."""
    try:
        ws = fcntl.ioctl(src_fd, termios.TIOCGWINSZ, b"\x00" * 8)
        fcntl.ioctl(dst_fd, termios.TIOCSWINSZ, ws)
    except OSError:
        pass


def append_finding(
    findings_path: str | None,
    old_tok: str,
    new_tok: str,
    context: str | None,
):
    """Append one discovered mismatch record to findings_path."""
    if not findings_path:
        return
    rec = {"old": old_tok, "new": new_tok, "context": context}
    with open(findings_path, "a", encoding="utf-8") as f:
        f.write(json.dumps(rec) + "\n")


def scan_rom_log(rom_log: str, offset: int, findings_path: str | None):
    """Scan newly appended @nix JSON records from NH_ROM_LOG."""
    if not rom_log or not findings_path or not os.path.isfile(rom_log):
        return
    try:
        size = os.path.getsize(rom_log)
    except OSError:
        return
    if size <= offset:
        return

    def record(old_tok, new_tok, ctx):
        append_finding(findings_path, old_tok, new_tok, ctx)

    msg_parser = HashMismatchParser(record)
    activity_parsers: dict[int, HashMismatchParser] = {}
    activity_ctx: dict[int, str] = {}

    with open(rom_log, "r", encoding="utf-8", errors="replace") as f:
        f.seek(offset)
        for raw_line in f:
            raw_line = raw_line.strip()
            if not raw_line:
                continue
            try:
                outer = json.loads(raw_line)
            except json.JSONDecodeError:
                continue
            line = outer.get("line", "")
            if not line.startswith("@nix "):
                continue
            try:
                ev = json.loads(line[5:])
            except json.JSONDecodeError:
                continue
            act = ev.get("action")
            if act == "start":
                fields = ev.get("fields") or []
                ev_id = ev.get("id")
                if (
                    isinstance(ev_id, int)
                    and fields
                    and isinstance(fields[0], str)
                ):
                    ctx = extract_context(fields[0])
                    if ctx:
                        activity_ctx[ev_id] = ctx
            elif act == "msg":
                text = ev.get("raw_msg") or ev.get("msg") or ""
                if not isinstance(text, str) or not text:
                    continue
                cleaner = LineStreamCleaner(msg_parser.feed_line)
                cleaner.feed(text.encode("utf-8", errors="replace") + b"\n")
                cleaner.flush()
            elif act == "result" and ev.get("type") == 101:
                ev_id = ev.get("id")
                fields = ev.get("fields") or []
                if (
                    isinstance(ev_id, int)
                    and fields
                    and isinstance(fields[0], str)
                ):
                    p = activity_parsers.get(ev_id)
                    if p is None:
                        p = HashMismatchParser(record)
                        p.context = activity_ctx.get(ev_id)
                        activity_parsers[ev_id] = p
                    cleaner = LineStreamCleaner(p.feed_line)
                    cleaner.feed(
                        fields[0].encode("utf-8", errors="replace") + b"\n"
                    )
                    cleaner.flush()


def _install_sig_forwarder(proc: subprocess.Popen):
    """Forward SIGINT/SIGTERM to child pgrp; second signal escalates."""
    state = {"interrupted": False, "count": 0}

    def on_sig(signum, _frame):
        state["interrupted"] = True
        state["count"] += 1
        try:
            sig = signal.SIGKILL if state["count"] >= 2 else signum
            os.killpg(proc.pid, sig)
        except OSError:
            pass

    old_int = signal.signal(signal.SIGINT, on_sig)
    old_term = signal.signal(signal.SIGTERM, on_sig)
    return state, old_int, old_term


def _run_piped(
    args: list[str],
    stdout_file: str | None,
    cleaner: LineStreamCleaner,
) -> tuple[int, bool]:
    out_sink = open(stdout_file, "wb") if stdout_file else None
    proc = subprocess.Popen(
        args,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        start_new_session=True,
    )
    sig_state, old_int, old_term = _install_sig_forwarder(proc)
    try:
        fds = {}
        if proc.stdout:
            fds[proc.stdout.fileno()] = ("out", proc.stdout)
        if proc.stderr:
            fds[proc.stderr.fileno()] = ("err", proc.stderr)
        while fds:
            try:
                r, _, _ = select.select(list(fds.keys()), [], [])
            except InterruptedError:
                continue
            for fd in r:
                kind, fobj = fds[fd]
                chunk = os.read(fd, 65536)
                if not chunk:
                    fds.pop(fd, None)
                    fobj.close()
                    continue
                if kind == "out":
                    if out_sink is not None:
                        out_sink.write(chunk)
                    else:
                        write_all(1, chunk)
                        cleaner.feed(chunk)
                else:
                    write_all(2, chunk)
                    cleaner.feed(chunk)
        rc = proc.wait()
    finally:
        signal.signal(signal.SIGINT, old_int)
        signal.signal(signal.SIGTERM, old_term)
        if out_sink is not None:
            out_sink.close()
    return rc, sig_state["interrupted"]


def _run_pty(
    args: list[str],
    stdout_file: str | None,
    cleaner: LineStreamCleaner,
) -> tuple[int, bool]:
    in_tty = os.isatty(0)
    tty_fd = find_tty_fd()
    master_fd, slave_fd = pty.openpty()
    orig_tty = None
    if tty_fd is not None:
        try:
            orig_tty = termios.tcgetattr(tty_fd)
            termios.tcsetattr(slave_fd, termios.TCSANOW, orig_tty)
            copy_winsize(tty_fd, slave_fd)
        except OSError:
            orig_tty = None

    stdout_r = None
    stdout_w = None
    out_sink = None
    if stdout_file:
        stdout_r, stdout_w = os.pipe()
        out_sink = open(stdout_file, "wb")

    out_target_fd = 1 if os.isatty(1) else 2

    def preexec():
        os.setsid()
        fcntl.ioctl(slave_fd, termios.TIOCSCTTY, 0)

    proc = subprocess.Popen(
        args,
        stdin=slave_fd,
        stdout=stdout_w if stdout_w is not None else slave_fd,
        stderr=slave_fd,
        close_fds=True,
        preexec_fn=preexec,
    )
    os.close(slave_fd)
    if stdout_w is not None:
        os.close(stdout_w)

    sig_state, old_int, old_term = _install_sig_forwarder(proc)

    def on_winch(_signum, _frame):
        if tty_fd is not None:
            copy_winsize(tty_fd, master_fd)

    old_winch = signal.signal(signal.SIGWINCH, on_winch)
    if in_tty and tty_fd is not None and orig_tty is not None:
        tty.setraw(tty_fd)

    try:
        try:
            os.fstat(0)
            watch_in = True
        except OSError:
            watch_in = False
        watch_master = True
        watch_stdout = stdout_r is not None
        while watch_master or watch_stdout:
            rfds = []
            if watch_in:
                rfds.append(0)
            if watch_master:
                rfds.append(master_fd)
            if watch_stdout and stdout_r is not None:
                rfds.append(stdout_r)
            try:
                r, _, _ = select.select(rfds, [], [])
            except InterruptedError:
                continue
            if 0 in r:
                try:
                    data = os.read(0, 4096)
                except OSError:
                    data = b""
                if not data:
                    watch_in = False
                else:
                    if b"\x03" in data:
                        sig_state["interrupted"] = True
                    write_all(master_fd, data)
            if master_fd in r:
                try:
                    data = os.read(master_fd, 65536)
                except OSError:
                    data = b""
                if not data:
                    watch_master = False
                else:
                    write_all(out_target_fd, data)
                    cleaner.feed(data)
            if stdout_r is not None and stdout_r in r:
                try:
                    data = os.read(stdout_r, 65536)
                except OSError:
                    data = b""
                if not data:
                    watch_stdout = False
                elif out_sink is not None:
                    out_sink.write(data)
        rc = proc.wait()
    finally:
        signal.signal(signal.SIGINT, old_int)
        signal.signal(signal.SIGTERM, old_term)
        signal.signal(signal.SIGWINCH, old_winch)
        if orig_tty is not None and tty_fd is not None:
            try:
                termios.tcsetattr(tty_fd, termios.TCSADRAIN, orig_tty)
            except OSError:
                pass
        if sig_state["interrupted"]:
            write_all(out_target_fd, b"\x1b[?25h")
        try:
            os.close(master_fd)
        except OSError:
            pass
        if stdout_r is not None:
            try:
                os.close(stdout_r)
            except OSError:
                pass
        if out_sink is not None:
            out_sink.close()

    return rc, sig_state["interrupted"]


def cmd_run(args: list[str]) -> int:
    """Execute command while streaming passthrough logs and scanning hashes."""
    findings_path = None
    stdout_file = None
    rom_log = None
    i = 0
    while i < len(args):
        if args[i] == "--findings":
            findings_path = args[i + 1]
            i += 2
        elif args[i] == "--stdout-file":
            stdout_file = args[i + 1]
            i += 2
        elif args[i] == "--rom-log":
            rom_log = args[i + 1]
            i += 2
        elif args[i] == "--":
            args = args[i + 1:]
            break
        else:
            break

    if not args:
        return 2

    rom_offset = 0
    if rom_log and os.path.isfile(rom_log):
        try:
            rom_offset = os.path.getsize(rom_log)
        except OSError:
            rom_offset = 0

    parser = HashMismatchParser(
        lambda o, n, c: append_finding(findings_path, o, n, c)
    )
    cleaner = LineStreamCleaner(parser.feed_line)

    if os.isatty(1) or os.isatty(2):
        rc, interrupted = _run_pty(args, stdout_file, cleaner)
    else:
        rc, interrupted = _run_piped(args, stdout_file, cleaner)

    cleaner.flush()
    if rom_log:
        scan_rom_log(rom_log, rom_offset, findings_path)
    if rc < 0:
        return 128 + (-rc)
    return 130 if interrupted and rc == 0 else rc


def nix_convert(
    token: str,
    to_fmt: str,
    algo: str | None = None,
) -> str | None:
    """Convert token to another Nix hash format using nix hash convert."""
    key = (token, f"{to_fmt}:{algo or ''}")
    if key in _CONV_CACHE:
        return _CONV_CACHE[key]
    cmd = ["nix", "hash", "convert", "--to", to_fmt]
    if algo:
        cmd.extend(["--hash-algo", algo])
    cmd.append(token)
    try:
        res = subprocess.run(cmd, capture_output=True, text=True, check=False)
        val = res.stdout.strip() if res.returncode == 0 else None
    except OSError:
        val = None
    _CONV_CACHE[key] = val or None
    return _CONV_CACHE[key]


def detect_algo(token: str) -> str | None:
    """Infer hash algorithm name from prefix or digest length."""
    if "-" in token:
        prefix = token.split("-", 1)[0]
        if prefix in KNOWN_ALGOS:
            return prefix
    if ":" in token:
        prefix = token.split(":", 1)[0]
        if prefix in KNOWN_ALGOS:
            return prefix
    if re.fullmatch(r"[0-9a-fA-F]+", token):
        return BARE_HEX_ALGO.get(len(token))
    if re.fullmatch(r"[0-9a-df-np-sv-z]+", token):
        return BARE_NIX32_ALGO.get(len(token))
    return None


def expand_hash_forms(token: str) -> dict[str, str]:
    """Expand a hash token into SRI, nix32, and base16 representations."""
    algo = detect_algo(token)
    bare = ":" not in token and "-" not in token
    sri = nix_convert(token, "sri", algo if bare else None)
    if sri and "-" in sri:
        algo = sri.split("-", 1)[0]
    nix32 = nix_convert(sri or token, "nix32", None if sri else algo)
    base16 = nix_convert(sri or token, "base16", None if sri else algo)
    forms: dict[str, str] = {}
    if sri:
        forms["sri"] = sri
    if algo and nix32:
        forms["algo_nix32"] = f"{algo}:{nix32}"
    if algo and base16:
        forms["algo_base16"] = f"{algo}:{base16}"
    if nix32:
        forms["nix32"] = nix32
    if base16:
        forms["base16"] = base16
    forms["raw"] = token
    return forms


def build_variant_pairs(
    old_tok: str,
    new_tok: str,
) -> list[tuple[str, str]]:
    """Build ordered (old, new) replacement pairs matched by format."""
    old_f = expand_hash_forms(old_tok)
    new_f = expand_hash_forms(new_tok)
    pairs: list[tuple[str, str]] = []
    seen_old: set[str] = set()
    for fmt in ("sri", "algo_nix32", "algo_base16", "nix32", "base16", "raw"):
        o = old_f.get(fmt)
        n = new_f.get(fmt)
        if o and n and o != n and o not in seen_old:
            seen_old.add(o)
            pairs.append((o, n))
    return pairs


def fmt_is_hex(tok: str) -> bool:
    """Return True if tok is an unprefixed hexadecimal hash."""
    return bool(re.fullmatch(r"[0-9a-fA-F]{32,128}", tok))


def find_occurrences(
    nixos_dir: str,
    pairs: list[tuple[str, str]],
    claimed: set[tuple[str, int]],
) -> list[tuple[str, int, str, str, str]]:
    """Find boundary-safe occurrences of old hashes under nixos_dir."""
    compiled = [
        (
            re.compile(
                rf"(?<![0-9A-Za-z+/]){re.escape(o)}(?![0-9A-Za-z+/=])",
                re.IGNORECASE if fmt_is_hex(o) else 0,
            ),
            o,
            n,
        )
        for o, n in pairs
    ]
    hits: list[tuple[str, int, str, str, str]] = []
    for root, dirs, files in os.walk(nixos_dir, followlinks=False):
        dirs[:] = sorted(d for d in dirs if d != ".git")
        for fname in sorted(files):
            fpath = os.path.join(root, fname)
            if os.path.islink(fpath):
                continue
            try:
                with open(fpath, "rb") as fb:
                    raw = fb.read()
            except OSError:
                continue
            if b"\x00" in raw:
                continue
            try:
                text = raw.decode("utf-8")
            except UnicodeDecodeError:
                continue
            for idx, line in enumerate(text.splitlines(), start=1):
                if (fpath, idx) in claimed:
                    continue
                for rx, _o, new_tok in compiled:
                    m = rx.search(line)
                    if m:
                        hits.append(
                            (fpath, idx, line, m.group(0), new_tok)
                        )
                        break
    return hits


def open_prompt_reader():
    """Return a readable stream for confirmation prompts."""
    if sys.stdin.isatty():
        return sys.stdin, False
    if os.isatty(1) or os.isatty(2):
        try:
            f = open("/dev/tty", "r", encoding="utf-8", errors="replace")
            return f, True
        except OSError:
            pass
    return sys.stdin, False


def apply_edits_in_process(edits: list[dict]):
    """Atomically apply approved hash edits while preserving permissions."""
    by_file: dict[str, list[dict]] = {}
    for ed in edits:
        by_file.setdefault(ed["file"], []).append(ed)

    for fpath, file_edits in by_file.items():
        st = os.stat(fpath)
        with open(fpath, "r", encoding="utf-8") as f:
            lines = f.read().splitlines(keepends=True)
        changed = False
        for ed in file_edits:
            ln = ed["line"]
            old_tok = ed["old"]
            new_tok = ed["new"]
            if not (1 <= ln <= len(lines)):
                sys.stderr.write(
                    f"Warning: {fpath}:{ln} out of range, skipping\n"
                )
                continue
            rx = re.compile(
                rf"(?<![0-9A-Za-z+/]){re.escape(old_tok)}(?![0-9A-Za-z+/=])"
            )
            updated, count = rx.subn(lambda _m: new_tok, lines[ln - 1])
            if count == 0:
                sys.stderr.write(
                    f"Warning: {fpath}:{ln} no longer contains "
                    f"{old_tok}, skipping\n"
                )
                continue
            lines[ln - 1] = updated
            changed = True
        if not changed:
            continue
        new_content = "".join(lines).encode("utf-8")
        parent = os.path.dirname(fpath) or "."
        fd, tmp_path = tempfile.mkstemp(prefix=".u-hash-", dir=parent)
        try:
            os.fchmod(fd, st.st_mode & 0o7777)
            try:
                os.fchown(fd, st.st_uid, st.st_gid)
            except PermissionError:
                pass
            with os.fdopen(fd, "wb") as out:
                out.write(new_content)
                out.flush()
                os.fsync(out.fileno())
            os.replace(tmp_path, fpath)
        except Exception:
            try:
                os.unlink(tmp_path)
            except OSError:
                pass
            raise
        sys.stderr.write(f"\033[1;32m==>\033[0m Updated {fpath}\n")


def cmd_prompt(args: list[str]) -> int:
    """Prompt user for each mismatch found under nixos_dir and apply edits."""
    findings_path = args[0]
    nixos_dir = args[1]
    session_dir = os.path.dirname(findings_path)
    if not os.path.isfile(findings_path):
        return 0

    raw_items = []
    with open(findings_path, "r", encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            try:
                raw_items.append(json.loads(line))
            except json.JSONDecodeError:
                continue
    if not raw_items:
        return 0

    dedup: list[dict] = []
    index_by_key: dict[tuple[str, str], int] = {}
    for item in raw_items:
        old_raw = item["old"]
        new_raw = item["new"]
        old_key = expand_hash_forms(old_raw).get("sri", old_raw)
        new_key = expand_hash_forms(new_raw).get("sri", new_raw)
        key = (old_key, new_key)
        if key in index_by_key:
            idx = index_by_key[key]
            if not dedup[idx]["context"] and item.get("context"):
                dedup[idx]["context"] = item["context"]
        else:
            index_by_key[key] = len(dedup)
            dedup.append(
                {
                    "old": old_raw,
                    "new": new_raw,
                    "context": item.get("context"),
                }
            )

    color = os.isatty(2)
    b_blue = "\033[1;34m" if color else ""
    b_yellow = "\033[1;33m" if color else ""
    b_red = "\033[31m" if color else ""
    b_green = "\033[32m" if color else ""
    b_bold = "\033[1m" if color else ""
    dim = "\033[2m" if color else ""
    rst = "\033[0m" if color else ""

    sys.stderr.write(
        f"\n{b_blue}==>{rst} {b_bold}Detected {len(dedup)} "
        f"hash mismatch(es):{rst}\n"
    )
    sys.stderr.flush()

    claimed: set[tuple[str, int]] = set()
    approved: list[dict] = []
    reader, should_close = open_prompt_reader()

    try:
        for entry in dedup:
            old_raw = entry["old"]
            new_raw = entry["new"]
            ctx = entry["context"]
            pairs = build_variant_pairs(old_raw, new_raw)
            hits = find_occurrences(nixos_dir, pairs, claimed)
            label = f" ({ctx})" if ctx else ""
            if not hits:
                sys.stderr.write(
                    f"  {dim}- Not found in {nixos_dir}{label}: "
                    f"{old_raw} -> {new_raw}{rst}\n"
                )
                sys.stderr.flush()
                continue

            for fpath, ln, line_text, old_tok, new_tok in hits:
                rel = os.path.relpath(fpath, nixos_dir)
                sys.stderr.write(
                    f"\n{b_yellow}==>{rst} {b_bold}{rel}:{ln}{rst}{label}\n"
                    f"    {dim}{line_text.strip()}{rst}\n"
                    f"    old: {b_red}{old_tok}{rst}\n"
                    f"    new: {b_green}{new_tok}{rst}\n"
                    f"Replace in {fpath}:{ln}? [y/N]: "
                )
                sys.stderr.flush()
                ans = reader.readline()
                if not ans:
                    sys.stderr.write("\n")
                    break
                if ans.strip().lower() in ("y", "yes"):
                    claimed.add((fpath, ln))
                    approved.append(
                        {
                            "file": fpath,
                            "line": ln,
                            "old": old_tok,
                            "new": new_tok,
                        }
                    )
    except KeyboardInterrupt:
        sys.stderr.write("\nAborted hash replacement.\n")
        return 130
    finally:
        if should_close:
            reader.close()

    if not approved:
        return 0

    user_writable = [
        ed
        for ed in approved
        if os.access(ed["file"], os.W_OK)
        and os.access(os.path.dirname(ed["file"]) or ".", os.W_OK)
    ]
    need_root = [ed for ed in approved if ed not in user_writable]

    if user_writable:
        apply_edits_in_process(user_writable)
    if not need_root:
        return 0

    edits_json = os.path.join(session_dir, "edits.json")
    with open(edits_json, "w", encoding="utf-8") as f:
        json.dump(need_root, f)

    sudo_bin = shutil.which("sudo") or shutil.which("run0")
    if not sudo_bin:
        sys.stderr.write(
            "Error: neither sudo nor run0 found to edit /etc/nixos.\n"
        )
        return 1
    res = subprocess.run(
        [sudo_bin, os.path.abspath(__file__), "apply", edits_json],
        check=False,
    )
    return res.returncode


def cmd_apply(args: list[str]) -> int:
    """Apply pre-approved hash replacements from JSON payload."""
    with open(args[0], "r", encoding="utf-8") as f:
        edits = json.load(f)
    apply_edits_in_process(edits)
    return 0


def main() -> int:
    """Entry point dispatching run, prompt, and apply subcommands."""
    if len(sys.argv) < 2:
        return 2
    sub = sys.argv[1]
    if sub == "run":
        return cmd_run(sys.argv[2:])
    if sub == "prompt":
        return cmd_prompt(sys.argv[2:])
    if sub == "apply":
        return cmd_apply(sys.argv[2:])
    return 2


if __name__ == "__main__":
    sys.exit(main())
