# Lucid OS & Gumball Design Contract (`DESIGN.md`)

A real, zero-bloat desktop environment combining Windows-first taskbar ergonomics, macOS's global menu bar and Launchpad, and GNOME's neutral minimalism — built with **frosted-glass blur**, **distinct semantic app icons**, **switchable Rounded/Sharp window corners**, and **eased animations**.

## 1. Real Apps Only (Zero Mock Bloat)
Only apps backed by real kernel/OS functionality appear in Launchpad and the taskbar:
- **Files:** Live VFS-backed file explorer with `< > ↑` nav buttons, relative directory filtering, inline folder/file icons, and **Trash** (`/home/lucid/.Trash`).
- **Prism:** Minimal local browser shell (`lucid://start`) with centered URL bar and plain bookmark links.
- **Terminal:** Native `gsh` console shell.
- **Monitor:** Live PMM/IPC/VFS resource monitor & hardware drivers.
- **Modules:** Loaded `.lkx` / `.ko` / `.kext` kernel modules.
- **Settings:** Live desktop appearance controls (including **Window Corners: Rounded / Sharp** and **Frosted Blur**).

## 2. Neutral Charcoal Glass & Semantic Color
- **Surfaces:** Pure neutral charcoal (`#18191C` bars, `#1E2024` windows, `#272A30` active titlebars) over a calm dark architectural graphite wallpaper — zero purple-orb wallpaper, zero monochrome icon soup.
- **Icons:** Cohesive 48x48 supersampled squircle icons with distinct semantic colors (Files = steel blue, Prism = ocean cyan, Terminal = charcoal, Monitor = emerald, Modules = amber, Settings = brushed silver, Trash = brushed steel).
- **Accent:** Restrained System Blue (`#3B82F6`) reserved strictly for focus and active selections.
