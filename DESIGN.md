# Lucid OS & Gumball Visual Design Contract (`DESIGN.md`)

This document is the design contract for all graphical output in Lucid Kernel,
Gumball, and future Lucid-OS UI surfaces. Every framebuffer screen, boot splash,
compositor window, and shell surface should follow these rules so the OS feels
like an intentional workstation system rather than generic AI-generated chrome.

## Principles
1. **Grounded in systems software, not marketing templates.**
   No decorative gradients, no neon glows, no pill badges, no all-caps piped
   header strings (`A | B | C`), and no purple/indigo-on-slate defaults.
2. **Neutral ground, semantic accents only.**
   Color is reserved for meaning (pass/status, active prompt, section boundary),
   never decoration.
3. **Typography & legibility first.**
   Use proper 1:2 aspect-ratio monospace glyphs (`8x16` or higher), generous
   margins, and consistent line leading so text reads cleanly at HD (1280x720+).
4. **Lucid stands on its own identity.**
   Boot banners, `uname`, `fetch`, and `/etc/os-release` identify the system as
   **Lucid** / **Gumball**. Foreign compatibility layers (Linux / Darwin) are
   only mentioned when initializing those subsystems or loading their modules.

## Core Palette (Workstation Charcoal)
| Role | Hex | Usage |
|---|---|---|
| Ground | `#141517` | Primary framebuffer & console background |
| Surface | `#1B1D20` | Subtle top status strip / window chrome |
| Hairline | `#2B2E33` | 1 px structural dividers |
| Primary Ink | `#E6E6E2` | Standard console text & labels |
| Muted Ink | `#8B9098` | Secondary metadata, timestamps, paths |
| Semantic Pass | `#68B97A` | `[PASS]` indicators and healthy status |
| Semantic Info | `#6AA1D6` | Subsystem tags (`[boot]`, `[kmod]`, `[lucid]`) |
| Semantic Prompt | `#D8A24A` | Interactive `gumball#` prompt and warnings |
