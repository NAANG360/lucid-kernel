//! # Embedded High-Res cosmosOS Figma Wallpapers (`gfx::wallpapers`)
//!
//! Real landscape desktop artwork from the user's `cosmosOS` Figma file:
//! - `WallpaperKind::Violet`: `MacBook Pro 16" - 1` (node `298:246`, magenta-violet)
//! - `WallpaperKind::Obsidian`: `MacBook Pro 14" - 1` (node `100:2`, dark obsidian)
//!
//! Stored as 640x360 little-endian RGB565 and bilinearly upscaled 2x to 1280x720
//! using pure integer fixed-point math (`no_std`, zero floats).

pub const WP_W: usize = 640;
pub const WP_H: usize = 360;

static VIOLET_RGB565: &[u8] = include_bytes!("assets/violet_640x360.rgb565");
static OBSIDIAN_RGB565: &[u8] = include_bytes!("assets/obsidian_640x360.rgb565");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallpaperKind {
    Violet,
    Obsidian,
}

#[inline(always)]
fn sample_rgb(data: &[u8], x: usize, y: usize) -> (u32, u32, u32) {
    let idx = (y * WP_W + x) * 2;
    let v = (data[idx] as u16) | ((data[idx + 1] as u16) << 8);
    let r = (((v >> 11) & 0x1F) as u32 * 255 + 15) / 31;
    let g = (((v >> 5) & 0x3F) as u32 * 255 + 31) / 63;
    let b = ((v & 0x1F) as u32 * 255 + 15) / 31;
    (r, g, b)
}

/// Bilinearly upscale a 640x360 RGB565 wallpaper 2x into a 1280x720 ARGB buffer.
pub fn render_to_buffer(kind: WallpaperKind, dst: &mut [u32; 1280 * 720]) {
    let data = match kind {
        WallpaperKind::Violet => VIOLET_RGB565,
        WallpaperKind::Obsidian => OBSIDIAN_RGB565,
    };

    for y in 0..720usize {
        let sy = y >> 1;
        let fy = (y & 1) as u32;
        let sy1 = if sy + 1 < WP_H { sy + 1 } else { sy };
        let wy0 = 2 - fy;
        let wy1 = fy;
        let row_off = y * 1280;

        for x in 0..1280usize {
            let sx = x >> 1;
            let fx = (x & 1) as u32;
            let sx1 = if sx + 1 < WP_W { sx + 1 } else { sx };
            let wx0 = 2 - fx;
            let wx1 = fx;

            let (r00, g00, b00) = sample_rgb(data, sx, sy);
            let (r10, g10, b10) = sample_rgb(data, sx1, sy);
            let (r01, g01, b01) = sample_rgb(data, sx, sy1);
            let (r11, g11, b11) = sample_rgb(data, sx1, sy1);

            let r = ((r00 * wx0 + r10 * wx1) * wy0 + (r01 * wx0 + r11 * wx1) * wy1 + 2) >> 2;
            let g = ((g00 * wx0 + g10 * wx1) * wy0 + (g01 * wx0 + g11 * wx1) * wy1 + 2) >> 2;
            let b = ((b00 * wx0 + b10 * wx1) * wy0 + (b01 * wx0 + b11 * wx1) * wy1 + 2) >> 2;

            dst[row_off + x] = (r << 16) | (g << 8) | b;
        }
    }
}

/// Sample a crisp downsampled pixel from an embedded wallpaper for live
/// thumbnails (Files image/video previews, OOBE & Settings wallpaper cards).
#[inline]
pub fn sample_thumb_rgb(kind: WallpaperKind, x: usize, y: usize, w: usize, h: usize) -> u32 {
    let data = match kind {
        WallpaperKind::Violet => VIOLET_RGB565,
        WallpaperKind::Obsidian => OBSIDIAN_RGB565,
    };
    let sx = ((x * WP_W) / w.max(1)).min(WP_W - 1);
    let sy = ((y * WP_H) / h.max(1)).min(WP_H - 1);
    let (r, g, b) = sample_rgb(data, sx, sy);
    (r << 16) | (g << 8) | b
}
