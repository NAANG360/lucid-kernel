//! # Gumball Shell (`gsh`)

use crate::arch::{self, EarlyConsole};
use crate::drivers::{self, audio, bluetooth, wifi, DriverState};
use crate::gumball::services;
use crate::fs::{self, NodeKind};
use crate::gfx::{self, compositor::CornerStyle, wallpapers::WallpaperKind};
use crate::input::{self, InputEventKind};
use crate::kernel::{ipc, task};
use crate::kmod::{self, ModuleFormat};
use crate::mm;
use crate::time;
use crate::LUCID_CREATOR_MAGIC;

const MAX_CMD_LEN: usize = 128;

const C_RESET: &str = "\x1b[0m";
const C_MOON_1: &str = "\x1b[38;2;240;244;248m";
const C_MOON_2: &str = "\x1b[38;2;200;220;244m";
const C_MOON_3: &str = "\x1b[38;2;167;139;250m";
const C_MOON_4: &str = "\x1b[38;2;118;87;255m";
const C_LABEL: &str = "\x1b[38;2;167;139;250m";
const C_VALUE: &str = "\x1b[38;2;244;245;247m";

const SW_1: &str = "\x1b[48;2;118;87;255m   \x1b[0m";
const SW_2: &str = "\x1b[48;2;167;139;250m   \x1b[0m";
const SW_3: &str = "\x1b[48;2;118;217;235m   \x1b[0m";
const SW_4: &str = "\x1b[48;2;240;244;248m   \x1b[0m";
const SW_5: &str = "\x1b[48;2;92;184;120m   \x1b[0m";

pub fn run() -> ! {
    crate::kprintln!("\nGumball Shell (gsh) 0.9.8 - type 'help' for commands.");
    let mut buf = [0u8; MAX_CMD_LEN];

    loop {
        crate::kprint!("gumball# ");
        let len = read_line(&mut buf);
        if let Ok(line) = core::str::from_utf8(&buf[..len]) {
            let cmd = line.trim();
            if !cmd.is_empty() && !exec_cmd(cmd) {
                crate::kprintln!("[gsh] Halting Lucid Kernel cleanly.");
                arch::halt_forever();
            }
        }
    }
}

fn read_line(buf: &mut [u8; MAX_CMD_LEN]) -> usize {
    let mut len = 0usize;
    let console = EarlyConsole;
    loop {
        let ch = console.getc();
        match ch {
            b'\r' | b'\n' => { crate::kprintln!(); return len; }
            0x08 | 0x7f => { if len > 0 { len -= 1; crate::kprint!("\x08 \x08"); } }
            0x20..=0x7e => { if len < MAX_CMD_LEN { buf[len] = ch; len += 1; console.putc(ch); } }
            _ => {}
        }
    }
}

fn print_moon_fetch() {
    let (free, total) = mm::stats();
    let used_kib = (total - free) * 4;
    let total_kib = total * 4;
    let ms = time::uptime_ms();
    let mhz_w = time::freq_hz() / 1_000_000;
    let mhz_t = (time::freq_hz() % 1_000_000) / 100_000;
    let (live_drv, total_drv) = drivers::counts();
    let fb_desc = gfx::info();

    crate::kprintln!();
    crate::kprintln!("                     {}lucid{}@{}gumball{}", C_LABEL, C_VALUE, C_LABEL, C_RESET);
    crate::kprintln!(r#"  {}      _.._      {}   {}-------------{}"#, C_MOON_1, C_RESET, C_MOON_4, C_RESET);
    crate::kprintln!(r#"  {}    .' .-'`     {}   {}OS:{} Lucid 0.9.8 {}"#, C_MOON_1, C_RESET, C_LABEL, C_VALUE, arch::ARCH_NAME);
    crate::kprintln!(r#"  {}   /  /         {}   {}Kernel:{} Lucid 0.9.8"#, C_MOON_2, C_RESET, C_LABEL, C_VALUE);
    crate::kprintln!(r#"  {}   |  |         {}   {}Uptime:{} {}.{:03}s ({}.{} MHz)"#, C_MOON_2, C_RESET, C_LABEL, C_VALUE, ms / 1000, ms % 1000, mhz_w, mhz_t);
    crate::kprintln!(r#"  {}   \  '.___.;   {}   {}Formats:{} .lkx / .llib / .lbin"#, C_MOON_3, C_RESET, C_LABEL, C_VALUE);
    crate::kprintln!(r#"  {}    '._  _.'    {}   {}Drivers:{} {} ({} live)"#, C_MOON_3, C_RESET, C_LABEL, C_VALUE, total_drv, live_drv);
    crate::kprintln!(r#"  {}       ``       {}   {}Memory:{} {} KiB / {} KiB"#, C_MOON_4, C_RESET, C_LABEL, C_VALUE, used_kib, total_kib);
    if let Some(fb) = fb_desc {
        crate::kprintln!("                     {}Display:{} {}x{} ({})", C_LABEL, C_VALUE, fb.width, fb.height, fb.driver_name);
    }
    crate::kprintln!("                     {}VFS/IPC:{} {} nodes, {} ports", C_LABEL, C_VALUE, fs::node_count(), ipc::active_port_count());
    crate::kprintln!("                     {}{}{}{}{}{}", SW_1, SW_2, SW_3, SW_4, SW_5, C_RESET);
    crate::kprintln!();
}

fn exec_cmd(cmd: &str) -> bool {
    if let Some(path) = cmd.strip_prefix("cat ") {
        let target = path.trim();
        match fs::read_file(target) {
            Some(bytes) => {
                if let Ok(text) = core::str::from_utf8(bytes) {
                    crate::kprint!("{}", text);
                    if !text.ends_with('\n') { crate::kprintln!(); }
                }
            }
            None => crate::kprintln!("cat: {}: No such file", target),
        }
        return true;
    }

    if let Some(arg) = cmd.strip_prefix("wifi connect ") {
        let ssid = arg.trim();
        if wifi::connect(ssid) {
            crate::kprintln!("[wifid] Associated with '{}' (5 GHz, DHCP 192.168.1.42).", ssid);
        } else {
            crate::kprintln!("[wifid] Network '{}' not found. Run 'wifi scan'.", ssid);
        }
        return true;
    }
    if let Some(arg) = cmd.strip_prefix("vol ") {
        if let Ok(v) = arg.trim().parse::<u8>() {
            audio::set_volume(v);
            let st = audio::snapshot();
            crate::kprintln!("[audiod] Master volume set to {}% (sink: {}).", st.volume_pct, audio::active_sink_name());
        } else {
            crate::kprintln!("usage: vol <0-100>");
        }
        return true;
    }
    if let Some(arg) = cmd.strip_prefix("bt connect ") {
        if let Ok(idx) = arg.trim().parse::<usize>() {
            if bluetooth::connect(idx) {
                let st = bluetooth::snapshot();
                crate::kprintln!("[bluetoothd] Connected {} ({}).", st.devices[idx].name, st.devices[idx].profile);
            } else {
                crate::kprintln!("[bluetoothd] Invalid device index {}.", idx);
            }
        }
        return true;
    }

    match cmd {
        "help" => {
            crate::kprintln!("demo | services | wifi [on|off|scan|connect <ssid>] | bt [on|off|connect <n>] | audio | vol <0-100> | mute | chime | bootanim [1|2] | oobe | gui | launchpad | files | prism | settings | media | calc | clock | notes | drivers | ps | kmod | halt");
        }
        "bootanim" | "bootanim 1" | "boot" | "splash" => { gfx::set_compositor_active(true); gfx::compositor::launch_boot_animation(); crate::kprintln!("[desktop] Boot animation 1 (Orbital) complete."); }
        "bootanim 2" | "textstart" => { gfx::set_compositor_active(true); gfx::compositor::launch_boot_animation_textstart(); crate::kprintln!("[desktop] Boot animation 2 (Textstart) complete."); }
        "panicscreen" => { gfx::set_compositor_active(true); gfx::compositor::render_panic_screen("Simulated fatal page fault (EL1 Data Abort)", "src/mm/vmm.rs:142:9", arch::ARCH_NAME, LUCID_CREATOR_MAGIC); crate::kprintln!("[panic] Panic overlay preview active."); }
        "panic" => { panic!("Manual kernel panic triggered from gsh"); }
        "oobe" | "setup" | "welcome" => { gfx::set_compositor_active(true); gfx::compositor::launch_oobe(); crate::kprintln!("[desktop] Lucid OOBE active."); }
        "wallpaper violet" | "wallpaper dusk" => { gfx::compositor::set_wallpaper(WallpaperKind::Violet); crate::kprintln!("[settings] Wallpaper set to cosmosOS Violet."); }
        "wallpaper obsidian" | "wallpaper alpine" => { gfx::compositor::set_wallpaper(WallpaperKind::Obsidian); crate::kprintln!("[settings] Wallpaper set to cosmosOS Obsidian."); }
        "gui" | "desktop" | "compositor" => { gfx::set_compositor_active(true); gfx::compositor::launch_desktop(); crate::kprintln!("[desktop] Lucid 0.9.8 desktop active."); }
        "launchpad" | "start" | "apps" => { gfx::set_compositor_active(true); gfx::compositor::launch_launchpad(); crate::kprintln!("[desktop] Launchpad (10 apps) active."); }
        "services" | "launchctl" | "systemctl" => {
            for s in services::snapshot().iter() {
                if s.state != services::ServiceState::Unused {
                    crate::kprintln!("{:<22} pid={:<2} port={:<2} {:<8?} {}", s.domain, s.pid, s.port, s.state, s.desc);
                }
            }
            crate::kprintln!("Total running services: {}", services::running_count());
        }
        "wifi" => {
            let w = wifi::snapshot();
            crate::kprintln!(
                "[wifid] {} | state={:?} | ssid={} | ip={}.{}.{}.{} | reg={} | tx={} rx={}",
                w.iface, w.link, wifi::active_ssid(),
                w.ipv4[0], w.ipv4[1], w.ipv4[2], w.ipv4[3],
                w.reg_domain, w.tx_packets, w.rx_packets
            );
        }
        "wifi scan" => {
            let n = wifi::scan();
            crate::kprintln!("[wifid] Found {} networks:", n);
            for ap in wifi::SCAN_APS.iter() {
                crate::kprintln!("  {:<14} {}  {:<8} ch {:<3} {:>4} dBm  {} Mbps", ap.ssid, ap.bssid, ap.security, ap.channel, ap.rssi_dbm, ap.max_mbps);
            }
        }
        "wifi on" => { wifi::set_enabled(true); crate::kprintln!("[wifid] Radio enabled (wlan0 up)."); }
        "wifi off" => { wifi::set_enabled(false); crate::kprintln!("[wifid] Radio disabled (rfkill soft)."); }
        "bt" | "bluetooth" => {
            let b = bluetooth::snapshot();
            crate::kprintln!("[bluetoothd] {} ({}) | enabled={} | connected={}", b.adapter, b.host_name, b.enabled, bluetooth::connected_count());
            for (i, d) in b.devices.iter().enumerate() {
                crate::kprintln!("  [{}] {:<16} {}  {:<10} {:>3}%  paired={} conn={}", i, d.name, d.addr, d.profile, d.battery_pct, d.paired, d.connected);
            }
        }
        "bt on" => { bluetooth::set_enabled(true); crate::kprintln!("[bluetoothd] hci0 powered on."); }
        "bt off" => { bluetooth::set_enabled(false); crate::kprintln!("[bluetoothd] hci0 powered off."); }
        "audio" => {
            let a = audio::snapshot();
            crate::kprintln!(
                "[audiod] sink='{}' | vol={}% | muted={} | {}Hz/{}ch/{}b | streams={} | frames={}",
                audio::active_sink_name(), a.volume_pct, a.muted,
                a.format.sample_rate_hz, a.format.channels, a.format.bits_per_sample,
                a.active_streams, a.frames_played
            );
        }
        "mute" => { let m = audio::toggle_mute(); crate::kprintln!("[audiod] Muted={}.", m); }
        "chime" => { let f = audio::play_chime(); crate::kprintln!("[audiod] Played startup chime ({} PCM frames mixed).", f); }
        "demo" | "walkthrough" => { gfx::set_compositor_active(true); gfx::compositor::run_interactive_walkthrough(); crate::kprintln!("[desktop] Interactive walkthrough complete."); }
        "files" | "finder" => { gfx::set_compositor_active(true); gfx::compositor::launch_files(); crate::kprintln!("[desktop] Files app active."); }
        "prism" | "browser" => { gfx::set_compositor_active(true); gfx::compositor::launch_prism(); crate::kprintln!("[desktop] Prism browser active."); }
        "settings" => { gfx::set_compositor_active(true); gfx::compositor::launch_settings(); crate::kprintln!("[desktop] Settings active."); }
        "media" => { gfx::set_compositor_active(true); gfx::compositor::launch_media(); crate::kprintln!("[desktop] Media app active."); }
        "calc" | "calculator" => { gfx::set_compositor_active(true); gfx::compositor::launch_calculator(); crate::kprintln!("[desktop] Calculator app active."); }
        "clock" => { gfx::set_compositor_active(true); gfx::compositor::launch_clock(); crate::kprintln!("[desktop] Clock app active."); }
        "notes" => { gfx::set_compositor_active(true); gfx::compositor::launch_notes(); crate::kprintln!("[desktop] Notes app active."); }
        "corners sharp" => { gfx::compositor::set_corners(CornerStyle::Sharp); crate::kprintln!("[settings] Window corners set to Sharp."); }
        "corners rounded" => { gfx::compositor::set_corners(CornerStyle::Rounded); crate::kprintln!("[settings] Window corners set to Rounded."); }
        "tty" | "console" => { gfx::set_compositor_active(false); gfx::clear_console(); crate::kprintln!("[tty0] Returned to raw framebuffer console."); }
        "uname" => crate::kprintln!("Lucid 0.9.8 {} (Gumball PID 1)", arch::ARCH_NAME),
        "fetch" | "neofetch" => print_moon_fetch(),
        "drivers" | "lsdev" | "lspci" => {
            let (live, total) = drivers::counts();
            for d in drivers::snapshot().iter() {
                if d.active {
                    let st = match d.state { DriverState::Live => "Live", DriverState::Standby => "Standby" };
                    crate::kprintln!("{:<17} {:<11?} {}  {:#x}", d.name, d.class, st, d.base_addr);
                }
            }
            crate::kprintln!("Total: {} ({} live)", total, live);
        }
        "date" => {
            let unix = drivers::irq::rtc_unix_secs();
            let (y, m, d, hh, mm, ss) = drivers::irq::unix_to_utc(unix);
            crate::kprintln!("RTC UTC: {:04}-{:02}-{:02} {:02}:{:02}:{:02}", y, m, d, hh, mm, ss);
        }
        "time" | "uptime" => { let ms = time::uptime_ms(); crate::kprintln!("Uptime: {}.{:03}s", ms / 1000, ms % 1000); }
        "ls" => {
            for n in fs::snapshot_nodes().iter() {
                if n.active {
                    let kind = match n.kind { NodeKind::Directory => "dir ", NodeKind::RegularFile => "file", NodeKind::CharDevice => "cdev" };
                    crate::kprintln!("{}  {:<6} {}", kind, n.data.len(), n.path);
                }
            }
        }
        "input" => { input::push(InputEventKind::KeyDown { keycode: 0x1c, ascii: b'\n' }); let _ = input::pop(); }
        "ps" => {
            for t in task::snapshot_tasks().iter() {
                if t.state != task::TaskState::Unused { crate::kprintln!("{:<4} {:<8?} {}", t.pid, t.state, t.name); }
            }
        }
        "kmod" => {
            for m in kmod::snapshot_modules().iter() {
                if m.active {
                    let fmt = match m.format { ModuleFormat::LucidLkx => ".lkx", ModuleFormat::LinuxKo => ".ko", ModuleFormat::DarwinKext => ".kext" };
                    crate::kprintln!("{}  {}", fmt, m.name);
                }
            }
        }
        "mem" => { let (free, total) = mm::stats(); crate::kprintln!("PMM: {}/{} pages free", free, total); }
        "reboot" => drivers::power::reboot(),
        "halt" | "exit" | "shutdown" => return false,
        _ => crate::kprintln!("gsh: command not found: '{}'", cmd),
    }
    true
}
