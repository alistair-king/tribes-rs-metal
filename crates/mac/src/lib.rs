//! The window, Metal, sound and everything else that only macOS has.
mod clock;
pub mod dialogs;
mod keys;
mod sent;
mod sound;

use sent::{Frame, Sent};
use sound::Sound;
use std::{ffi::CString, io, net::Ipv4Addr, time::SystemTime};
use tribes_frame::{Event, Feed, Game, Kind, Picture, Platform, Screen};

const SHADER: &str = include_str!("../native/scene.metal");

/// The layout of `SceneEvent`.
#[repr(C)]
#[derive(Clone, Copy)]
struct NativeEvent {
    kind: Kind,
    code: u32,
    down: u32,
    modifiers: u32,
    x: f32,
    y: f32,
}
impl NativeEvent {
    fn named(self) -> Event {
        let name = match self.kind {
            Kind::Key => keys::name(self.code).unwrap_or_default(),
            _ => "",
        };
        Event {
            kind: self.kind,
            name,
            code: self.code,
            down: self.down,
            modifiers: self.modifiers,
            x: self.x,
            y: self.y,
        }
    }
}

struct Window<'a> {
    game: &'a mut dyn Game,
    sent: Option<Sent>,
}
#[repr(C)]
struct Callbacks {
    context: *mut std::ffi::c_void,
    event: unsafe extern "C" fn(*mut std::ffi::c_void, *const NativeEvent),
    frame: unsafe extern "C" fn(*mut std::ffi::c_void, f64, f32, f32) -> *const Frame,
}
extern "C" {
    fn scene_run(shader: *const i8, title: *const i8, game: *const Callbacks) -> i32;
    fn scene_time(
        shader: *const i8,
        game: *const Callbacks,
        seconds: f64,
        width: u32,
        height: u32,
        count: u32,
        result: *mut [f64; 5],
    ) -> i32;
    fn sound_check(sound: *const Sound) -> i32;
    fn network_broadcasts(addresses: *mut u32, most: i32) -> i32;
    fn new_rsa_key(bits: i32, out: *mut u8, most: usize) -> usize;
    fn work_quietly();
    fn scene_mode(width: i32, height: i32, full: i32);
    fn scene_menu(title: *const i8, items: *const i8, chosen: i32);
    fn scene_screen(whole: *mut i32, open: *mut i32, sizes: *mut [i32; 2], most: i32) -> i32;
    fn scene_picture(shader: *const i8, f: *const Frame, w: u32, h: u32, rgba: *mut u8) -> i32;
}

/// SAFETY: `context` is the `Window` that `run` keeps alive, and the native
/// side calls from one thread only.
unsafe extern "C" fn on_event(context: *mut std::ffi::c_void, event: *const NativeEvent) {
    let window = unsafe { &mut *context.cast::<Window>() };
    window.game.event(unsafe { *event }.named());
}
/// SAFETY: as above. The frame stays valid until the next call.
unsafe extern "C" fn on_frame(
    context: *mut std::ffi::c_void,
    seconds: f64,
    width: f32,
    height: f32,
) -> *const Frame {
    let window = unsafe { &mut *context.cast::<Window>() };
    let feed = window.game.frame(seconds, [width, height]);
    &window.sent.insert(Sent::new(feed)).frame
}

/// Open a window and play until it closes. Needs the main thread.
pub fn run(title: &str, game: &mut dyn Game) -> io::Result<()> {
    let (shader, title) = (CString::new(SHADER)?, CString::new(title)?);
    let mut window = Window { game, sent: None };
    let callbacks = Callbacks {
        context: std::ptr::from_mut(&mut window).cast(),
        event: on_event,
        frame: on_frame,
    };
    // SAFETY: everything passed lives until the call returns.
    match unsafe { scene_run(shader.as_ptr(), title.as_ptr(), &callbacks) } {
        0 => Ok(()),
        _ => Err(io::Error::other("Metal is not available")),
    }
}
/// Run a game without a window for some pictures that are `seconds` apart. For
/// each, the result has the milliseconds of the game, of loading, of listing the
/// draws for the graphics card, of that card, and of the sound.
pub fn time(game: &mut dyn Game, seconds: f64, size: [u32; 2], count: usize) -> Vec<[f64; 5]> {
    let shader = CString::new(SHADER).unwrap();
    let mut window = Window { game, sent: None };
    let callbacks = Callbacks {
        context: std::ptr::from_mut(&mut window).cast(),
        event: on_event,
        frame: on_frame,
    };
    let mut result = vec![[0.; 5]; count];
    let [width, height] = size;
    // SAFETY: everything passed lives until the call returns, and `result` has
    // a place for each picture.
    let failed = unsafe {
        scene_time(
            shader.as_ptr(),
            &callbacks,
            seconds,
            width,
            height,
            count as u32,
            result.as_mut_ptr(),
        )
    };
    assert_eq!(failed, 0, "Metal is not available");
    result
}
/// More sizes than macOS knows for any screen.
const MOST_SIZES: usize = 1024;
/// Play a feed for a moment without a window or a sound. The result is how many
/// voices started, or nothing without a device.
pub fn check_sound(feed: &mut Feed) -> Option<i32> {
    let sent = Sent::new(feed);
    // SAFETY: `sent` keeps what the call reads.
    let playing = unsafe { sound_check(&sent.frame.sound) };
    (playing >= 0).then_some(playing)
}
/// Draw a feed without a window.
pub fn picture(feed: &mut Feed, width: u32, height: u32) -> io::Result<Picture> {
    let shader = CString::new(SHADER)?;
    let sent = Sent::new(feed);
    let mut pixels = vec![0; width as usize * height as usize * 4];
    // SAFETY: `pixels` has the four bytes a pixel that the call writes.
    let result = unsafe {
        scene_picture(
            shader.as_ptr(),
            &sent.frame,
            width,
            height,
            pixels.as_mut_ptr(),
        )
    };
    if result != 0 {
        return Err(io::Error::other("Metal is not available"));
    }
    Ok(Picture {
        width,
        height,
        pixels,
    })
}

/// More than any Mac has.
const MOST_NETWORKS: usize = 16;
/// Room for a key of 4096 bits.
const KEY_ROOM: usize = 4096;

pub struct Mac;
impl Platform for Mac {
    /// Only the main thread gets an answer.
    fn screen(&self) -> Option<Screen> {
        let ([mut whole, mut open], mut sizes) = ([[0; 2]; 2], vec![[0; 2]; MOST_SIZES]);
        // SAFETY: the call writes two numbers each, and no more sizes than fit.
        let count = unsafe {
            scene_screen(
                whole.as_mut_ptr(),
                open.as_mut_ptr(),
                sizes.as_mut_ptr(),
                MOST_SIZES as i32,
            )
        };
        sizes.truncate(count as usize);
        (count > 0).then_some(Screen { whole, open, sizes })
    }
    fn set_mode(&self, size: [i32; 2], full: bool) {
        // SAFETY: plain numbers, and the game runs in its window.
        unsafe { scene_mode(size[0], size[1], i32::from(full)) }
    }
    fn set_menu(&self, title: &str, items: &[&str], chosen: usize) {
        let [title, items] =
            [title.into(), items.join("\n")].map(|text| CString::new(text).unwrap());
        // SAFETY: both texts live until the call returns, and the game runs in
        // its window.
        unsafe { scene_menu(title.as_ptr(), items.as_ptr(), chosen as i32) }
    }
    fn graphics(&self) -> [&'static str; 2] {
        ["Apple", "Metal"]
    }
    fn local_time(&self, time: SystemTime) -> Option<String> {
        clock::local(time)
    }
    fn networks(&self) -> Vec<Ipv4Addr> {
        let mut all = [0; MOST_NETWORKS];
        // SAFETY: the call writes no more numbers than there is room for.
        let count = unsafe { network_broadcasts(all.as_mut_ptr(), MOST_NETWORKS as i32) };
        let all = all.into_iter().take(count as usize);
        all.filter(|n| *n != 0).map(Ipv4Addr::from).collect()
    }
    fn new_rsa_key(&self, bits: u32) -> Option<Vec<u8>> {
        let mut data = vec![0; KEY_ROOM];
        // SAFETY: the call writes no more bytes than there is room for.
        let length = unsafe { new_rsa_key(bits as i32, data.as_mut_ptr(), data.len()) };
        data.truncate(length);
        (length > 0).then_some(data)
    }
    fn work_quietly(&self) {
        // SAFETY: this only lowers the priority of this thread.
        unsafe { work_quietly() }
    }
}
