#!/usr/bin/env python3
"""Continuous interactive Lucid OS QEMU walkthrough recorder.

Runs the kernel's real cursor-driven `demo` choreography (smooth cursor glides,
hover highlights, button clicks, 1:1 Figma Boot Animations & 3-stage OOBE,
separate Files and Prism windows, Launchpad, Calculator, live Settings theme
switching, and Apple iTunes/DFU-style Recovery Mode) while continuously capturing 16 FPS
frames into a fluid 1280x720 MP4 video and saving milestone PNGs whenever
`gsh` emits `[walkthrough:shot] <name>` on serial.
"""

import os
import queue
import re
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
FPS = 16
FRAME_INTERVAL = 1.0 / FPS

os.makedirs(OUT_DIR, exist_ok=True)
shutil.rmtree(FRAMES_DIR, ignore_errors=True)
os.makedirs(FRAMES_DIR, exist_ok=True)
if os.path.exists(MON_SOCK):
    os.unlink(MON_SOCK)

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
    stdout=subprocess.PIPE,
    stderr=subprocess.STDOUT,
)

shot_queue = queue.Queue()
demo_done = threading.Event()
boot_ready = threading.Event()

def serial_reader():
    for raw_line in proc.stdout:
        log_file.write(raw_line)
        log_file.flush()
        text = raw_line.decode("utf-8", errors="ignore").strip()
        if "Gumball Shell (gsh)" in text:
            boot_ready.set()
        m = re.search(r"\[walkthrough:shot\]\s+([A-Za-z0-9._-]+)", text)
        if m:
            shot_queue.put(m.group(1))
        if "[desktop] Interactive walkthrough complete." in text:
            demo_done.set()

reader_t = threading.Thread(target=serial_reader, daemon=True)
reader_t.start()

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
captured_shots = []

def snap_frame():
    global frame_idx
    frame_idx += 1
    ppm = os.path.join(FRAMES_DIR, f"f_{frame_idx:05d}.ppm")
    mon.sendall(f"screendump {ppm}\n".encode("ascii"))
    drain_prompt()
    return ppm

def save_shot(stem, ppm):
    if ppm and os.path.exists(ppm) and os.path.getsize(ppm) > 0:
        png_path = os.path.join(OUT_DIR, f"{stem}.png")
        Image.open(ppm).save(png_path, optimize=True)
        captured_shots.append((stem, f"{stem}.png"))
        print(f"  [shot] {stem}.png ({os.path.getsize(png_path)} B)")

def send_cmd(cmd):
    proc.stdin.write((cmd + "\n").encode("ascii"))
    proc.stdin.flush()

# 1. Wait for boot + neofetch while recording continuously
boot_ready.wait(timeout=14.0)
send_cmd("neofetch")
t_end = time.monotonic() + 1.2
last_ppm = None
while time.monotonic() < t_end:
    t0 = time.monotonic()
    last_ppm = snap_frame()
    dt = time.monotonic() - t0
    if dt < FRAME_INTERVAL:
        time.sleep(FRAME_INTERVAL - dt)
save_shot("01-boot-neofetch", last_ppm)

# 2. Launch continuous interactive cursor-driven demo
print("[walkthrough] Starting continuous interactive cursor demo...")
send_cmd("demo")

deadline = time.monotonic() + 120.0
while not demo_done.is_set() and time.monotonic() < deadline:
    t0 = time.monotonic()
    last_ppm = snap_frame()
    while not shot_queue.empty():
        stem = shot_queue.get_nowait()
        save_shot(stem, last_ppm)
    dt = time.monotonic() - t0
    if dt < FRAME_INTERVAL:
        time.sleep(FRAME_INTERVAL - dt)

# Drain any final queued milestone shots
while not shot_queue.empty():
    stem = shot_queue.get_nowait()
    save_shot(stem, last_ppm)

# 3. Return to TTY and halt cleanly
send_cmd("tty")
time.sleep(0.3)
last_ppm = snap_frame()
save_shot("16-tty-console", last_ppm)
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
reader_t.join(timeout=2)
log_file.close()

print(f"[walkthrough] Captured {frame_idx} continuous frames at {FPS} FPS and {len(captured_shots)} milestone PNGs.")

# Encode smooth 1280x720 MP4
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

# Encode 640px preview GIF
gif_path = os.path.join(OUT_DIR, "lucid-walkthrough-preview.gif")
subprocess.run(
    [
        "ffmpeg", "-y",
        "-framerate", str(FPS),
        "-i", os.path.join(FRAMES_DIR, "f_%05d.ppm"),
        "-vf", "fps=8,scale=640:-1:flags=lanczos,split[s0][s1];[s0]palettegen=max_colors=128[p];[s1][p]paletteuse=dither=bayer",
        gif_path,
    ],
    check=True,
)
print(f"[walkthrough] Encoded {gif_path} ({os.path.getsize(gif_path)} B)")

readme_lines = [
    "# Lucid OS — Interactive Cursor Walkthrough",
    "",
    "Continuous 16 FPS QEMU AArch64 recording showing real pointer glides, hover states, click ripples, 1:1 Figma Boot Animations & 3-stage OOBE, separate Files & Prism windows, Launchpad, Calculator, live Settings theme switching, and the Apple iTunes/DFU-style Recovery Mode screen.",
    "",
    "## Walkthrough Video",
    "- **Full 1280×720 MP4:** [`lucid-walkthrough.mp4`](./lucid-walkthrough.mp4)",
    "- **Serial Boot Log:** [`qemu.log`](./qemu.log)",
    "",
    "![Lucid OS Interactive Walkthrough Preview](./lucid-walkthrough-preview.gif)",
    "",
    "## Milestone Screenshots",
    "",
]
for stem, fname in captured_shots:
    readme_lines.append(f"### `{stem}`")
    readme_lines.append(f"![{stem}](./{fname})")
    readme_lines.append("")

with open(os.path.join(OUT_DIR, "README.md"), "w") as f:
    f.write("\n".join(readme_lines))
