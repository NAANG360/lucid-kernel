# Lucid OS & Gumball Design Contract (`DESIGN.md`)

A high-density, authentic 720p desktop environment combining Windows 11 taskbar/Start ergonomics, macOS contextual menu bar clarity, and GNOME neutral minimalism — built with **frosted-glass blur**, **crisp 11px UI typography**, **real pill toggle widgets**, and **layered alpine dusk wallpaper**.

## 1. Real Desktop Proportions (720p)
- **Typography (`ui_font.rs`):** 10px SmallBold, 11px Regular, 11px Bold, and 14px LargeBold DejaVu Sans with gamma-tuned strokes — matching native ~12.5px Segoe UI / SF Pro density.
- **Clean Desktop (`gui`):** Atmospheric 5-layer alpine dusk wallpaper, contextual `24 px` frosted top bar, and sleek `44 px` Windows-first bottom taskbar with tight `28x28` semantic squircle icons and unified Tray + Clock. No duplicate desktop shortcuts or lone oversized Trash icon.
- **Compact Start Menu Popover (`start` / `launchpad`):** Frosted-glass `408x432 px` popover anchored above the Crescent launcher button with search input, 6 real pinned apps, live VFS Recent files, and user/power footer.
- **Native Apps:**
  - **Files:** Explorer toolbar (`< > ^`, breadcrumb, search box, New Folder, List/Grid toggle), sorted relative `/home/lucid` listing with inline icons, and live VFS preview footer.
  - **Prism:** Authentic browser chrome (tab bar, `< > ↻`, full-width address bar, bookmark bar) and minimal local start page.
  - **Settings:** Contextual menu bar (`Settings View Window Help`), real right-aligned pill toggle switches, and live **Window Borders (`Rounded` / `Sharp`)** switcher.
