//! Windows that ask something before a game starts. All need the main thread.
use std::{
    ffi::{c_char, c_int, c_void, CStr, CString, OsStr},
    os::unix::ffi::OsStrExt,
    path::PathBuf,
    thread,
};

/// The longest path that macOS takes.
const MOST_PATH: usize = 1024;

extern "C" {
    fn dialog_ask(
        title: *const c_char,
        text: *const c_char,
        document: *const c_char,
        buttons: *const c_char,
    ) -> c_int;
    fn dialog_file(text: *const c_char, path: *mut c_char, most: usize) -> c_int;
    fn dialog_wait(
        text: *const c_char,
        is_done: extern "C" fn(*mut c_void) -> c_int,
        context: *mut c_void,
    );
}

fn native(text: &str) -> CString {
    CString::new(text.replace('\0', "")).unwrap()
}
/// Ask with buttons. `document` is for long texts and may be empty. The result
/// is the number of the button.
pub fn ask(title: &str, text: &str, document: &str, buttons: &[&str]) -> usize {
    let [title, text, document] = [title, text, document].map(native);
    let buttons = native(&buttons.join("\n"));
    // SAFETY: all texts live until the call returns.
    let button = unsafe {
        dialog_ask(
            title.as_ptr(),
            text.as_ptr(),
            document.as_ptr(),
            buttons.as_ptr(),
        )
    };
    button as usize
}
/// Let the player choose a file.
pub fn file(text: &str) -> Option<PathBuf> {
    let (text, mut path) = (native(text), [0; MOST_PATH]);
    // SAFETY: the call writes a text with its end into the room it has.
    let is_chosen = unsafe { dialog_file(text.as_ptr(), path.as_mut_ptr(), path.len()) };
    (is_chosen != 0).then(|| {
        // SAFETY: as above.
        let path = unsafe { CStr::from_ptr(path.as_ptr()) };
        OsStr::from_bytes(path.to_bytes()).into()
    })
}
/// Do something that takes a while, with a window that says so.
pub fn wait<T: Send>(text: &str, work: impl FnOnce() -> T + Send) -> T {
    extern "C" fn is_done<T>(worker: *mut c_void) -> c_int {
        // SAFETY: `wait` passes this type, and it lives until the call returns.
        let worker = unsafe { &*worker.cast::<thread::ScopedJoinHandle<T>>() };
        worker.is_finished().into()
    }
    let text = native(text);
    thread::scope(|scope| {
        let mut worker = scope.spawn(work);
        let context = std::ptr::from_mut(&mut worker).cast();
        // SAFETY: both live until the call returns.
        unsafe { dialog_wait(text.as_ptr(), is_done::<T>, context) };
        worker.join().unwrap()
    })
}
