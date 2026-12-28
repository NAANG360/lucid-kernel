use crate::mm;

/// Darwin / IOKit KPI: `IOLog(const char *fmt)` — logs a null-terminated C string from a `.kext`.
#[no_mangle]
pub unsafe extern "C" fn _IOLog(msg: *const u8) {
    if msg.is_null() {
        return;
    }
    let mut len = 0usize;
    while len < 512 && *msg.add(len) != 0 {
        len += 1;
    }
    let slice = core::slice::from_raw_parts(msg, len);
    if let Ok(s) = core::str::from_utf8(slice) {
        crate::kprintln!("[darwin-kext] {}", s);
    }
}

/// Darwin / IOKit KPI: `IOMalloc(vm_size_t size)`.
#[no_mangle]
pub extern "C" fn _IOMalloc(size: usize) -> *mut u8 {
    if size == 0 || size > mm::PAGE_SIZE {
        return core::ptr::null_mut();
    }
    mm::alloc_page().unwrap_or(0) as *mut u8
}

/// Darwin / IOKit KPI: `IOFree(void *address, vm_size_t size)`.
#[no_mangle]
pub extern "C" fn _IOFree(ptr: *mut u8, _size: usize) {
    if !ptr.is_null() {
        let _ = mm::free_page(ptr as usize);
    }
}

/// Minimal IOKit service registration bridge (foundation for IOFramebuffer / UnifiedRed.kext).
#[no_mangle]
pub unsafe extern "C" fn _IOService_register(name: *const u8) -> i32 {
    if name.is_null() {
        return -1;
    }
    let mut len = 0usize;
    while len < 128 && *name.add(len) != 0 {
        len += 1;
    }
    if let Ok(s) = core::str::from_utf8(core::slice::from_raw_parts(name, len)) {
        crate::kprintln!("[iokit] registered IOService: {}", s);
    }
    0
}
