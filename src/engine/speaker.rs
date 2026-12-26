//! What `native/sound.h` understands: clips, the voices that play them now and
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

#[repr(C)]
struct NewClip {
    id: u32,
    size: u32,
    wav: *const u8,
}
#[repr(C)]
pub(super) struct Sound {
    voices: *const Voice,
    voice_count: usize,
    clips: *const NewClip,
    clip_count: usize,
    track: *const u8,
    track_size: usize,
    music: u32,
    volume: f32,
    echo: Echo,
    unused: u32,
}
/// Keeps the memory that a `Sound` points to.
pub(super) struct Sent {
    _clips: (Vec<Clip>, Vec<NewClip>),
    _track: Vec<u8>,
}
impl Speaker {
    pub(super) fn send(&mut self) -> (Sound, Sent) {
        let clips = std::mem::take(&mut self.new_clips);
        let track = std::mem::take(&mut self.music.track);
        let sent = clips.iter().map(|clip| NewClip {
            id: clip.id,
            size: clip.wav.len() as u32,
            wav: clip.wav.as_ptr(),
        });
        let sent: Vec<_> = sent.collect();
        let sound = Sound {
            voices: self.voices.as_ptr(),
            voice_count: self.voices.len(),
            clips: sent.as_ptr(),
            clip_count: sent.len(),
            track: track.as_ptr(),
            track_size: track.len(),
            music: self.music.id,
            volume: self.music.volume,
            echo: self.echo,
            unused: 0,
        };
        let sent = Sent {
            _clips: (clips, sent),
            _track: track,
        };
        (sound, sent)
    }
}
