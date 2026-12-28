# Lucid OS & Gumball Design Contract (`DESIGN.md`)

Guided by `avoid-ai-design`: Windows-first desktop ergonomics enhanced with macOS's global menu bar and GNOME's centered clock & clean minimalism. Zero purple-on-slate AI defaults, zero single-font uniformity, zero debug chrome in user-facing bars.

## 1. Typography Pairing
- **UI Chrome (Proportional Sans-Serif, `src/gfx/ui_font.rs`):** 13 px anti-aliased DejaVu Sans Regular & Bold for top bar, window titles, taskbar labels, panel headers, and table column headers.
- **Terminal & Tabular Data (Monospace, `src/gfx/font.rs`):** 8x16 monospace strictly for Terminal output, hex MMIO addresses, and numeric readouts.

## 2. Windows-First Hybrid Layout
- **Top Bar (`26 px`):** macOS global app menu (`Terminal  File  Edit  View  Window  Help`) on the left, GNOME centered live UTC clock, crisp Quick Settings icons on the right.
- **Windows-First Window Chrome (`28 px` titlebar):** Left app icon + Bold proportional title, right-aligned Windows controls (`—`, `□`, `×`), subtle Windows Snap layout icon on focused window, strong focus elevation (`1 px` Windows System Blue `#3B82F6` border + brighter `#2E333B` titlebar + drop shadow).
- **Windows 11-Style Bottom Taskbar (`40 px`):** Anchored bottom bar with centered Start/App Grid + icon-paired app buttons (`Terminal`, `Resources`, `Devices`, `Modules`) and right-side System Tray (Network, Audio, Power/System menu where `Recovery` and `TTY0` live).

## 3. Palette (Neutral Graphite + Single System Blue Accent)
| Role | Hex | Usage |
|---|---|---|
| Desktop Ground | `#141619` | Neutral matte graphite backdrop |
| Top Bar / Taskbar | `#1A1D21` | System bars |
| Inactive Surface | `#1E2126` | Background window surface & titlebar |
| Active Surface | `#23272D` | Focused window body |
| Active Titlebar | `#2E333B` | Focused window header |
| Hairline Border | `#2E333B` | Inactive window / bar borders |
| System Accent | `#3B82F6` | Active focus border, progress bars, taskbar indicator |
| Primary Ink | `#E8EAED` | Active titles & labels |
| Muted Ink | `#8E95A0` | Inactive titles & secondary metadata |
| Live Status | `#52B768` | Live hardware status indicators |
