//! Dates the way scripts get them from Windows.
use std::{
    ffi::{c_char, CStr},
    time::{SystemTime, UNIX_EPOCH},
};

/// `struct tm` of the system, which only its own functions look into.
#[repr(C, align(8))]
struct Broken([u8; 64]);
extern "C" {
    fn localtime_r(time: *const i64, broken: *mut Broken) -> *mut Broken;
    fn strftime(to: *mut c_char, size: usize, how: *const c_char, from: *const Broken) -> usize;
}

/// Date and time where the player is.
pub fn local(time: SystemTime) -> Option<String> {
    let seconds = time.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
    let mut broken = Broken([0; 64]);
    let mut text = [0; 64];
    // SAFETY: both functions write only into these buffers, whose sizes are
    // enough for `struct tm` and given for the text, which ends with a zero.
    let text = unsafe {
        if localtime_r(&seconds, &mut broken).is_null() {
            return None;
        }
        strftime(
            text.as_mut_ptr(),
            text.len(),
            c"%m/%d/%Y %I:%M:%S %p".as_ptr(),
            &broken,
        );
        CStr::from_ptr(text.as_ptr())
    };
    text.to_str().ok().map(String::from)
}
