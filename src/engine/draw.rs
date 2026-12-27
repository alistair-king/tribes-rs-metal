//! What the native renderer in `native/scene.m` understands: pictures, vertex
//! buffers and a list of draws. Nothing here knows about the game.
use super::{
    png,
    speaker::{self, Speaker},
};
use crate::{engine::matrix::Transform, invalid};
use std::{ffi::CString, io};

const SHADER: &str = include_str!("../../native/scene.metal");

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    pub position: [f32; 3],
    /// Zero for faces the sun does not reach.
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub light: [f32; 2],
    pub color: [u8; 4],
}

/// How a draw is shaded. These match `scene.metal` and `scene.m`.
pub mod mode {
    /// Positions are pixels from the top left.
    pub const SCREEN: u32 = 1;
    /// Sun and ambient light.
    pub const LIT: u32 = 2;
    /// Turns into the colour of the fog with distance.
    pub const FOG: u32 = 4;
    /// The vertices, not the picture, say how much shows.
    pub const WEIGHTED: u32 = 16;
    /// Disappears with distance.
    pub const FADES: u32 = 32;
    /// Light comes from a second picture.
    pub const BAKED: u32 = 64;
    pub const TWO_SIDED: u32 = 128;
    /// Does not hide what is behind it.
    pub const NO_DEPTH: u32 = 256;
    /// Nothing drawn earlier hides it.
    pub const ON_TOP: u32 = 512;
    /// Only where the same surface was already drawn.
    pub const SAME_DEPTH: u32 = 1024;
    /// The picture does not repeat.
    pub const CLAMPED: u32 = 2048;
    /// The second picture is a mirror ball. Alpha says how much it shows.
    pub const REFLECTS: u32 = 4096;
}
#[repr(u32)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Blend {
    #[default]
    Opaque,
    Alpha,
    Additive,
    Subtractive,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Draw {
    /// 0 for the vertices in the feed itself.
    pub buffer: u32,
    pub first: u32,
    pub count: u32,
    /// 0 for plain white.
    pub texture: u32,
    pub light: u32,
    pub mode: u32,
    pub blend: Blend,
    /// Which of the feed's views it belongs to.
    pub view: u32,
    pub color: [f32; 4],
    pub place: [[f32; 4]; 3],
    /// Left, top, right and bottom in pixels. All zero for no limit.
    pub clip: [f32; 4],
}
impl Default for Draw {
    fn default() -> Self {
        Self {
            buffer: 0,
            first: 0,
            count: 0,
            texture: 0,
            light: 0,
            mode: 0,
            blend: Blend::Opaque,
            view: 0,
            color: [1.; 4],
            place: [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]],
            clip: [0.; 4],
        }
    }
}
/// The matrix for a place and a size along each axis.
pub fn place(at: Transform, scale: [f32; 3]) -> [[f32; 4]; 3] {
    std::array::from_fn(|i| {
        let [x, y, z] = at.rotation[i];
        [x * scale[0], y * scale[1], z * scale[2], at.position[i]]
    })
}

/// A camera, and the part of the window that it fills. The shader reads it as it is.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct View {
    /// From the world to the screen, column by column.
    pub camera: [[f32; 4]; 4],
    pub eye: [f32; 4],
    /// Colour, and the distance where it starts.
    pub fog: [f32; 4],
    /// Direction of the light, and the distance where fog is complete.
    pub sun: [f32; 4],
    pub sun_color: [f32; 4],
    pub ambient: [f32; 4],
    /// Left, top, width and height in pixels.
    pub area: [f32; 4],
    /// As many of them count as the last part of `eye` says.
    pub lights: [Light; LIGHTS],
}
/// The most that a view can have.
pub const LIGHTS: usize = 16;
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Light {
    /// Its position, and how far it reaches.
    pub place: [f32; 4],
    pub color: [f32; 4],
}

pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Four bytes a pixel. Colour is not multiplied by alpha.
    pub pixels: Vec<u8>,
}
impl Picture {
    /// Decode any format the system knows, such as PNG, JPEG and BMP.
    pub fn read(bytes: &[u8]) -> io::Result<Self> {
        png::read(bytes).map_or_else(|| Self::read_with_system(bytes), Ok)
    }
    pub(super) fn read_with_system(bytes: &[u8]) -> io::Result<Self> {
        let (mut width, mut height) = (0, 0);
        let bad = || invalid("not a usable picture");
        // SAFETY: both functions read `bytes.len()` bytes, and the second one
        // writes width * height * 4 bytes, the length of `pixels`.
        unsafe {
            if picture_size(bytes.as_ptr(), bytes.len(), &mut width, &mut height) != 1 {
                return Err(bad());
            }
            let mut pixels = vec![0; width as usize * height as usize * 4];
            let (w, h) = (width as usize, height as usize);
            if picture_decode(bytes.as_ptr(), bytes.len(), pixels.as_mut_ptr(), w, h) != 1 {
                return Err(bad());
            }
            Ok(Self {
                width,
                height,
                pixels,
            })
        }
    }
}

/// Everything for the next picture. Pictures and buffers stay loaded, the rest
/// is replaced each time.
#[derive(Default)]
pub struct Feed {
    /// The view that draws now go to.
    pub view: View,
    /// Those that are complete. The first one fills the window.
    views: Vec<View>,
    pub vertices: Vec<Vertex>,
    pub draws: Vec<Draw>,
    /// Drawn before everything else, into the picture `SHADES`.
    pub shades: Shades,
    pub capture_mouse: bool,
    pub quit: bool,
    pub speaker: Speaker,
    new_pictures: Vec<(u32, Picture)>,
    new_buffers: Vec<(u32, Vec<Vertex>)>,
    pictures: Numbers,
    buffers: Numbers,
}
/// Numbers of things that the graphics card keeps.
#[derive(Default)]
struct Numbers {
    last: u32,
    /// Given back, to be used again.
    free: Vec<u32>,
    #[cfg(test)]
    sizes: std::collections::HashMap<u32, usize>,
}
impl Numbers {
    fn take(&mut self, _size: usize) -> u32 {
        let number = self.free.pop().unwrap_or_else(|| {
            self.last += 1;
            self.last
        });
        #[cfg(test)]
        self.sizes.insert(number, _size);
        number
    }
    fn give_back(&mut self, number: u32) {
        self.free.push(number);
        #[cfg(test)]
        self.sizes.remove(&number);
    }
}
impl Feed {
    pub fn add_picture(&mut self, picture: Picture) -> u32 {
        let number = self.pictures.take(picture.pixels.len());
        self.new_pictures.push((number, picture));
        number
    }
    pub fn add_buffer(&mut self, vertices: Vec<Vertex>) -> u32 {
        let number = self.buffers.take(size_of_val(&*vertices));
        self.new_buffers.push((number, vertices));
        number
    }
    /// Nothing draws this picture any more. An empty one takes its place.
    pub fn drop_picture(&mut self, number: u32) {
        self.pictures.give_back(number);
        let empty = Picture {
            width: 0,
            height: 0,
            pixels: Vec::new(),
        };
        self.new_pictures.push((number, empty));
    }
    pub fn drop_buffer(&mut self, number: u32) {
        self.buffers.give_back(number);
        self.new_buffers.push((number, Vec::new()));
    }
    /// Bytes of all buffers and pictures that the graphics card has to keep.
    #[cfg(test)]
    pub fn kept(&self) -> [usize; 2] {
        [&self.buffers, &self.pictures].map(|numbers| numbers.sizes.values().sum())
    }
    /// Draw vertices that are only for this picture.
    pub fn draw_now(&mut self, vertices: &[Vertex], draw: Draw) {
        self.draws.push(Draw {
            buffer: 0,
            first: self.vertices.len() as u32,
            count: vertices.len() as u32,
            ..draw
        });
        self.vertices.extend_from_slice(vertices);
    }
    /// The draws from `first` on are all that the view has.
    pub fn close_view(&mut self, first: usize) {
        let number = self.views.len() as u32;
        self.views.push(self.view);
        for draw in &mut self.draws[first..] {
            draw.view = number;
        }
    }
    /// Forget the last picture's draws.
    pub fn clear(&mut self) {
        self.views.clear();
        self.vertices.clear();
        self.draws.clear();
        self.shades = Shades::default();
    }
}
/// Views from the light. Each has its own part of one picture.
#[derive(Default)]
pub struct Shades {
    views: Vec<View>,
    draws: Vec<Draw>,
}
/// The number of the picture, how wide and high it is, and how many parts are
/// in a row.
pub const SHADES: u32 = u32::MAX;
pub const SHADE_SIZE: f32 = 1024.;
pub const SHADE_ROW: usize = 8;
impl Shades {
    /// Draw into a part of its own. The result is its left, top, right and
    /// bottom in the picture, or nothing if all are taken.
    pub fn add(&mut self, camera: [[f32; 4]; 4], draws: Vec<Draw>) -> Option<[f32; 4]> {
        let number = self.views.len();
        if number >= SHADE_ROW * SHADE_ROW {
            return None;
        }
        let size = SHADE_SIZE / SHADE_ROW as f32;
        let at = [number % SHADE_ROW, number / SHADE_ROW].map(|n| n as f32 * size);
        self.views.push(View {
            camera,
            area: [at[0], at[1], size, size],
            ..View::default()
        });
        let view = number as u32;
        self.draws
            .extend(draws.into_iter().map(|draw| Draw { view, ..draw }));
        Some([at[0], at[1], at[0] + size, at[1] + size].map(|n| n / SHADE_SIZE))
    }
}

#[repr(C)]
struct NewPicture {
    id: u32,
    width: u32,
    height: u32,
    unused: u32,
    pixels: *const u8,
}
#[repr(C)]
struct NewBuffer {
    id: u32,
    count: u32,
    vertices: *const Vertex,
}
#[repr(C)]
struct Frame {
    views: *const View,
    view_count: usize,
    pictures: *const NewPicture,
    picture_count: usize,
    buffers: *const NewBuffer,
    buffer_count: usize,
    vertices: *const Vertex,
    vertex_count: usize,
    draws: *const Draw,
    draw_count: usize,
    shades: *const View,
    shade_count: usize,
    shade_draws: *const Draw,
    shade_draw_count: usize,
    capture_mouse: u32,
    quit: u32,
    sound: speaker::Sound,
}
/// Keeps the memory that a `Frame` points to.
struct Sent {
    frame: Frame,
    _pictures: (Vec<(u32, Picture)>, Vec<NewPicture>),
    _buffers: (Vec<(u32, Vec<Vertex>)>, Vec<NewBuffer>),
    _sound: speaker::Sent,
}
impl Sent {
    fn new(feed: &mut Feed) -> Self {
        let pictures = std::mem::take(&mut feed.new_pictures);
        let sent = pictures.iter().map(|(id, p)| NewPicture {
            id: *id,
            width: p.width,
            height: p.height,
            unused: 0,
            pixels: p.pixels.as_ptr(),
        });
        let sent_pictures: Vec<_> = sent.collect();
        let buffers = std::mem::take(&mut feed.new_buffers);
        let sent = buffers.iter().map(|(id, vertices)| NewBuffer {
            id: *id,
            count: vertices.len() as u32,
            vertices: vertices.as_ptr(),
        });
        let sent_buffers: Vec<_> = sent.collect();
        let (sound, sent_sound) = feed.speaker.send();
        Self {
            frame: Frame {
                views: feed.views.as_ptr(),
                view_count: feed.views.len(),
                pictures: sent_pictures.as_ptr(),
                picture_count: sent_pictures.len(),
                buffers: sent_buffers.as_ptr(),
                buffer_count: sent_buffers.len(),
                vertices: feed.vertices.as_ptr(),
                vertex_count: feed.vertices.len(),
                draws: feed.draws.as_ptr(),
                draw_count: feed.draws.len(),
                shades: feed.shades.views.as_ptr(),
                shade_count: feed.shades.views.len(),
                shade_draws: feed.shades.draws.as_ptr(),
                shade_draw_count: feed.shades.draws.len(),
                capture_mouse: feed.capture_mouse.into(),
                quit: feed.quit.into(),
                sound,
            },
            _pictures: (pictures, sent_pictures),
            _buffers: (buffers, sent_buffers),
            _sound: sent_sound,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Event {
    pub kind: Kind,
    /// The Mac's key code, the number of a mouse button or a character. For
    /// motion 1 means a distance, and 0 a place in pixels.
    pub code: u32,
    pub down: u32,
    pub modifiers: u32,
    pub x: f32,
    pub y: f32,
}
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(dead_code, reason = "native code makes them")]
pub enum Kind {
    Key,
    Button,
    Motion,
    Wheel,
    Text,
    /// The window is no longer in front.
    Focus,
    /// The music has come to its end.
    MusicEnd,
    /// The menu of the Mac turns something on (`down`) or off: the frame rate
    /// (`code` 0) or the table of times (1).
    Show,
    /// `x` milliseconds went into a picture, on the processor (`code` 0) or the
    /// graphics chip (1).
    Time,
    /// The window fills the whole screen (`down`) or no longer does.
    Full,
}
/// What runs in a window.
pub trait Game {
    fn event(&mut self, event: Event);
    /// Make the next picture. Seconds have passed since the last one.
    fn frame(&mut self, seconds: f64, size: [f32; 2]) -> &mut Feed;
}

struct Window<'a> {
    game: &'a mut dyn Game,
    sent: Option<Sent>,
}
#[repr(C)]
struct Callbacks {
    context: *mut std::ffi::c_void,
    event: unsafe extern "C" fn(*mut std::ffi::c_void, *const Event),
    frame: unsafe extern "C" fn(*mut std::ffi::c_void, f64, f32, f32) -> *const Frame,
}
extern "C" {
    fn picture_size(bytes: *const u8, size: usize, width: *mut u32, height: *mut u32) -> i32;
    fn picture_decode(b: *const u8, size: usize, rgba: *mut u8, width: usize, height: usize)
        -> i32;
    fn scene_run(shader: *const i8, title: *const i8, game: *const Callbacks) -> i32;
    #[cfg(test)]
    fn scene_time(
        shader: *const i8,
        game: *const Callbacks,
        seconds: f64,
        width: u32,
        height: u32,
        count: u32,
        result: *mut [f64; 5],
    ) -> i32;
    #[cfg(test)]
    fn sound_check(sound: *const speaker::Sound) -> i32;
    fn scene_mode(width: i32, height: i32, full: i32);
    fn scene_screen(whole: *mut i32, open: *mut i32, sizes: *mut [i32; 2], most: i32) -> i32;
    fn scene_picture(shader: *const i8, f: *const Frame, w: u32, h: u32, rgba: *mut u8) -> i32;
}

/// SAFETY: `context` is the `Window` that `run` keeps alive, and the native
/// side calls from one thread only.
unsafe extern "C" fn on_event(context: *mut std::ffi::c_void, event: *const Event) {
    let window = unsafe { &mut *context.cast::<Window>() };
    window.game.event(unsafe { *event });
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
#[cfg(test)]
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
/// Give the open window another size in pixels, or the whole screen.
pub fn set_mode(size: [i32; 2], full: bool) {
    // SAFETY: plain numbers, and the game runs in its window.
    unsafe { scene_mode(size[0], size[1], i32::from(full)) }
}
/// More sizes than macOS knows for any screen.
const MOST_SIZES: usize = 1024;
/// Everything here is in pixels.
pub struct Screen {
    pub whole: [i32; 2],
    /// Without the part beside the camera, where nothing is drawn.
    pub open: [i32; 2],
    /// What macOS could switch the screen to, in no order.
    pub sizes: Vec<[i32; 2]>,
}
/// The screen with the window, or the main one before there is a window. Only
/// the main thread gets an answer.
pub fn screen() -> Option<Screen> {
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
/// Play a feed for a moment without a window or a sound. The result is how many
/// voices started, or nothing without a device.
#[cfg(test)]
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
