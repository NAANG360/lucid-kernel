# Lucid OS & Gumball Design Contract (`DESIGN.md`)

Windows-first desktop ergonomics enhanced with macOS's global menu bar and GNOME's centered clock & clean minimalism, audited against `avoid-ai-design`.

## 1. Typography Hierarchy
- **Proportional Sans-Serif (`src/gfx/ui_font.rs`, DejaVu Sans):**
  - `LargeBold` (15 px): primary numeric readouts and key headings
  - `Bold` (13 px): active window titles, centered clock, focused taskbar labels
  - `Regular` (13 px): top menu items, inactive window titles, body labels, device/module names
  - `SmallBold` (11 px): table column headers
- **Monospace (`src/gfx/font.rs`, 8x16):** strictly scoped to Terminal (`gsh`) output and hex/tabular numeric columns.

## 2. Unified Shell Layout (Zero Split-Brain Chrome)
- **Top Bar (`24 px`):** macOS global app menu on the left + GNOME centered live UTC clock. No top-right tray clutter.
- **Anchored Bottom Taskbar (`42 px`):** subtle GNOME workspace indicator on the left, centered **Lucid crescent launcher** (no third-party OS logos) + 1:1 icon-and-label app buttons (`Terminal`, `System Resources`, `Hardware Drivers`, `Kernel Modules`), and unified right-side System Tray (Network, Volume, Power/Session).

## 3. Neutral Charcoal Material System (Zero Slate-Blue Tint)
| Role | Hex | Usage |
|---|---|---|
| Desktop Ground | `#101012`..`#1D1D21` | Subtle matte neutral charcoal studio backdrop |
| System Bars | `#18181B` | Top bar & bottom taskbar |
| Inactive Window | `#1D1D20` / `#242428` | Body / titlebar with `#34343A` border |
| Active Window | `#252529` / `#313137` | Elevated body / titlebar with `#52525C` top specular rim & alpha shadow |
| System Accent | `#3B82F6` | Focused taskbar indicator, progress fills, primary focus signal |
| Active Ink | `#F2F2F5` | Primary text (> 13:1) |
| Secondary Ink | `#D4D4D8` / `#B4B4BC` | Menu items, inactive titles, metadata (> 7:1 WCAG AA) |
| Table / Hex Meta | `#A4A4AE` | Headers and hex addresses (> 6.5:1 WCAG AA) |
