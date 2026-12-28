//! # QEMU `ramfb` HD Display Driver (`gfx::ramfb`)
//!
//! Brings up a live **1280x720** 32-bit XRGB8888 framebuffer on QEMU AArch64
//! `virt` (`-device ramfb`) using the `fw_cfg` MMIO DMA interface at `0x0902_0000`.

#[cfg(target_arch = "aarch64")]
use super::{FramebufferInfo, PixelFormat};

#[cfg(target_arch = "aarch64")]
const FW_CFG_BASE: usize = 0x0902_0000;
#[cfg(target_arch = "aarch64")]
const FW_CFG_DATA: usize = FW_CFG_BASE + 0x00;
#[cfg(target_arch = "aarch64")]
const FW_CFG_SELECTOR: usize = FW_CFG_BASE + 0x08;
#[cfg(target_arch = "aarch64")]
const FW_CFG_DMA: usize = FW_CFG_BASE + 0x10;

#[cfg(target_arch = "aarch64")]
const FW_CFG_SIGNATURE: u16 = 0x0000;
#[cfg(target_arch = "aarch64")]
const FW_CFG_FILE_DIR: u16 = 0x0019;
#[cfg(target_arch = "aarch64")]
const FW_CFG_DMA_CTL_SELECT: u32 = 1 << 3;
#[cfg(target_arch = "aarch64")]
const FW_CFG_DMA_CTL_WRITE: u32 = 1 << 4;

/// DRM fourcc `XR24` (`DRM_FORMAT_XRGB8888`, little-endian 0x00RRGGBB).
#[cfg(target_arch = "aarch64")]
const DRM_FORMAT_XRGB8888: u32 = 0x3432_5258;

#[cfg(target_arch = "aarch64")]
pub const RAMFB_WIDTH: u32 = 1280;
#[cfg(target_arch = "aarch64")]
pub const RAMFB_HEIGHT: u32 = 720;
#[cfg(target_arch = "aarch64")]
const RAMFB_PIXELS: usize = (RAMFB_WIDTH as usize) * (RAMFB_HEIGHT as usize);

#[cfg(target_arch = "aarch64")]
#[repr(C, align(4096))]
struct RamfbBuffer {
    pixels: [u32; RAMFB_PIXELS],
}

#[cfg(target_arch = "aarch64")]
static mut RAMFB_MEM: RamfbBuffer = RamfbBuffer {
    pixels: [0; RAMFB_PIXELS],
};

#[cfg(target_arch = "aarch64")]
#[repr(C, packed)]
struct RamfbCfg {
    addr: u64,
    fourcc: u32,
    flags: u32,
    width: u32,
    height: u32,
    stride: u32,
}

#[cfg(target_arch = "aarch64")]
#[repr(C, align(16))]
struct FwCfgDmaAccess {
    control: u32,
    length: u32,
    address: u64,
}

#[cfg(target_arch = "aarch64")]
unsafe fn fw_cfg_select(key: u16) {
    core::ptr::write_volatile(FW_CFG_SELECTOR as *mut u16, key.to_be());
}

#[cfg(target_arch = "aarch64")]
unsafe fn fw_cfg_read_bytes(dst: &mut [u8]) {
    for b in dst.iter_mut() {
        *b = core::ptr::read_volatile(FW_CFG_DATA as *const u8);
    }
}

/// Probe QEMU `fw_cfg` for `etc/ramfb` and configure a 1280x720 XRGB8888 framebuffer.
#[cfg(target_arch = "aarch64")]
pub fn try_init() -> Option<FramebufferInfo> {
    unsafe {
        fw_cfg_select(FW_CFG_SIGNATURE);
        let mut sig = [0u8; 4];
        fw_cfg_read_bytes(&mut sig);
        if &sig != b"QEMU" {
            return None;
        }

        fw_cfg_select(FW_CFG_FILE_DIR);
        let mut count_be = [0u8; 4];
        fw_cfg_read_bytes(&mut count_be);
        let count = u32::from_be_bytes(count_be);

        let mut ramfb_selector: Option<u16> = None;
        let mut entry = [0u8; 64];
        for _ in 0..count.min(128) {
            fw_cfg_read_bytes(&mut entry);
            let sel = u16::from_be_bytes([entry[4], entry[5]]);
            if entry[8..18] == *b"etc/ramfb\0" {
                ramfb_selector = Some(sel);
                break;
            }
        }
        let select = ramfb_selector?;

        let fb_phys = core::ptr::addr_of_mut!(RAMFB_MEM.pixels) as usize;
        let cfg = RamfbCfg {
            addr: (fb_phys as u64).to_be(),
            fourcc: DRM_FORMAT_XRGB8888.to_be(),
            flags: 0u32.to_be(),
            width: RAMFB_WIDTH.to_be(),
            height: RAMFB_HEIGHT.to_be(),
            stride: (RAMFB_WIDTH * 4).to_be(),
        };

        let mut dma = FwCfgDmaAccess {
            control: (((select as u32) << 16) | FW_CFG_DMA_CTL_SELECT | FW_CFG_DMA_CTL_WRITE).to_be(),
            length: (core::mem::size_of::<RamfbCfg>() as u32).to_be(),
            address: ((&cfg as *const RamfbCfg) as u64).to_be(),
        };

        core::arch::asm!("dsb sy", options(nostack));
        let dma_phys = (&mut dma as *mut FwCfgDmaAccess) as u64;
        core::ptr::write_volatile(FW_CFG_DMA as *mut u64, dma_phys.to_be());
        core::arch::asm!("dsb sy", options(nostack));

        let mut spins = 0u32;
        while core::ptr::read_volatile(&dma.control) != 0 && spins < 1_000_000 {
            spins += 1;
            core::hint::spin_loop();
        }

        Some(FramebufferInfo {
            base_addr: fb_phys,
            width: RAMFB_WIDTH,
            height: RAMFB_HEIGHT,
            pitch: RAMFB_WIDTH * 4,
            bpp: 32,
            format: PixelFormat::Argb8888,
            driver_name: "qemu-ramfb",
        })
    }
}

#[cfg(not(target_arch = "aarch64"))]
pub fn try_init() -> Option<super::FramebufferInfo> {
    None
}
