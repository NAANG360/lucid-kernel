# Lucid OS & cosmosOS Design Contract (`DESIGN.md`)

Grounded directly in the user's `cosmosOS` Figma file (`UPUZotxcIfcIdElWklOHFN`), `NAANG360/Lucid-OS`, and `avoid-ai-design`:
- **Palette (Lucid Violet):** Neutral obsidian charcoal surfaces (`#111116`, `#15151C`, `#1D1D27`, `#272733`) with AA-compliant white/lavender ink (`#FFFFFF` / `#D8D6E6`), Lucid Violet (`#7657FF`) primary accent, Soft Lavender (`#A78BFA`) highlights, and Lucid Cyan (`#76D9EB`) orbital accent.
- **High-Res Real Figma Wallpapers (`src/gfx/wallpapers.rs`, `640×360` RGB565 -> 2× bilinear):**
  - `violet_640x360.rgb565` (Figma `MacBook Pro 16" - 1`, node `298:246`, default)
  - `obsidian_640x360.rgb565` (Figma `MacBook Pro 14" - 1`, node `100:2`)
- **Typography (`src/gfx/ui_font.rs`):** 4-bit antialiased **Source Sans Pro** (from `NAANG360/Lucid-OS/system-tree/system/fonts`) at `11px` / `13px` / `18px`—slim desktop proportions, replacing chunky DejaVu Sans and dodging `T1`/`T2` clichés.
- **Antialiased Compositor Primitives (`src/gfx/compositor.rs`):** 16× fixed-point SDF antialiasing for rounded rectangles, borders, pill toggle switches, boot orbital rings, and discs, plus dedicated antialiased `40×38` `MOON_HERO` sprite.
