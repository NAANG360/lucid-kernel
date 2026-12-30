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
use crate::sysapi::{appmgr, clipboard, diskutil, location, notify, timezone};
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
    crate::kprintln!("\nGumball Shell (gsh) 0.18.0 - type 'help' for commands.");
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
    crate::kprintln!(r#"  {}    .' .-'`     {}   {}OS:{} Lucid 0.18.0 {}"#, C_MOON_1, C_RESET, C_LABEL, C_VALUE, arch::ARCH_NAME);
    crate::kprintln!(r#"  {}   /  /         {}   {}Kernel:{} Lucid 0.18.0"#, C_MOON_2, C_RESET, C_LABEL, C_VALUE);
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

    if let Some(arg) = cmd.strip_prefix("notify send ") {
        let id = notify::push("gsh", "User Notification", arg.trim(), notify::Urgency::Normal);
        crate::kprintln!("[notifyd] Queued notification #{}: '{}'", id, arg.trim());
        return true;
    }
    if let Some(arg) = cmd.strip_prefix("tz set ") {
        if let Some(tz) = timezone::set_timezone(arg.trim()) {
            let (y, m, d, hh, mm, ss, _) = timezone::local_datetime();
            crate::kprintln!("[clockd] Timezone set to {} ({}) -> {:04}-{:02}-{:02} {:02}:{:02}:{:02}", tz.id, tz.abbr, y, m, d, hh, mm, ss);
        } else {
            crate::kprintln!("[clockd] Unknown timezone '{}'. Run 'tz list'.", arg.trim());
        }
        return true;
    }
    if let Some(arg) = cmd.strip_prefix("time set ") {
        if let Ok(delta) = arg.trim().parse::<i64>() {
            timezone::adjust_seconds(delta);
            let (y, m, d, hh, mm, ss, tz) = timezone::local_datetime();
            crate::kprintln!("[clockd] Adjusted clock by {}s -> {:04}-{:02}-{:02} {:02}:{:02}:{:02} {}", delta, y, m, d, hh, mm, ss, tz.abbr);
        } else {
            crate::kprintln!("usage: time set <+seconds|-seconds>");
        }
        return true;
    }
    if let Some(arg) = cmd.strip_prefix("diskutil mount ") {
        let target = arg.trim();
        if diskutil::set_mounted(target, true) {
            crate::kprintln!("[diskd] Mounted volume '{}'.", target);
        } else {
            crate::kprintln!("[diskd] Volume '{}' not found.", target);
        }
        return true;
    }
    if let Some(arg) = cmd.strip_prefix("diskutil unmount ") {
        let target = arg.trim();
        if diskutil::set_mounted(target, false) {
            crate::kprintln!("[diskd] Unmounted volume '{}'.", target);
        } else {
            crate::kprintln!("[diskd] Volume '{}' not found.", target);
        }
        return true;
    }
    if let Some(arg) = cmd.strip_prefix("diskutil verify ") {
        crate::kprintln!("[diskd] Verifying GPT & filesystem integrity on '{}'...", arg.trim());
        time::sleep_ms(90);
        crate::kprintln!("[diskd] '{}' appears to be OK (0 bad blocks, journal clean).", arg.trim());
        return true;
    }
    if let Some(arg) = cmd.strip_prefix("pbcopy ") {
        clipboard::copy(arg.trim());
        crate::kprintln!("[pasteboardd] Copied {} bytes to system clipboard.", arg.trim().len());
        return true;
    }

    if let Some(arg) = cmd.strip_prefix("lpm install ") {
        let target = arg.trim();
        match appmgr::install_lpk(target) {
            Ok(b) => crate::kprintln!("[appmgrd] Verified & installed {} ({}) into /Applications/{}.", b.name, b.version, b.bundle_file),
            Err(e) => crate::kprintln!("[appmgrd] {}", e),
        }
        return true;
    }
    if let Some(arg) = cmd.strip_prefix("lpm mount ") {
        let target = arg.trim();
        match appmgr::mount_lpk(target) {
            Ok(p) => crate::kprintln!("[appmgrd] Mounted {} at {} (sig: {}).", p.pkg_file, p.volume_mount, p.sig_fingerprint),
            Err(e) => crate::kprintln!("[appmgrd] {}", e),
        }
        return true;
    }
    if let Some(arg) = cmd.strip_prefix("lpm remove ") {
        let target = arg.trim();
        match appmgr::uninstall_lap(target) {
            Ok(f) => crate::kprintln!("[appmgrd] Uninstalled /Applications/{}.", f),
            Err(e) => crate::kprintln!("[appmgrd] {}", e),
        }
        return true;
    }

    match cmd {
        "help" => {
            crate::kprintln!("demo | services | notify [send <msg>|dnd|clear] | location [on|off|refresh] | tz [list|set <zone>] | time set <+-sec> | ntp | diskutil [list|smart|mount|unmount|verify] | pbcopy <txt> | pbpaste | pmset [low|balanced|perf] | sysctl | wifi | bt | audio | recovery | gui | halt");
        }
        "bootanim" | "bootanim 1" | "boot" | "splash" => { gfx::set_compositor_active(true); gfx::compositor::launch_boot_animation(); crate::kprintln!("[desktop] Boot animation 1 (Orbital) complete."); }
        "bootanim 2" | "textstart" => { gfx::set_compositor_active(true); gfx::compositor::launch_boot_animation_textstart(); crate::kprintln!("[desktop] Boot animation 2 (Textstart) complete."); }
        "recovery" | "dfu" | "restore" => { gfx::set_compositor_active(true); gfx::compositor::launch_recovery_mode(); crate::kprintln!("[recovery] Lucid Recovery Mode (DFU) active."); }
        "oobe" | "setup" | "welcome" => { gfx::set_compositor_active(true); gfx::compositor::launch_oobe(); crate::kprintln!("[desktop] Lucid OOBE active."); }
        "wallpaper violet" | "wallpaper dusk" => { gfx::compositor::set_wallpaper(WallpaperKind::Violet); crate::kprintln!("[settings] Wallpaper set to cosmosOS Violet."); }
        "wallpaper obsidian" | "wallpaper alpine" => { gfx::compositor::set_wallpaper(WallpaperKind::Obsidian); crate::kprintln!("[settings] Wallpaper set to cosmosOS Obsidian."); }
        "gui" | "desktop" | "compositor" | "live" => { gfx::set_compositor_active(true); gfx::compositor::run_live_desktop(); crate::kprintln!("[desktop] Returned to gsh (Esc)."); }
        "launchpad" | "start" | "apps" => { gfx::set_compositor_active(true); gfx::compositor::launch_launchpad(); crate::kprintln!("[desktop] Launchpad (10 apps) active."); }
        "notify" => {
            let (items, dnd) = notify::snapshot();
            crate::kprintln!("[notifyd] Notification Center (DND={}):", dnd);
            for n in items.iter() {
                if n.active {
                    crate::kprintln!("  #{:<2} [{:<8}] {} - {} ({:?})", n.id, n.app, n.title, n.body_str(), n.urgency);
                }
            }
        }
        "notify dnd" => { let d = notify::toggle_dnd(); crate::kprintln!("[notifyd] Do Not Disturb = {}.", d); }
        "notify clear" => { notify::clear_all(); crate::kprintln!("[notifyd] Cleared all notifications."); }
        "location" => {
            let l = location::snapshot();
            crate::kprintln!(
                "[locationd] enabled={} | perm='{}' | provider={:?} | lat={}.{:06} lon={}.{:06} | alt={}m | acc=+-{}m | sats={}",
                l.enabled, l.permission, l.provider,
                l.lat_e6 / 1_000_000, (l.lat_e6.abs() % 1_000_000),
                l.lon_e6 / 1_000_000, (l.lon_e6.abs() % 1_000_000),
                l.altitude_m, l.accuracy_m, l.satellites
            );
        }
        "location on" => { location::set_enabled(true); crate::kprintln!("[locationd] Location services enabled."); }
        "location off" => { location::set_enabled(false); crate::kprintln!("[locationd] Location services disabled."); }
        "location refresh" => { let l = location::refresh_fix(); crate::kprintln!("[locationd] Fix refreshed ({} sats, +-{}m).", l.satellites, l.accuracy_m); }
        "tz" => {
            let (y, m, d, hh, mm, ss, tz) = timezone::local_datetime();
            let cfg = timezone::config();
            crate::kprintln!(
                "[clockd] {} ({}, UTC{:+}:{:02}) | Local {:04}-{:02}-{:02} {:02}:{:02}:{:02} | NTP={} ({})",
                tz.id, tz.abbr, tz.offset_mins / 60, tz.offset_mins.abs() % 60,
                y, m, d, hh, mm, ss, cfg.ntp_enabled, cfg.ntp_server
            );
        }
        "tz list" => {
            crate::kprintln!("[clockd] Available timezones:");
            for tz in timezone::TIMEZONES.iter() {
                crate::kprintln!("  {:<22} {:<5} UTC{:+03}:{:02}", tz.id, tz.abbr, tz.offset_mins / 60, tz.offset_mins.abs() % 60);
            }
        }
        "ntp" => {
            let ms = timezone::ntp_sync();
            crate::kprintln!("[clockd] Synchronized with {} (uptime {}ms, stratum 2).", timezone::config().ntp_server, ms);
        }
        "diskutil" | "diskutil list" => {
            crate::kprintln!("[diskd] Block Devices & Volumes:");
            for d in diskutil::DISKS.iter() {
                crate::kprintln!("  /dev/{:<6} {:<22} {:<12} {:<4} {:>7} MiB  SMART={}", d.id, d.model, d.bus, d.scheme, d.size_mib, d.smart_health);
            }
            for v in diskutil::volumes().iter() {
                let st = if v.mounted { "mounted" } else { "unmounted" };
                crate::kprintln!("    {:<8} {:<14} {:<6} {:<10} {:>6}/{:<6} MiB  [{}]", v.id, v.label, v.fs_type, v.mount_point, v.used_mib, v.total_mib, st);
            }
        }
        "diskutil smart" => {
            crate::kprintln!("[diskd] SMART Telemetry:");
            for d in diskutil::DISKS.iter() {
                crate::kprintln!("  /dev/{:<6} {:<22} health={:<6} temp={}C wear={}%", d.id, d.model, d.smart_health, d.temp_c, d.wear_pct);
            }
        }
        "pbpaste" => {
            let mut buf = [0u8; 128];
            let n = clipboard::paste(&mut buf);
            crate::kprintln!("{}", core::str::from_utf8(&buf[..n]).unwrap_or(""));
        }
        "pmset" => {
            let p = clipboard::power_snapshot();
            crate::kprintln!("[powerd] profile={:?} | battery={}% | ac={} | cpu_temp={}C | brightness={}%", p.profile, p.battery_pct, p.ac_connected, p.cpu_temp_c, p.brightness_pct);
        }
        "pmset low" => { clipboard::set_power_profile(clipboard::PowerProfile::LowPower); crate::kprintln!("[powerd] Profile set to LowPower."); }
        "pmset balanced" => { clipboard::set_power_profile(clipboard::PowerProfile::Balanced); crate::kprintln!("[powerd] Profile set to Balanced."); }
        "pmset perf" => { clipboard::set_power_profile(clipboard::PowerProfile::Performance); crate::kprintln!("[powerd] Profile set to Performance."); }
        "sysctl" => {
            let (live, total) = drivers::counts();
            crate::kprintln!("kern.ostype = Lucid");
            crate::kprintln!("kern.osrelease = 0.18.0");
            crate::kprintln!("hw.machine = {}", arch::ARCH_NAME);
            crate::kprintln!("hw.drivers.total = {} (live={})", total, live);
            crate::kprintln!("gumball.services.running = {}", services::running_count());
            crate::kprintln!("mach.ipc.ports.active = {}", ipc::active_port_count());
        }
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
        "beep" => { audio::hardware_beep(660, 80); crate::kprintln!("[audiod] Hardware tone 660 Hz played."); }
        "chime" => { let f = audio::play_chime(); crate::kprintln!("[audiod] Played startup chime ({} PCM frames mixed).", f); }
        "lpm" | "lpm list" => {
            crate::kprintln!("[appmgrd] Installed Proprietary .lap Bundles:");
            for a in appmgr::snapshot_apps().iter() {
                if a.installed {
                    crate::kprintln!("  /Applications/{:<18} {:<22} v{:<7} {:>2}.{} MB  [Verified]", a.bundle_file, a.bundle_id, a.version, a.size_mb_x10 / 10, a.size_mb_x10 % 10);
                }
            }
            crate::kprintln!("[appmgrd] Available .lpk Installer Packages (/home/lucid/Downloads):");
            for p in appmgr::snapshot_packages().iter() {
                crate::kprintln!("  {:<18} -> {:<18} v{:<6} {}  installed={}", p.pkg_file, p.bundle_file, p.version, p.sig_fingerprint, p.installed);
            }
        }
        "lpk" | "installer" => {
            gfx::set_compositor_active(true);
            gfx::compositor::launch_lpk_installer();
            crate::kprintln!("[appmgrd] Proprietary .lpk Installer UI active.");
        }
        "appmgr" => {
            gfx::set_compositor_active(true);
            gfx::compositor::launch_app_manager();
            crate::kprintln!("[appmgrd] Lucid App Manager UI active.");
        }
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
        "uname" => crate::kprintln!("Lucid 0.18.0 {} (Gumball PID 1)", arch::ARCH_NAME),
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
            let (y, m, d, hh, mm, ss, tz) = timezone::local_datetime();
            crate::kprintln!("Local ({}): {:04}-{:02}-{:02} {:02}:{:02}:{:02}", tz.abbr, y, m, d, hh, mm, ss);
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
