//! What is to be heard: clips, the voices that play them now and
//! one piece of music. Nothing here knows about the game.

pub struct Clip {
    pub id: u32,
    /// A whole WAV file with plain samples.
    pub wav: Vec<u8>,
}
/// A clip that plays. It stops when a picture comes without it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Voice {
    /// Tells it from every other voice, also earlier ones.
    pub id: u32,
    pub clip: u32,
    pub endless: u32,
    /// Seconds since it started.
    pub since: f32,
    pub gain: f32,
    /// From -1, left, to 1.
    pub pan: f32,
}
/// What surrounds the listener, each from 0 to 1.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Echo {
    pub water: f32,
    pub stone: f32,
    pub hall: f32,
}
#[derive(Default)]
pub struct Music {
    /// Another number for each track. 0 is silence.
    pub id: u32,
    pub volume: f32,
    /// The file, or nothing if it was already sent.
    pub track: Vec<u8>,
}
/// Everything to be heard with the next picture.
#[derive(Default)]
pub struct Speaker {
    pub voices: Vec<Voice>,
    pub echo: Echo,
    pub music: Music,
    pub new_clips: Vec<Clip>,
}
