# Lucid OS & cosmosOS Design Contract (`DESIGN.md`)

Grounded in the user's `cosmosOS` Figma file and `avoid-ai-design` rules:
- **Palette (`cosmosOS`):** Neutral dark charcoal surfaces (`#101010`, `#161616`, `#1E1E1E`, `#2A2A2A`, `#343434`, `#393939`) with `#FFFFFF` / `#CFCFCF` ink and restrained `#3B82F6` active focus. Zero purple gradients, zero AI-template card grids.
- **Brand Mark:** Real Figma `Moonwhite 1` crescent sprite (tilted along the bottom-right), rasterized at 4-bit alpha (`MOON_TOPBAR`, `MOON_DOCK`).
- **Chrome:**
  - **Top Bar (`24 px`):** Left shows only the Moon mark + active app name (no extra menus out of the box on desktop). Right holds the system tray (signal, volume, power) and live UTC clock.
  - **Bottom Taskbar (`44 px`):** Clean centered dock/bar with Moon Launchpad button and pinned apps. No bottom-left dot-and-dash pill, no bottom-right tray duplicate.
  - **Launchpad (`start` / `launchpad`):** Full-screen frosted-glass overlay with 10 real apps in a 5×2 grid (`Files`, `Prism`, `Terminal`, `Monitor`, `Modules`, `Settings`, `Media`, `Calculator`, `Clock`, `Notes`).
  - **Custom Apps:** `Media`, `Calculator`, `Clock`, and `Notes` (VFS-backed `/home/lucid/notes.md`).
