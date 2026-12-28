use crate::mm;

/// Linux KPI: `printk(const char *fmt)` — logs a null-terminated C string from a `.ko` driver.
#[no_mangle]
pub unsafe extern "C" fn printk(msg: *const u8) -> i32 {
    if msg.is_null() {
        return 0;
    }
    let mut len = 0usize;
    while len < 512 && *msg.add(len) != 0 {
        len += 1;
    }
    let slice = core::slice::from_raw_parts(msg, len);
    if let Ok(s) = core::str::from_utf8(slice) {
        crate::kprintln!("[linux-ko] {}", s);
    }
    len as i32
}

/// Linux KPI: `kmalloc(size, flags)` — backed by Lucid's 4KB page allocator.
#[no_mangle]
pub extern "C" fn kmalloc(size: usize, _gfp_flags: u32) -> *mut u8 {
    if size == 0 || size > mm::PAGE_SIZE {
        return core::ptr::null_mut();
    }
    mm::alloc_page().unwrap_or(0) as *mut u8
}

/// Linux KPI: `kfree(ptr)`.
#[no_mangle]
pub extern "C" fn kfree(ptr: *mut u8) {
    if !ptr.is_null() {
        let _ = mm::free_page(ptr as usize);
    }
}
