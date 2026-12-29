---
version: alpha
name: Lucid OS (cosmosOS)
description: A proprietary, closed-source desktop operating system for lucid-kernel with crisp high-density daylight windows, native Lucid Sans typography, and zero AI-template chrome.
colors:
  ground: "#FFFFFF"     # Primary application canvas
  surface: "#F5F5F7"    # Secondary chrome, sidebars, table headers
  chrome: "#EBEBF0"     # Window titlebars, segmented controls, inactive surfaces
  border: "#D2D2DC"     # 1px structural hairline dividers
  ink: "#051522"        # Primary body & heading text (17.8:1 on #FFFFFF)
  muted: "#525A66"      # Secondary text & metadata (6.7:1 WCAG AA on #FFFFFF)
  signal: "#6E56CF"     # Primary interactive focus, active selection, progress
  orchid: "#D275CE"     # Primary OOBE & installer CTA pill (from cosmosOS.fig)
typography:
  display:
    fontFamily: Lucid Sans
    fontSize: 22px
    fontWeight: 700
    letterSpacing: -0.02em
  body:
    fontFamily: Lucid Sans
    fontSize: 13px
    lineHeight: 1.4
rounded:
  sm: 6px
  md: 10px
spacing:
  sm: 8px
  md: 16px
  lg: 24px
components:
  button-primary:
    backgroundColor: "{colors.orchid}"
    textColor: "{colors.ground}"
    rounded: "{rounded.sm}"
    padding: 8px 16px
---

## Overview

Lucid OS is a proprietary desktop operating system built from scratch on `lucid-kernel` (AArch64 / x86_64) for power users and developers who want an authentic, dense desktop rather than a web dashboard. Its visual language comes directly from `design/cosmosOS.fig` (cached in `design/FIGMA_CACHE.md`): crisp `#FFFFFF` application surfaces, `#EBEBF0` structural chrome, `#051522` deep-slate ink, and the custom `Lucid Sans` typeface.

## Colors

- **Ground (`#FFFFFF`):** Primary reading and working canvas across Files, Prism, Settings, Calculator, Clock, Notes, App Manager, and the `.lpk` Installer.
- **Surface (`#F5F5F7`) & Chrome (`#EBEBF0`):** Sidebars, titlebars, and recessed table headers that separate navigation from content without heavy shadows or nested cards.
- **Ink (`#051522`):** Primary typography (17.8:1 contrast on `#FFFFFF`).
- **Muted (`#525A66`):** Secondary labels and column headers (6.7:1 WCAG AA on `#FFFFFF`).
- **Signal (`#6E56CF`) & Orchid (`#D275CE`):** Reserved strictly for active focus, progress bars, and primary action buttons (OOBE `Let's start!`, `.lpk` `Install .lap`, Calculator `=`).

## Typography

`Lucid Sans` (baked from `assets/fonts/LucidSans-*.ttf`) handles all UI chrome and headings; monospace is reserved exclusively for numeric sizes, memory addresses, and terminal output.

## Layout

Two-pane desktop windows (`200–224px` sidebar + main workspace) or focused single-pane utility layouts. Content is left-aligned and tabular—never centered marketing heroes or 4-card KPI rows.

## Elevation & Depth

Windows sit flat on the desktop wallpaper with a single crisp 1px border (`#D2D2DC`) and subtle drop shadow. Inside a window, hierarchy uses 1px hairlines and `#F5F5F7` fills—no cards nested inside cards.

## Shapes

`6px` radius for buttons and inputs, `10px` for window frames (or `0px` when the user toggles `Sharp` corners in Settings).

## Components

Every desktop app shares the same `34px` titlebar (`#EBEBF0`), `draw_light_win_controls` (with `#E03E52` red close hover), 1px `#D2D2DC` hairlines, and clean status footers (left-aligned primary status, right-aligned count—never `A | B | C` pipe strings).

## Do's and Don'ts

- Do reuse the exact tokens above on every desktop app so no window drifts from its siblings (`X1`).
- Don't change (brief-locked `cosmosOS.fig` exceptions):
  - `cosmosOS` Violet & Obsidian desktop wallpapers (`src/gfx/wallpapers.rs`).
  - OOBE `#C7B9FF` periwinkle ground + `#D275CE` pills (`125:1252` / `125:1422` / `125:1555`).
  - Lucid Music `#000000 -> #930000` crimson gradient + `#FF4D4D` accent (`252:3`).
  - Pure `#000000` Boot Animations (`125:395` / `125:514`) and Apple DFU-style Recovery Mode.
- Don't use (refused AI defaults from `funboy322/avoid-ai-design`):
  - `L1` centered hero start pages (Prism uses a left-aligned workspace + bookmark table).
  - `A1` onboarding progress dot trios (OOBE uses explicit `Step 1 of 3` text labels).
  - `A4` 4-card KPI summary rows (App Manager uses a dense summary bar + full-height bundle table).
  - `C9` decorative radial bokeh blobs/orbs (removed from OOBE).
  - `SD4` `A | B | C` pipe-separated metadata strings in footers and headers.
  - `M1` gratuitous hover-lift on icons and identical fade-up animations on utility windows.
  - `X1` mixing dark-mode utility windows (Clock) with light-mode siblings.
