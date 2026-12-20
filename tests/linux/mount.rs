use std::ffi::{CStr, c_char, c_int, c_ulong, c_void};
use std::ptr;

unsafe extern "C" {
    fn mount(
        source: *const c_char, target: *const c_char, kind: *const c_char, flags: c_ulong, data: *const c_void,
    ) -> c_int;
}

pub fn mount_at(target: &CStr, kind: &CStr) {
    // SAFETY: both names end in a zero and outlive the call
    unsafe { mount(kind.as_ptr(), target.as_ptr(), kind.as_ptr(), 0, ptr::null()) };
}
