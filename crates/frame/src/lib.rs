//! What the engine and a system tell each other, only as data. Here: pictures,
//! vertex buffers and a list of draws. `native/scene.h` knows the layouts.
mod platform;
pub mod speaker;

pub use platform::{Event, Game, Kind, NoPlatform, Platform, Screen, ALT, CTRL, SHIFT};
use speaker::Speaker;
use std::collections::HashMap;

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

#[derive(Clone)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Four bytes a pixel. Colour is not multiplied by alpha.
    pub pixels: Vec<u8>,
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
#[derive(Clone)]
pub struct New {
    pub pictures: Vec<(u32, Picture)>,
    pub buffers: Vec<(u32, Vec<Vertex>)>,
}
/// Numbers of things that the graphics card keeps.
#[derive(Default)]
struct Numbers {
    last: u32,
    /// Given back, to be used again.
    free: Vec<u32>,
    /// Bytes of each.
    sizes: HashMap<u32, usize>,
}
impl Numbers {
    fn take(&mut self, size: usize) -> u32 {
        let number = self.free.pop().unwrap_or_else(|| {
            self.last += 1;
            self.last
        });
        self.sizes.insert(number, size);
        number
    }
    fn give_back(&mut self, number: u32) {
        self.free.push(number);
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
    pub fn views(&self) -> &[View] {
        &self.views
    }
    /// What the graphics card doesn't have yet, by number. Hands them out once.
    pub fn take_new(&mut self) -> New {
        New {
            pictures: std::mem::take(&mut self.new_pictures),
            buffers: std::mem::take(&mut self.new_buffers),
        }
    }
    /// For another renderer, after `take_new`.
    pub fn put_back(&mut self, new: New) {
        self.new_pictures = new.pictures;
        self.new_buffers = new.buffers;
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
    pub fn views(&self) -> &[View] {
        &self.views
    }
    pub fn draws(&self) -> &[Draw] {
        &self.draws
    }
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
