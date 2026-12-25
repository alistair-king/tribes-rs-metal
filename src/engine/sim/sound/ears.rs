//! What the local player hears of the sounds in the game.
use super::{Clip, Place, Voice, CHANNELS};
use crate::engine::{
    matrix::{self, Transform, Vector},
    sim::Sim,
    speaker::{self, Echo, Speaker},
    vm::Vm,
};
use std::{collections::HashSet, rc::Rc};

/// More voices than these at once are not told apart.
const MOST: usize = 48;
/// Walls further above or below are not looked for.
const TALL: f32 = 200.;

/// What the speakers were sent before.
#[derive(Default)]
pub struct Ears {
    clips: HashSet<u32>,
    track: Option<(Rc<str>, u32)>,
}
impl Ears {
    /// List everything for the next picture. Without an eye, only sounds that
    /// have no place are heard.
    pub fn listen(&mut self, vm: &mut Vm<Sim>, eye: Option<Transform>, to: &mut Speaker) {
        vm.host.sounds.room = eye.and_then(|eye| vm.building(eye.position));
        to.echo = eye.map_or(Echo::default(), |eye| vm.echo(eye.position));
        let voices = vm.host.sounds.voices.values();
        let heard = voices.filter_map(|voice| vm.hear(voice, eye));
        let mut heard: Vec<_> = heard.collect();
        heard.sort_by(|(a, _), (b, _)| b.gain.total_cmp(&a.gain));
        heard.truncate(MOST);
        to.voices.clear();
        for (voice, clip) in heard {
            if self.clips.insert(clip.number) {
                to.new_clips.push(speaker::Clip {
                    id: clip.number,
                    wav: clip.wav.clone(),
                });
            }
            to.voices.push(voice);
        }
        self.listen_to_music(vm, to);
    }
    fn listen_to_music(&mut self, vm: &mut Vm<Sim>, to: &mut Speaker) {
        let sounds = &vm.host.sounds;
        to.music.volume = sounds.volumes[CHANNELS - 1] * sounds.master;
        if self.track == sounds.music {
            return;
        }
        self.track = sounds.music.clone();
        to.music.id = self.track.as_ref().map_or(0, |(_, number)| *number);
        to.music.track.clear();
        if let Some((path, _)) = &self.track {
            match vm.files.read(path) {
                Ok(track) => to.music.track = track,
                Err(e) => vm.unusable(path, e),
            }
        }
    }
}

impl Vm<Sim> {
    fn hear<'a>(
        &self,
        voice: &'a Voice,
        eye: Option<Transform>,
    ) -> Option<(speaker::Voice, &'a Clip)> {
        let sounds = &self.host.sounds;
        let since = self.host.time.checked_sub(voice.begun?)?;
        let mut gain = voice.manner.volume * sounds.volumes[voice.manner.channel] * sounds.master;
        let mut pan = 0.;
        let range = voice.manner.range.filter(|_| voice.place != Place::Flat);
        if let Some([near, far]) = range {
            let eye = eye?;
            let way: Vector = std::array::from_fn(|i| voice.at[i] - eye.position[i]);
            let away = way.iter().map(|n| n * n).sum::<f32>().sqrt();
            gain *= ((far - away) / (far - near)).clamp(0., 1.);
            // Close to the ears a sound has no side.
            let [right, ..] = matrix::transpose(eye.rotation);
            pan = (0..3).map(|i| way[i] * right[i]).sum::<f32>() / away.max(1.);
        }
        if voice.outside {
            gain *= sounds.open;
        }
        let heard = speaker::Voice {
            id: voice.number,
            clip: voice.clip.number,
            endless: voice.is_endless().into(),
            since: since as f32 / 1000.,
            gain,
            pan: pan.clamp(-1., 1.),
        };
        (gain > 0.001).then_some((heard, &*voice.clip))
    }
    /// The building that a place is inside of: it has walls above and below.
    fn building(&mut self, at: Vector) -> Option<u32> {
        let mask = self.types(&["Interior"]);
        let around = self.inside([at, at], mask);
        around.into_iter().find(|id| {
            [-TALL, TALL].into_iter().all(|far| {
                let to = [at[0], at[1], at[2] + far];
                let hit = self.cast(at, to, mask, &[]);
                hit.is_some_and(|hit| hit.object == *id)
            })
        })
    }
    fn echo(&self, eye: Vector) -> Echo {
        let environment = |id: u32| self.host.reference(id, "audioEnvironment");
        let water = self.host.liquid(eye, 0.01).map(|liquid| liquid.id);
        let room = water.or(self.host.sounds.room).and_then(environment);
        let Some(room) = room else {
            return Echo::default();
        };
        let level = self.host.number(room, "effectVolume").clamp(0., 1.);
        let mut echo = Echo::default();
        match &*self.host.text(room, "room").to_ascii_uppercase() {
            "GENERIC" => {}
            "UNDERWATER" => echo.water = level,
            "AUDITORIUM" | "CONCERTHALL" | "ARENA" | "HANGAR" | "CAVE" => echo.hall = level,
            _ => echo.stone = level,
        }
        echo
    }
}
