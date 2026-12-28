//! # Embedded Figma Wallpapers (`gfx::wallpapers`)
//!
//! Real artwork from `NAANG360/Lucid-OS` (`cosmosOS` Figma `wallpaper 4` dusk
//! and `wallpaper 1` alpine), stored as 320x180 little-endian RGB565 and
//! bilinearly upscaled 4x to 1280x720 with integer fixed-point math (`no_std`).

pub const WP_W: usize = 320;
pub const WP_H: usize = 180;

static DUSK_RGB565: &[u8] = include_bytes!("assets/dusk_320x180.rgb565");
static ALPINE_RGB565: &[u8] = include_bytes!("assets/alpine_320x180.rgb565");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallpaperKind {
    Dusk,
    Alpine,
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

/// Bilinearly upscale a 320x180 RGB565 wallpaper 4x into a 1280x720 ARGB buffer.
pub fn render_to_buffer(kind: WallpaperKind, dst: &mut [u32; 1280 * 720]) {
    let data = match kind {
        WallpaperKind::Dusk => DUSK_RGB565,
        WallpaperKind::Alpine => ALPINE_RGB565,
    };

    for y in 0..720usize {
        let sy = y >> 2;
        let fy = (y & 3) as u32;
        let sy1 = if sy + 1 < WP_H { sy + 1 } else { sy };
        let wy0 = 4 - fy;
        let wy1 = fy;
        let row_off = y * 1280;

        for x in 0..1280usize {
            let sx = x >> 2;
            let fx = (x & 3) as u32;
            let sx1 = if sx + 1 < WP_W { sx + 1 } else { sx };
            let wx0 = 4 - fx;
            let wx1 = fx;

            let (r00, g00, b00) = sample_rgb(data, sx, sy);
            let (r10, g10, b10) = sample_rgb(data, sx1, sy);
            let (r01, g01, b01) = sample_rgb(data, sx, sy1);
            let (r11, g11, b11) = sample_rgb(data, sx1, sy1);

            let r = ((r00 * wx0 + r10 * wx1) * wy0 + (r01 * wx0 + r11 * wx1) * wy1 + 8) >> 4;
            let g = ((g00 * wx0 + g10 * wx1) * wy0 + (g01 * wx0 + g11 * wx1) * wy1 + 8) >> 4;
            let b = ((b00 * wx0 + b10 * wx1) * wy0 + (b01 * wx0 + b11 * wx1) * wy1 + 8) >> 4;

            dst[row_off + x] = (r << 16) | (g << 8) | b;
        }
    }
}
