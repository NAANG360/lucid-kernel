//! # Interactive Desktop App State (`gfx::desktop_state`)
//!
//! Real state machines for windowed Terminal (`gsh`), Calculator, Activity Monitor,
//! Files browser, editable Notes scratchpad, Quick Settings flyout, and Right-Click menu.

use core::fmt::{self, Write};
use crate::drivers;
use crate::fs::{self, NodeKind};
use crate::gumball::services;
use crate::kernel::{ipc, sync::SpinLock, task};
use crate::mm;
use crate::sysapi::{appmgr, clipboard, diskutil, notify, timezone};
use crate::time;

struct LineBuf<const N: usize> {
    buf: [u8; N],
    len: usize,
}
impl<const N: usize> LineBuf<N> {
    const fn new() -> Self { Self { buf: [0; N], len: 0 } }
    fn as_str(&self) -> &str { core::str::from_utf8(&self.buf[..self.len]).unwrap_or("") }
}
impl<const N: usize> Write for LineBuf<N> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for &b in s.as_bytes() {
            if self.len < N { self.buf[self.len] = b; self.len += 1; }
        }
        Ok(())
    }
}

// ----------------------------------------------------------------------------
// 1. Windowed Userspace Terminal (`AppIcon::Terminal`)
// ----------------------------------------------------------------------------
pub const TERM_ROWS: usize = 16;
pub const TERM_COLS: usize = 84;

#[derive(Clone, Copy)]
pub struct TermLine {
    pub buf: [u8; TERM_COLS],
    pub len: usize,
}
impl TermLine {
    const fn empty() -> Self { Self { buf: [0; TERM_COLS], len: 0 } }
    pub fn as_str(&self) -> &str { core::str::from_utf8(&self.buf[..self.len]).unwrap_or("") }
}

pub struct TerminalState {
    pub lines: [TermLine; TERM_ROWS],
    pub count: usize,
    pub input: [u8; 72],
    pub input_len: usize,
    pub initialized: bool,
}

impl TerminalState {
    const fn new() -> Self {
        Self {
            lines: [TermLine::empty(); TERM_ROWS],
            count: 0,
            input: [0; 72],
            input_len: 0,
            initialized: false,
        }
    }

    fn ensure_init(&mut self) {
        if !self.initialized {
            self.initialized = true;
            self.push_line("Lucid Userspace Terminal 0.18.0 (gsh-window)");
            self.push_line("Type 'help' for commands, 'clear' to clear, or 'tty' for raw console.");
        }
    }

    pub fn push_line(&mut self, s: &str) {
        if self.count < TERM_ROWS {
            let idx = self.count;
            self.count += 1;
            self.set_line(idx, s);
        } else {
            for i in 0..(TERM_ROWS - 1) {
                self.lines[i] = self.lines[i + 1];
            }
            self.set_line(TERM_ROWS - 1, s);
        }
    }

    fn set_line(&mut self, idx: usize, s: &str) {
        let mut l = TermLine::empty();
        for &b in s.as_bytes() {
            if l.len >= TERM_COLS { break; }
            l.buf[l.len] = if b >= 0x20 && b <= 0x7e { b } else { b' ' };
            l.len += 1;
        }
        self.lines[idx] = l;
    }

    pub fn input_str(&self) -> &str {
        core::str::from_utf8(&self.input[..self.input_len]).unwrap_or("")
    }
}

static TERM: SpinLock<TerminalState> = SpinLock::new(TerminalState::new());

pub fn term_snapshot() -> ([TermLine; TERM_ROWS], usize, [u8; 72], usize) {
    let mut t = TERM.lock();
    t.ensure_init();
    (t.lines, t.count, t.input, t.input_len)
}

/// Handle a keypress inside the windowed Terminal. Returns `true` if user typed `tty`
/// to explicitly drop to the full-screen kernel console.
pub fn term_on_key(ch: u8) -> bool {
    let mut cmd_copy = [0u8; 72];
    let cmd_len: usize;
    {
        let mut t = TERM.lock();
        t.ensure_init();
        match ch {
            0x08 | 0x7f => {
                if t.input_len > 0 { t.input_len -= 1; }
                return false;
            }
            b'\r' | b'\n' => {
                cmd_len = t.input_len;
                cmd_copy[..cmd_len].copy_from_slice(&t.input[..cmd_len]);
                t.input_len = 0;
                let mut echo = LineBuf::<84>::new();
                let _ = write!(echo, "lucid@gumball:~$ {}", core::str::from_utf8(&cmd_copy[..cmd_len]).unwrap_or(""));
                t.push_line(echo.as_str());
            }
            0x20..=0x7e => {
                if t.input_len < 72 {
                    let idx = t.input_len;
                    t.input[idx] = ch;
                    t.input_len += 1;
                }
                return false;
            }
            _ => return false,
        }
    }

    let cmd = core::str::from_utf8(&cmd_copy[..cmd_len]).unwrap_or("").trim();
    if cmd.is_empty() { return false; }

    let mut t = TERM.lock();
    if cmd == "tty" {
        t.push_line("Switching to raw kernel console...");
        return true;
    }
    if cmd == "clear" {
        t.count = 0;
        return false;
    }
    if cmd == "help" {
        t.push_line("Commands: uname | whoami | ls | cat <file> | ps | services | drivers | mem");
        t.push_line("  uptime | date | tz [list|set <tz>] | diskutil | lpm [list|install|remove]");
        t.push_line("  notify [send <msg>|clear] | audio | vol <0-100> | chime | pmset | sysctl | clear | tty");
        return false;
    }
    if cmd == "uname" {
        let mut b = LineBuf::<84>::new();
        let _ = write!(b, "Lucid OS 0.18.0 {} (Gumball PID 1)", crate::arch::ARCH_NAME);
        t.push_line(b.as_str());
        return false;
    }
    if cmd == "whoami" {
        t.push_line("lucid (uid=1000, gid=1000, seat=local0)");
        return false;
    }
    if cmd == "uptime" {
        let ms = time::uptime_ms();
        let mut b = LineBuf::<84>::new();
        let _ = write!(b, "up {}.{:03}s ({} tasks, {} services)", ms / 1000, ms % 1000, services::running_count(), services::running_count());
        t.push_line(b.as_str());
        return false;
    }
    if cmd == "mem" {
        let (free, total) = mm::stats();
        let mut b = LineBuf::<84>::new();
        let _ = write!(b, "PMM: {}/{} 4KB pages free ({} KiB used / {} KiB total)", free, total, (total - free) * 4, total * 4);
        t.push_line(b.as_str());
        return false;
    }
    if cmd == "date" || cmd == "tz" {
        let (y, m, d, hh, mm, ss, tz) = timezone::local_datetime();
        let mut b = LineBuf::<84>::new();
        let _ = write!(b, "{:04}-{:02}-{:02} {:02}:{:02}:{:02} {} ({})", y, m, d, hh, mm, ss, tz.abbr, tz.id);
        t.push_line(b.as_str());
        return false;
    }
    if cmd == "tz list" {
        for tz in timezone::TIMEZONES.iter() {
            let mut b = LineBuf::<84>::new();
            let _ = write!(b, "  {:<20} {:<5} UTC{:+}", tz.id, tz.abbr, tz.offset_mins / 60);
            t.push_line(b.as_str());
        }
        return false;
    }
    if let Some(arg) = cmd.strip_prefix("tz set ") {
        if let Some(tz) = timezone::set_timezone(arg.trim()) {
            let mut b = LineBuf::<84>::new();
            let _ = write!(b, "[clockd] Timezone set to {} ({})", tz.id, tz.abbr);
            t.push_line(b.as_str());
        } else {
            t.push_line("[clockd] Unknown timezone. Try 'tz list'.");
        }
        return false;
    }
    if cmd == "ls" {
        let mut shown = 0usize;
        for n in fs::snapshot_nodes().iter() {
            if !n.active { continue; }
            if shown >= 12 { break; }
            let mut b = LineBuf::<84>::new();
            let k = match n.kind { NodeKind::Directory => "dir ", NodeKind::RegularFile => "file", NodeKind::CharDevice => "cdev" };
            let _ = write!(b, "{} {:>6} B  {}", k, n.data.len(), n.path);
            t.push_line(b.as_str());
            shown += 1;
        }
        return false;
    }
    if let Some(path) = cmd.strip_prefix("cat ") {
        if let Some(bytes) = fs::read_file(path.trim()) {
            if let Ok(txt) = core::str::from_utf8(bytes) {
                for l in txt.lines().take(10) { t.push_line(l); }
            } else {
                t.push_line("[binary data]");
            }
        } else {
            t.push_line("cat: file not found");
        }
        return false;
    }
    if cmd == "ps" {
        let mut n = 0usize;
        for tk in task::snapshot_tasks().iter() {
            if tk.state != task::TaskState::Unused && n < 10 {
                let mut b = LineBuf::<84>::new();
                let _ = write!(b, "pid={:<3} port={:<3} {:<8?} {}", tk.pid, tk.task_port, tk.state, tk.name);
                t.push_line(b.as_str());
                n += 1;
            }
        }
        return false;
    }
    if cmd == "services" {
        let mut b = LineBuf::<84>::new();
        let _ = write!(b, "Gumball running daemons: {} (open Activity Monitor -> Services for full list)", services::running_count());
        t.push_line(b.as_str());
        for s in services::snapshot().iter().take(8) {
            if s.state != services::ServiceState::Unused {
                let mut sb = LineBuf::<84>::new();
                let _ = write!(sb, "  pid={:<2} {:<24} {}", s.pid, s.domain, s.desc);
                t.push_line(sb.as_str());
            }
        }
        return false;
    }
    if cmd == "drivers" {
        let (live, total) = drivers::counts();
        let mut b = LineBuf::<84>::new();
        let _ = write!(b, "Drivers: {} registered ({} live hardware, {} standby)", total, live, total - live);
        t.push_line(b.as_str());
        let mut shown = 0usize;
        for d in drivers::snapshot().iter() {
            if d.active && d.state == drivers::DriverState::Live && shown < 8 {
                let mut db = LineBuf::<84>::new();
                let _ = write!(db, "  [LIVE] {:<20} {:<10?} base={:#x}", d.name, d.class, d.base_addr);
                t.push_line(db.as_str());
                shown += 1;
            }
        }
        return false;
    }
    if cmd == "diskutil" {
        for v in diskutil::volumes().iter() {
            let mut b = LineBuf::<84>::new();
            let _ = write!(b, "  {:<8} {:<12} {:<7} {:<10} {}/{} MiB", v.id, v.label, v.fs_type, v.mount_point, v.used_mib, v.total_mib);
            t.push_line(b.as_str());
        }
        return false;
    }
    if cmd == "audio" {
        let a = drivers::audio::snapshot();
        let mut b = LineBuf::<84>::new();
        let _ = write!(b, "[audiod] sink={} vol={}% muted={} frames={}", drivers::audio::active_sink_name(), a.volume_pct, a.muted, a.frames_played);
        t.push_line(b.as_str());
        return false;
    }
    if let Some(arg) = cmd.strip_prefix("vol ") {
        if let Ok(v) = arg.trim().parse::<u8>() {
            drivers::audio::set_volume(v);
            let mut b = LineBuf::<84>::new();
            let _ = write!(b, "[audiod] Volume set to {}%", drivers::audio::snapshot().volume_pct);
            t.push_line(b.as_str());
        }
        return false;
    }
    if cmd == "chime" || cmd == "beep" {
        drop(t);
        let f = drivers::audio::play_chime();
        let mut t2 = TERM.lock();
        let mut b = LineBuf::<84>::new();
        let _ = write!(b, "[audiod] Played HDA chime ({} PCM frames).", f);
        t2.push_line(b.as_str());
        return false;
    }
    if let Some(msg) = cmd.strip_prefix("notify send ") {
        let id = notify::push("Terminal", "Notification", msg.trim(), notify::Urgency::Normal);
        let mut b = LineBuf::<84>::new();
        let _ = write!(b, "[notifyd] Dispatched notification #{} (visible in top-right).", id);
        t.push_line(b.as_str());
        return false;
    }
    if cmd == "notify" {
        let (items, dnd) = notify::snapshot();
        let mut b = LineBuf::<84>::new();
        let _ = write!(b, "[notifyd] DND={} active={}", dnd, notify::count());
        t.push_line(b.as_str());
        for n in items.iter() {
            if n.active {
                let mut nb = LineBuf::<84>::new();
                let _ = write!(nb, "  #{} [{}] {} - {}", n.id, n.app, n.title, n.body_str());
                t.push_line(nb.as_str());
            }
        }
        return false;
    }
    if cmd == "notify clear" {
        notify::clear_all();
        t.push_line("[notifyd] Cleared all notifications.");
        return false;
    }
    if cmd == "lpm" || cmd == "lpm list" {
        for p in appmgr::snapshot_packages().iter() {
            let mut b = LineBuf::<84>::new();
            let _ = write!(b, "  {:<18} -> {:<16} v{} installed={}", p.pkg_file, p.bundle_file, p.version, p.installed);
            t.push_line(b.as_str());
        }
        return false;
    }
    if let Some(arg) = cmd.strip_prefix("lpm install ") {
        match appmgr::install_lpk(arg.trim()) {
            Ok(b) => {
                let mut lb = LineBuf::<84>::new();
                let _ = write!(lb, "[appmgrd] Installed /Applications/{} v{}", b.bundle_file, b.version);
                t.push_line(lb.as_str());
            }
            Err(e) => t.push_line(e),
        }
        return false;
    }
    if let Some(arg) = cmd.strip_prefix("lpm remove ") {
        match appmgr::uninstall_lap(arg.trim()) {
            Ok(f) => {
                let mut lb = LineBuf::<84>::new();
                let _ = write!(lb, "[appmgrd] Removed /Applications/{}", f);
                t.push_line(lb.as_str());
            }
            Err(e) => t.push_line(e),
        }
        return false;
    }
    if cmd == "pmset" {
        let p = clipboard::power_snapshot();
        let mut b = LineBuf::<84>::new();
        let _ = write!(b, "[powerd] profile={:?} | ac={} | cpu={}C", p.profile, p.ac_connected, p.cpu_temp_c);
        t.push_line(b.as_str());
        return false;
    }
    if cmd == "pmset low" { clipboard::set_power_profile(clipboard::PowerProfile::LowPower); t.push_line("[powerd] Profile: LowPower"); return false; }
    if cmd == "pmset balanced" { clipboard::set_power_profile(clipboard::PowerProfile::Balanced); t.push_line("[powerd] Profile: Balanced"); return false; }
    if cmd == "pmset perf" { clipboard::set_power_profile(clipboard::PowerProfile::Performance); t.push_line("[powerd] Profile: Performance"); return false; }
    if cmd == "sysctl" {
        let (live, total) = drivers::counts();
        let mut b = LineBuf::<84>::new();
        let _ = write!(b, "kern.os=Lucid 0.18.0 | arch={} | drivers={}/{} | ipc_ports={}", crate::arch::ARCH_NAME, live, total, ipc::active_port_count());
        t.push_line(b.as_str());
        return false;
    }
    if cmd == "reboot" { drivers::power::reboot(); }
    if cmd == "halt" { crate::arch::halt_forever(); }

    let mut err = LineBuf::<84>::new();
    let _ = write!(err, "gsh: command not found: '{}'", cmd);
    t.push_line(err.as_str());
    false
}

// ----------------------------------------------------------------------------
// 2. Real Interactive Calculator (`AppIcon::Calculator`)
// ----------------------------------------------------------------------------
#[derive(Clone, Copy)]
pub struct CalcState {
    pub acc: i64,
    pub cur: i64,
    pub op: u8,
    pub entering: bool,
    pub div_zero: bool,
}

static CALC: SpinLock<CalcState> = SpinLock::new(CalcState {
    acc: 0,
    cur: 0,
    op: 0,
    entering: false,
    div_zero: false,
});

pub fn calc_snapshot() -> CalcState { *CALC.lock() }

fn calc_apply(acc: i64, cur: i64, op: u8) -> Result<i64, ()> {
    match op {
        b'+' => Ok(acc.saturating_add(cur)),
        b'-' => Ok(acc.saturating_sub(cur)),
        b'x' | b'*' => Ok(acc.saturating_mul(cur)),
        b'/' => if cur == 0 { Err(()) } else { Ok(acc / cur) },
        b'%' => if cur == 0 { Err(()) } else { Ok(acc % cur) },
        _ => Ok(cur),
    }
}

pub fn calc_press(key: &str) {
    let mut c = CALC.lock();
    if key == "AC" {
        *c = CalcState { acc: 0, cur: 0, op: 0, entering: false, div_zero: false };
        return;
    }
    c.div_zero = false;
    if key.len() == 1 {
        let b = key.as_bytes()[0];
        if b.is_ascii_digit() {
            let d = (b - b'0') as i64;
            if c.entering {
                c.cur = c.cur.saturating_mul(10).saturating_add(if c.cur < 0 { -d } else { d });
            } else {
                c.cur = d;
                c.entering = true;
            }
            return;
        }
    }
    match key {
        "DEL" => { c.cur /= 10; }
        "+/-" => { c.cur = c.cur.saturating_neg(); }
        "+" | "-" | "x" | "*" | "/" | "%" => {
            if c.op != 0 && c.entering {
                match calc_apply(c.acc, c.cur, c.op) {
                    Ok(v) => { c.acc = v; c.cur = v; }
                    Err(()) => { c.div_zero = true; c.acc = 0; c.cur = 0; c.op = 0; c.entering = false; return; }
                }
            } else {
                c.acc = c.cur;
            }
            c.op = key.as_bytes()[0];
            c.entering = false;
        }
        "=" => {
            if c.op != 0 {
                match calc_apply(c.acc, c.cur, c.op) {
                    Ok(v) => { c.cur = v; c.acc = v; }
                    Err(()) => { c.div_zero = true; c.acc = 0; c.cur = 0; }
                }
                c.op = 0;
                c.entering = false;
            }
        }
        _ => {}
    }
}

// ----------------------------------------------------------------------------
// 3. Real Activity Monitor Tab State (`AppIcon::Monitor`)
// ----------------------------------------------------------------------------
static MONITOR_TAB: SpinLock<u8> = SpinLock::new(0);
pub fn monitor_tab() -> u8 { *MONITOR_TAB.lock() }
pub fn set_monitor_tab(t: u8) { *MONITOR_TAB.lock() = t.min(3); }

// ----------------------------------------------------------------------------
// 4. Interactive Files Browser State (`AppIcon::Files`)
// ----------------------------------------------------------------------------
pub const FILE_DIRS: [(&str, &str); 6] = [
    ("Home",         "/home/lucid/"),
    ("Downloads",    "/home/lucid/Downloads/"),
    ("Applications", "/Applications/"),
    ("System /etc",  "/etc/"),
    ("Kernel /proc", "/proc/"),
    ("Devices /dev", "/dev/"),
];

static FILES_STATE: SpinLock<(usize, usize)> = SpinLock::new((0, 0));
pub fn files_state() -> (usize, usize) { *FILES_STATE.lock() }
pub fn set_files_dir(idx: usize) {
    let mut s = FILES_STATE.lock();
    s.0 = idx.min(FILE_DIRS.len() - 1);
    s.1 = 0;
}
pub fn set_files_row(row: usize) { FILES_STATE.lock().1 = row; }

// ----------------------------------------------------------------------------
// 5. Editable Notes Scratchpad State (`AppIcon::Notes`)
// ----------------------------------------------------------------------------
pub struct NotesBuffer {
    pub buf: [u8; 512],
    pub len: usize,
    pub loaded: bool,
}
impl NotesBuffer {
    const fn new() -> Self { Self { buf: [0; 512], len: 0, loaded: false } }
    fn ensure_loaded(&mut self) {
        if !self.loaded {
            self.loaded = true;
            if let Some(raw) = fs::read_file("/home/lucid/notes.md") {
                let n = raw.len().min(512);
                self.buf[..n].copy_from_slice(&raw[..n]);
                self.len = n;
            }
        }
    }
}
static NOTES: SpinLock<NotesBuffer> = SpinLock::new(NotesBuffer::new());

pub fn notes_snapshot() -> ([u8; 512], usize) {
    let mut n = NOTES.lock();
    n.ensure_loaded();
    (n.buf, n.len)
}

pub fn notes_on_key(ch: u8) {
    let mut n = NOTES.lock();
    n.ensure_loaded();
    match ch {
        0x08 | 0x7f => { if n.len > 0 { n.len -= 1; } }
        b'\r' | b'\n' => { if n.len < 512 { let i = n.len; n.buf[i] = b'\n'; n.len += 1; } }
        0x20..=0x7e => { if n.len < 512 { let i = n.len; n.buf[i] = ch; n.len += 1; } }
        _ => {}
    }
}
