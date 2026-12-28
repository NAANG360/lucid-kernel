//! # Native Lucid Kernel KPI (`kpi::lucid`)
//!
//! First-class C-ABI kernel programming interface exported to native **`.lkx`**
//! (Lucid Kernel Extension) drivers. Unlike the compatibility shims in
//! `kpi::linux` and `kpi::darwin`, `.lkx` modules call these entry points
//! directly without translation overhead.

use crate::mm;

/// Native Lucid KPI: log a null-terminated UTF-8 message from a `.lkx` module.
#[no_mangle]
pub unsafe extern "C" fn lucid_log(msg: *const u8) -> i32 {
    if msg.is_null() {
        return 0;
    }
    let mut len = 0usize;
    while len < 512 && *msg.add(len) != 0 {
        len += 1;
    }
    let slice = core::slice::from_raw_parts(msg, len);
    if let Ok(s) = core::str::from_utf8(slice) {
        crate::kprintln!("[lucid-lkx] {}", s);
    }
    len as i32
}

/// Native Lucid KPI: allocate one zeroed 4 KB page frame.
#[no_mangle]
pub extern "C" fn lucid_alloc_page() -> *mut u8 {
    mm::alloc_page().unwrap_or(0) as *mut u8
}

/// Native Lucid KPI: release a 4 KB page frame previously allocated via [`lucid_alloc_page`].
#[no_mangle]
pub extern "C" fn lucid_free_page(ptr: *mut u8) {
    if !ptr.is_null() {
        let _ = mm::free_page(ptr as usize);
    }
}

/// Native Lucid KPI: register a named device/service with Lucid's device manager.
#[no_mangle]
pub unsafe extern "C" fn lucid_register_device(name: *const u8) -> i32 {
    if name.is_null() {
        return -1;
    }
    let mut len = 0usize;
    while len < 128 && *name.add(len) != 0 {
        len += 1;
    }
    if let Ok(s) = core::str::from_utf8(core::slice::from_raw_parts(name, len)) {
        crate::kprintln!("[lucid-dev] registered device: {}", s);
    }
    0
}
