# Lucid OS & Gumball Design Contract (`DESIGN.md`)

Guided by `avoid-ai-design`: no first-order AI defaults (purple-blue gradients, glassy cards, bloated padding) and no second-order AI defaults (near-black + acid-green signals, tracked ALL-CAPS eyebrow labels, `A · B · C` meta strings).

## 1. Raw Console (`tty0` / `fbcon`)
- Full-bleed `#000000` background, native `1:1` `8x16` grid (`158x44` at `1280x720`), `8x2` underline cursor, 24-bit ANSI SGR foreground + background support.

## 2. Lucid Display Compositor (macOS + Windows + GNOME Shell Hybrid)
Compact, lightweight workstation shell built around real kernel data:
- **Top Bar (`24 px`):** GNOME workspace pill + macOS global app menu (`Terminal  File  Edit  View  Shell  Window`) on the left, GNOME centered live UTC clock, compact Windows/macOS system tray on the right.
- **Window Chrome (`24 px` titlebar, `3 px` chamfered corners):** macOS-style left window controls (muted color on focus, neutral gray unfocused), centered title, Windows-style snap layout badge on the right, tight `8 px` snapped tiling gutters.
- **Floating Dock / Taskbar (`30 px`):** GNOME app launcher (`:::`), compact running-window tabs with Windows-style `2 px` active focus bar and macOS-style background dot, plus `Recovery` and `TTY0` quick switches.

| Role | Hex | Usage |
|---|---|---|
| Desktop Ground | `#1C1E21` | Neutral matte graphite backdrop |
| Bar / Dock Chrome | `#151719` | Top menu bar and floating dock |
| Window Surface | `#22252A` | Compact window body |
| Focused Titlebar | `#292D34` | Active window header |
| Hairline Border | `#333842` | 1 px structural borders |
| Primary Ink | `#E8EAED` | Standard text and active labels |
| Muted Ink | `#9AA0A8` | Secondary values and inactive chrome |
| Active Indicator | `#5B9BF8` | Focused window / taskbar indicator |
| Live / Healthy | `#63B375` | Active hardware status |
