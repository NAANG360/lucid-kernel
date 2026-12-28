#!/usr/bin/env python3
"""Full-system Lucid OS QEMU walkthrough recorder.

Drives Gumball Shell (gsh) through every boot animation, OOBE, desktop state,
application, theme/corner toggle, graphical kernel panic screen, and TTY
console while continuously capturing QEMU `ramfb` frames for MP4 video and
saving high-res milestone PNG screenshots along the way.
"""

import os
import shutil
import socket
import subprocess
import sys
import threading
import time
from PIL import Image

KERNEL = sys.argv[1] if len(sys.argv) > 1 else "target/lucid-aarch64-Image"
OUT_DIR = sys.argv[2] if len(sys.argv) > 2 else "walkthrough_out"
FRAMES_DIR = "/tmp/lucid_frames"
MON_SOCK = "/tmp/qemu-walkthrough-mon"
FPS = 12
FRAME_INTERVAL = 1.0 / FPS

os.makedirs(OUT_DIR, exist_ok=True)
shutil.rmtree(FRAMES_DIR, ignore_errors=True)
os.makedirs(FRAMES_DIR, exist_ok=True)
if os.path.exists(MON_SOCK):
    os.unlink(MON_SOCK)

# (filename_stem, title, list_of_gsh_commands, record_seconds_during_anim, hold_seconds_at_end)
SCENES = [
    ("01-boot-console",       "Boot & Neofetch",             ["neofetch"],                     1.4, 0.8),
    ("02-bootanim-orbital",   "Boot Animation 1 (Orbital)",  ["bootanim 1"],                   2.4, 0.8),
    ("03-bootanim-textstart", "Boot Animation 2 (Textstart)",["bootanim 2"],                   2.2, 0.8),
    ("04-oobe",               "Native OOBE (Lucid Setup)",   ["oobe"],                         1.6, 1.0),
    ("05-desktop-violet",     "Desktop (cosmosOS Violet)",   ["gui"],                          1.6, 1.0),
    ("06-launchpad",          "Launchpad (10 Apps)",         ["launchpad"],                    1.6, 1.0),
    ("07-files-prism",        "Files (Media Previews) & Prism", ["files"],                     1.6, 1.0),
    ("08-media",              "Media Player",                ["media"],                        1.4, 0.8),
    ("09-calculator",         "Calculator",                  ["calc"],                         1.4, 0.8),
    ("10-clock",              "Clock (Live RTC UTC)",        ["clock"],                        1.4, 0.8),
    ("11-notes",              "Notes (VFS-backed)",          ["notes"],                        1.4, 0.8),
    ("12-settings-violet",    "Settings (Violet / Rounded)", ["settings"],                     1.4, 0.8),
    ("13-desktop-obsidian",   "Desktop (cosmosOS Obsidian)", ["wallpaper obsidian", "gui"],    1.6, 0.9),
    ("14-settings-sharp",     "Settings (Obsidian / Sharp)", ["corners sharp", "settings"],    1.4, 0.9),
    ("15-panic-screen",       "Kernel Panic Handler",        ["panicscreen"],                  1.0, 1.0),
    ("16-tty-shell",          "TTY Console & Clean Halt",    ["tty", "kmod", "ps"],            1.2, 0.6),
]

qemu_cmd = [
    "qemu-system-aarch64",
    "-M", "virt",
    "-cpu", "cortex-a53",
    "-m", "512M",
    "-device", "ramfb",
    "-device", "virtio-rng-device",
    "-device", "virtio-keyboard-device",
    "-device", "virtio-mouse-device",
    "-display", "none",
    "-monitor", f"unix:{MON_SOCK},server,nowait",
    "-serial", "stdio",
    "-kernel", KERNEL,
]

log_path = os.path.join(OUT_DIR, "qemu.log")
log_file = open(log_path, "wb")

proc = subprocess.Popen(
    qemu_cmd,
    stdin=subprocess.PIPE,
    stdout=log_file,
    stderr=subprocess.STDOUT,
)

# Wait for QEMU monitor socket
for _ in range(100):
    if os.path.exists(MON_SOCK):
        break
    time.sleep(0.05)

mon = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
mon.connect(MON_SOCK)
mon.settimeout(5.0)

def drain_prompt():
    buf = b""
    while b"(qemu)" not in buf:
        chunk = mon.recv(4096)
        if not chunk:
            break
        buf += chunk
    return buf

drain_prompt()

frame_idx = 0
last_ppm = None

def snap_frame():
    global frame_idx, last_ppm
    frame_idx += 1
    ppm = os.path.join(FRAMES_DIR, f"f_{frame_idx:05d}.ppm")
    mon.sendall(f"screendump {ppm}\n".encode("ascii"))
    drain_prompt()
    if os.path.exists(ppm) and os.path.getsize(ppm) > 0:
        last_ppm = ppm
    return ppm

def record_for(seconds):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        t0 = time.monotonic()
        snap_frame()
        dt = time.monotonic() - t0
        if dt < FRAME_INTERVAL:
            time.sleep(FRAME_INTERVAL - dt)

def send_cmd(cmd):
    proc.stdin.write((cmd + "\n").encode("ascii"))
    proc.stdin.flush()

# Record initial kernel boot sequence
print("[walkthrough] Recording initial boot...")
record_for(1.6)

captured_shots = []
for stem, title, cmds, anim_secs, hold_secs in SCENES:
    print(f"[walkthrough] Scene: {stem} ({title}) -> {cmds}")
    for c in cmds:
        send_cmd(c)
        time.sleep(0.08)
    record_for(anim_secs)
    # Capture crisp milestone PNG
    snap_frame()
    if last_ppm and os.path.exists(last_ppm):
        png_path = os.path.join(OUT_DIR, f"{stem}.png")
        im = Image.open(last_ppm)
        im.save(png_path, optimize=True)
        captured_shots.append((stem, title, f"{stem}.png"))
        print(f"  -> saved {png_path} ({os.path.getsize(png_path)} B)")
    # Hold on the settled frame so viewers can read the UI in the video
    record_for(hold_secs)

# Clean halt
send_cmd("halt")
time.sleep(0.5)
try:
    mon.sendall(b"quit\n")
except Exception:
    pass
mon.close()
try:
    proc.stdin.close()
except Exception:
    pass
try:
    proc.wait(timeout=5)
except subprocess.TimeoutExpired:
    proc.kill()
    proc.wait()
log_file.close()

print(f"[walkthrough] Captured {frame_idx} video frames and {len(captured_shots)} milestone PNGs.")

# Encode MP4 video (H.264 yuv420p + faststart for universal playback)
mp4_path = os.path.join(OUT_DIR, "lucid-walkthrough.mp4")
subprocess.run(
    [
        "ffmpeg", "-y",
        "-framerate", str(FPS),
        "-i", os.path.join(FRAMES_DIR, "f_%05d.ppm"),
        "-c:v", "libx264",
        "-preset", "medium",
        "-crf", "20",
        "-pix_fmt", "yuv420p",
        "-movflags", "+faststart",
        mp4_path,
    ],
    check=True,
)
print(f"[walkthrough] Encoded {mp4_path} ({os.path.getsize(mp4_path)} B)")

# Encode compact 640px preview GIF for inline README viewing
gif_path = os.path.join(OUT_DIR, "lucid-walkthrough-preview.gif")
subprocess.run(
    [
        "ffmpeg", "-y",
        "-framerate", str(FPS),
        "-i", os.path.join(FRAMES_DIR, "f_%05d.ppm"),
        "-vf", "fps=6,scale=640:-1:flags=lanczos,split[s0][s1];[s0]palettegen=max_colors=128[p];[s1][p]paletteuse=dither=bayer",
        gif_path,
    ],
    check=True,
)
print(f"[walkthrough] Encoded {gif_path} ({os.path.getsize(gif_path)} B)")

# Generate visual gallery README.md for the walkthrough branch
readme_lines = [
    "# Lucid OS — Full System Walkthrough",
    "",
    "Automated QEMU AArch64 walkthrough covering boot animations, OOBE, desktop, all apps, themes, graphical kernel panic, and TTY console.",
    "",
    "## Walkthrough Video",
    "- **Full 1280×720 MP4:** [`lucid-walkthrough.mp4`](./lucid-walkthrough.mp4)",
    "- **Serial Boot Log:** [`qemu.log`](./qemu.log)",
    "",
    "![Lucid OS Walkthrough Preview](./lucid-walkthrough-preview.gif)",
    "",
    "## Milestone Screenshots",
    "",
]
for stem, title, fname in captured_shots:
    readme_lines.append(f"### {title}")
    readme_lines.append(f"![{title}](./{fname})")
    readme_lines.append("")

with open(os.path.join(OUT_DIR, "README.md"), "w") as f:
    f.write("\n".join(readme_lines))
print("[walkthrough] Wrote gallery README.md")
