//! What `native/scene.h` understands.
use super::sound::{self, Sound};
use tribes_frame::{Draw, Feed, New, Picture, Vertex, View};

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
pub(super) struct Frame {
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
    pub sound: Sound,
}
/// Keeps the memory that a `Frame` points to.
pub(super) struct Sent {
    pub frame: Frame,
    _pictures: (Vec<(u32, Picture)>, Vec<NewPicture>),
    _buffers: (Vec<(u32, Vec<Vertex>)>, Vec<NewBuffer>),
    _sound: sound::Sent,
}
impl Sent {
    pub fn new(feed: &mut Feed) -> Self {
        let New { pictures, buffers } = feed.take_new();
        let sent = pictures.iter().map(|(id, p)| NewPicture {
            id: *id,
            width: p.width,
            height: p.height,
            unused: 0,
            pixels: p.pixels.as_ptr(),
        });
        let sent_pictures: Vec<_> = sent.collect();
        let sent = buffers.iter().map(|(id, vertices)| NewBuffer {
            id: *id,
            count: vertices.len() as u32,
            vertices: vertices.as_ptr(),
        });
        let sent_buffers: Vec<_> = sent.collect();
        let (sound, sent_sound) = sound::Sent::new(&mut feed.speaker);
        Self {
            frame: Frame {
                views: feed.views().as_ptr(),
                view_count: feed.views().len(),
                pictures: sent_pictures.as_ptr(),
                picture_count: sent_pictures.len(),
                buffers: sent_buffers.as_ptr(),
                buffer_count: sent_buffers.len(),
                vertices: feed.vertices.as_ptr(),
                vertex_count: feed.vertices.len(),
                draws: feed.draws.as_ptr(),
                draw_count: feed.draws.len(),
                shades: feed.shades.views().as_ptr(),
                shade_count: feed.shades.views().len(),
                shade_draws: feed.shades.draws().as_ptr(),
                shade_draw_count: feed.shades.draws().len(),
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
