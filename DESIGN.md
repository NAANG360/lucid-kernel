# Lucid OS & Gumball Design Contract (`DESIGN.md`)

Windows-first desktop ergonomics enhanced with macOS's global menu bar and GNOME's clean neutral minimalism, audited against `avoid-ai-design`.

## 1. Unified Shell Layout
- **Top Bar (`24 px`):** Clean macOS global app menu (`Terminal  File  Edit  View  Window  Help`) only. No split clock or top-right tray.
- **Anchored Bottom Taskbar (`42 px`):**
  - **Left:** Contained GNOME workspace pill (`— •`) matching taskbar control height (`28 px`).
  - **Center:** Original **Lucid Crescent Launcher** + crisp `1 px` vertical divider + 1:1 icon-and-label app buttons (`Terminal`, `System Resources`, `Hardware Drivers`, `Kernel Modules`).
  - **Right:** Unified Windows-style **System Tray + Live Clock** (Network, Volume, Power/Session + `Dec 28  HH:MM`).

## 2. Materials, Depth & Contrast (WCAG AA+)
- **Desktop Ground:** Studio-matte neutral charcoal (`#1A1A1E`..`#26262C`) so ambient window shadows read with genuine Z-axis depth.
- **Active vs. Inactive Elevation:** Active window uses a multi-pass soft drop shadow, brighter `#34343C` titlebar, `#6A6A76` crisp outer rim, and `#848492` top specular edge. Close (`×`) stays neutral light-grey at rest (red reserved strictly for hover).
- **Typography:** 4-scale anti-aliased proportional DejaVu Sans (`ui_font`) with Sentence-case table headers over subtle `#26262C` header bands; monospace (`font`) strictly scoped to Terminal (`gsh`) and hex/numeric columns.
