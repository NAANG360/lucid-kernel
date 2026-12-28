# Lucid OS & Gumball Design Contract (`DESIGN.md`)

A true desktop operating system environment combining Windows-first taskbar ergonomics, macOS's global menu bar and Launchpad, and GNOME's clean minimalism — built with **Lucid's translucent frosted-glass material system** and intentional **Lucid Violet (`#8B5CF6`)** accents.

## 1. Desktop-First Philosophy
- Booting `gui` opens a **clean, calm desktop** (serene twilight atmospheric wallpaper, tidy desktop shortcuts, frosted-glass top menu bar, frosted-glass bottom taskbar) with **zero auto-opened dashboard clutter**.
- **Lucid Launchpad (`launchpad`):** Full-screen macOS-style frosted-glass app launcher over the blurred desktop with a centered search pill and 12 supersampled 48x48 squircle OS app icons (`Files`, `Prism`, `Terminal`, `Settings`, `Monitor`, `Notes`, `Modules`, `Store`, `Media`, `Calculator`, `Clock`, `Recovery`).
- **Native Lucid Apps:** `Lucid Files` (live VFS-backed file manager with frosted sidebar & breadcrumbs) and `Lucid Prism` (Safari-inspired minimal Lucid browser).

## 2. Frosted Glass, Blur & Intentional Violet Palette
- **Real Two-Pass Box Blur (`blur_region`):** Applied directly to the 1280x720 backbuffer beneath the top bar, bottom taskbar, Launchpad overlay, and app sidebars, finished with a translucent dark tint and `1 px` top specular rim highlight.
- **Lucid Violet Accent (`#8B5CF6` / `#A78BFA`):** Reserved intentionally for focus indicators, active taskbar pills, sidebar selections, and brand identity.
- **Typography:** 4-scale anti-aliased proportional DejaVu Sans (`ui_font.rs`) for all OS chrome; monospace (`font.rs`) strictly scoped to Terminal (`gsh`) and hex/numeric readouts.
