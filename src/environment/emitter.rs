// Direct, omnidirectional AudioEmitter records used by the playable maps.
use super::Block;
use crate::{collision::V, combat::stereo_pan, invalid, Inventory};
use std::io;

#[derive(Clone)]
pub(crate) struct Emitter {
    pub path: String,
    position: V,
    outside: bool,
    spatial: bool,
    volume: f32,
    near: f32,
    far: f32,
    gap: [f64; 2],
    duration: f64,
    remaining: f64,
    random: u32,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct EmitterFrame {
    pub volume: f32,
    pub pan: f32,
    pub looping: u32,
    pub start: u32,
}

pub(crate) fn read(text: &str, inv: &Inventory) -> io::Result<Vec<Emitter>> {
    text.split("new AudioEmitter(")
        .skip(1)
        .enumerate()
        .map(|(i, body)| {
            if i >= 128 {
                return Err(invalid("too many mission sound emitters"));
            }
            let block = Block(
                body.split_once('}')
                    .ok_or_else(|| invalid("unterminated AudioEmitter"))?
                    .0,
            );
            let name = block.field("fileName")?.to_ascii_lowercase();
            // Escalade uses the underwater jet loop as an ambient source.
            if (!name.starts_with("fx/environment/") && name != "fx/armor/thrust_uw.wav")
                || !name.ends_with(".wav")
                || name.contains("..")
            {
                return Err(invalid("bad AudioEmitter filename"));
            }
            let path = format!("audio/{name}");
            let wav = crate::audio::playable(inv.asset(&path)?)?;
            // Decoded clips use standard 44-byte-header PCM WAVs.
            if wav.len() <= 44
                || &wav[8..16] != b"WAVEfmt "
                || wav[20..22] != [1, 0]
                || &wav[36..40] != b"data"
            {
                return Err(invalid("unsupported AudioEmitter WAV"));
            }
            let rate = u32::from_le_bytes(wav[28..32].try_into().unwrap());
            let bytes = u32::from_le_bytes(wav[40..44].try_into().unwrap());
            if rate == 0 || bytes == 0 || bytes as usize > wav.len() - 44 {
                return Err(invalid("invalid AudioEmitter WAV duration"));
            }
            let duration = f64::from(bytes) / f64::from(rate);
            let [x, y, z] = block.vector("position")?;
            let near = block.number("minDistance")?;
            let far = block.number("maxDistance")?;
            let volume = block.number("volume")?;
            let spatial = block.number("is3D")?;
            let outside = block.number("outsideAmbient")?;
            let gap = [block.number("minLoopGap")?, block.number("maxLoopGap")?]
                .map(|v| f64::from(v) * 0.001);
            if near <= 0.
                || far <= near
                || !(0.0..=1.0).contains(&volume)
                || !matches!(outside, 0. | 1.)
                || gap[0] < 0.
                || gap[1] < gap[0]
                || block.number("useProfileDescription")? != 0.
                || block.number("isLooping")? != 1.
                || block.number("loopCount")? != -1.
                || !matches!(spatial, 0. | 1.)
                || block.number("coneInsideAngle")? != 360.
            {
                return Err(invalid("unsupported AudioEmitter settings"));
            }
            let mut source = Emitter {
                path,
                position: V(x, y, z),
                near,
                far,
                volume,
                spatial: spatial == 1.,
                outside: outside == 1.,
                gap,
                duration,
                remaining: 0.,
                random: (i as u32 + 1).wrapping_mul(0x9e3779b9),
            };
            // Stagger copies of the same clip without consuming gameplay RNG.
            source.remaining = source.draw() * if gap[1] == 0. { duration } else { gap[0] };
            Ok(source)
        })
        .collect()
}

impl Emitter {
    fn draw(&mut self) -> f64 {
        self.random = self.random.wrapping_mul(1664525).wrapping_add(1013904223);
        f64::from(self.random) / 4294967296.
    }

    pub fn advance(&mut self, dt: f64, eye: V, right: V, outside_gain: f32) -> EmitterFrame {
        let delta = if self.spatial {
            self.position - eye
        } else {
            V::default()
        };
        let distance = delta.length();
        // Inverse distance, normalized to reach silence at the authored limit.
        let gain = (self.near / distance.max(self.near))
            * ((self.far - distance) / (self.far - self.near)).clamp(0., 1.);
        let continuous = self.gap[1] == 0.;
        self.remaining -= dt;
        let due = self.remaining <= 0.;
        if due && !continuous {
            self.remaining +=
                self.duration + self.gap[0] + self.draw() * (self.gap[1] - self.gap[0]);
        }
        EmitterFrame {
            volume: self.volume * gain * if self.outside { outside_gain } else { 1. },
            pan: stereo_pan(delta, right),
            looping: u32::from(continuous),
            start: u32::from(due),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source() -> Emitter {
        Emitter {
            path: String::new(),
            position: V(5., 0., 0.),
            near: 5.,
            far: 40.,
            volume: 0.5,
            outside: true,
            spatial: true,
            gap: [0., 0.],
            duration: 2.,
            remaining: 0.,
            random: 23,
        }
    }

    #[test]
    fn non_spatial_wind_tracks_only_outdoor_gain() {
        let mut s = source();
        s.spatial = false;
        let f = s.advance(0., V(105., 0., 0.), V(1., 0., 0.), 0.5);
        assert_eq!((f.volume, f.pan), (0.25, 0.));
    }

    #[test]
    fn spatial_gain_pan_and_outdoor_gate_are_independent() {
        let mut s = source();
        let right = V(1., 0., 0.);
        let f = s.advance(0., V::default(), right, 1.);
        assert_eq!((f.volume, f.pan, f.looping, f.start), (0.5, 1., 1, 1));
        let back = s.advance(0., V::default(), right * -1., 1.);
        assert_eq!(back.pan, -1.);
        assert_eq!(back.volume, f.volume);
        let mid = s.advance(0., V(-5., 0., 0.), right, 1.);
        assert!(mid.volume > 0. && mid.volume < 0.25);
        assert_eq!(s.advance(0., V(-35., 0., 0.), right, 1.).volume, 0.);
        assert_eq!(s.advance(0., V::default(), right, 0.).volume, 0.);
        s.outside = false;
        assert_eq!(s.advance(0., V::default(), right, 0.).volume, 0.5);
    }

    #[test]
    fn calls_wait_for_clip_end_plus_a_gap_and_trigger_once() {
        let mut s = source();
        s.gap = [1., 3.];
        s.remaining = 0.5;
        let mut times = Vec::new();
        for i in 1..=800 {
            let f = s.advance(0.125, V::default(), V::default(), 1.);
            assert_eq!(f.looping, 0);
            if f.start != 0 {
                times.push(i);
                assert_eq!(s.advance(0., V::default(), V::default(), 1.).start, 0);
            }
        }
        assert_eq!(times[0], 4);
        assert!(times.len() > 20);
        assert!(times.windows(2).all(|w| (24..=40).contains(&(w[1] - w[0]))));
    }
}
