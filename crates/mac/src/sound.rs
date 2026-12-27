//! What `native/sound.h` understands.
use tribes_frame::speaker::{Clip, Echo, Speaker, Voice};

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
impl Sent {
    pub(super) fn new(speaker: &mut Speaker) -> (Sound, Self) {
        let clips = std::mem::take(&mut speaker.new_clips);
        let track = std::mem::take(&mut speaker.music.track);
        let sent = clips.iter().map(|clip| NewClip {
            id: clip.id,
            size: clip.wav.len() as u32,
            wav: clip.wav.as_ptr(),
        });
        let sent: Vec<_> = sent.collect();
        let sound = Sound {
            voices: speaker.voices.as_ptr(),
            voice_count: speaker.voices.len(),
            clips: sent.as_ptr(),
            clip_count: sent.len(),
            track: track.as_ptr(),
            track_size: track.len(),
            music: speaker.music.id,
            volume: speaker.music.volume,
            echo: speaker.echo,
            unused: 0,
        };
        let sent = Sent {
            _clips: (clips, sent),
            _track: track,
        };
        (sound, sent)
    }
}
