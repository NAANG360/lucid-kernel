# Lucid OS & Gumball Visual Design Contract (`DESIGN.md`)

Design contract for Lucid Kernel, Gumball, and future Lucid-OS UI surfaces.

## 1. Raw Console (`tty0` / `fbcon`)
The kernel framebuffer console is a **real hardware console**, not a mock GUI:
- Full-bleed pure black (`#000000`) background — no top header bar, no hairline chrome, no rounded borders, no decorative banner boxes.
- Native `1:1` pixel-mapped `8x16` monospace grid (`8x16` px cells, `8 px` outer margins = `158x44` at `1280x720`).
- Hardware-style `8x2` underline cursor at the active input cell.
- Classic muted ANSI/tag ink: `#CCCCCC` primary text, `#E6E6E2` bright prompt/headers, `#68B97A` `[PASS]`, `#6AA1D6` `[boot]`/`[init]`/`[kmod]`, plus 24-bit ANSI SGR (`38;2;R;G;Bm` and `48;2;R;G;Bm`) for `neofetch` and userspace tools.

## 2. Future GUI / Compositor Layer
When the window manager lands, keep neutral surfaces, 1 px structural dividers, semantic-only accents, and zero purple/indigo marketing gradients or pill badges.

| Role | Hex | Usage |
|---|---|---|
| Ground | `#141517` | Compositor / desktop backdrop |
| Surface | `#1B1D20` | Window chrome / dock surface |
| Hairline | `#2B2E33` | 1 px structural dividers |
| Primary Ink | `#E6E6E2` | Standard UI labels |
| Muted Ink | `#8B9098` | Secondary metadata |
| Semantic Pass | `#68B97A` | Healthy status |
| Semantic Info | `#6AA1D6` | Subsystem tags |
| Semantic Warn | `#D8A24A` | Warnings / recovery prompts |
