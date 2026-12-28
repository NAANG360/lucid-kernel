# Lucid OS & cosmosOS Design Contract (`DESIGN.md`)

Grounded in the user's `cosmosOS` Figma file, `NAANG360/Lucid-OS` assets, and `avoid-ai-design` ("the brief wins" for authentic brand colors):
- **Palette (Lucid Violet Dusk):** Neutral obsidian charcoal surfaces (`#111116`, `#15151C`, `#1D1D27`, `#272733`, `#3A384A`) with `#FFFFFF` / `#D8D6E6` AA-compliant ink, Lucid Violet Dusk (`#7657FF`) primary focus, Soft Lavender (`#A78BFA`) highlights, and Lucid Cyan (`#76D9EB`) orbital tertiary accents. Zero low-contrast purple-on-grey slop (`C3`/`C9`), zero AI blur blobs (`C11`), zero template card grids (`L2`/`K4`).
- **Real Wallpapers (`src/gfx/wallpapers.rs`):** Embedded from `NAANG360/Lucid-OS/theme/assets/`:
  - `lucid-wallpaper-dusk.jpg` (Figma `wallpaper 4`, default)
  - `lucid-wallpaper-alpine.jpg` (Figma `wallpaper 1`, selectable in Settings or `wallpaper alpine`)
- **Brand Mark:** Real Figma `Moonwhite 1` crescent sprite (`MOON_TOPBAR`, `MOON_DOCK`, and 2× scaled for boot & OOBE).
- **Icons (`src/gfx/icons.rs`):** 11 distinct supersampled 48×48 squircle icons—zero duplicates across all 10 Launchpad apps + Trash.
- **Boot Animation & OOBE:**
  - `bootanim`: Real dusk wallpaper scrim + orbital lavender ring + sweeping cyan arc + orbiting violet dot + `Moonwhite 1` mark + `LUCID OS` wordmark.
  - `oobe`: Native setup flow adapted from `com.cosmos.setup/MainActivity.java` with real local wallpaper/corner choices and offline status.
