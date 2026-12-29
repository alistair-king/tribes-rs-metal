//! What a player hears: sounds that scripts play, voices, and what the engine
//! adds for things that move, shoot or work. Follows the original program, see
//! `docs/original-executable.md`.
use super::{
    functions::{number, text_of},
    net::Heard,
    player::TICK,
    world::World,
};
use crate::{
    audio,
    matrix::{self, Transform, Vector},
    speaker::{self, Speaker},
    vm::{number::to_int, Level, Native, Vm},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    f32::consts::FRAC_PI_2,
    rc::Rc,
};

pub(super) use watch::Motion;

mod floor;
mod watch;

/// How much quieter half of a volume in the settings is, where 1 is silence.
const HALF: f32 = 0.069;
/// A volume counts as at least this much.
const LEAST: f32 = 0.01;
/// A sound from the side is this many times louder in the closer ear.
const SIDE: f32 = 10.;
/// More voices than these at once are not told apart.
const MOST: usize = 48;
/// The kind of sound that voices are, for how far they can be heard.
pub(super) const VOICE: &str = "Profile3dVoice";
/// So many letters of a voice line reach the others.
const LINE: usize = 7;

struct Clip {
    number: u32,
    wav: Vec<u8>,
    seconds: f64,
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Place {
    /// The same from everywhere.
    Flat,
    At(Vector),
    /// Moves with this object.
    With(u32),
}
/// Sounds that an object has one of at a time.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Part {
    /// Scripts have several.
    Slot(u32),
    Thread(usize),
    Weapon(usize),
    /// What it does all the time, and what it does while it moves.
    Hum,
    Move,
    Line,
}
/// How a sound spreads.
#[derive(Clone, Copy)]
struct Manner {
    /// From 0, as it is in the file, to 1, which is silence.
    quieter: f32,
    /// Where it starts to fade and where it ends.
    range: [f32; 2],
    repeats: bool,
}
struct Voice {
    clip: Rc<Clip>,
    manner: Manner,
    place: Place,
    /// The latest known place.
    at: Vector,
    begun: f64,
    /// The data block of the sound, if it has one.
    data: Option<u32>,
}
#[derive(Default)]
pub(super) struct Sounds {
    /// Without a screen there is nobody to listen.
    pub is_on: bool,
    /// Seconds since the program began.
    time: f64,
    clips: HashMap<String, Option<Rc<Clip>>>,
    /// By a number that no other one had.
    voices: BTreeMap<u32, Voice>,
    last: u32,
    parts: HashMap<(u32, Part), u32>,
    /// What the speakers already have.
    sent: HashSet<u32>,
    watch: watch::Watch,
    floors: floor::Floors,
}

impl Sounds {
    /// The match is over, and with it everything that made a sound.
    pub(super) fn end_match(&mut self) {
        self.voices.clear();
        self.parts.clear();
        self.watch = watch::Watch::default();
        self.floors = floor::Floors::default();
    }
}

type Row = (&'static str, usize, usize, Native<World>);
pub(super) const TABLE: &[Row] = &[
    ("playSound", 2, 2, |vm, a| {
        let data = vm.host.find_data(&a[0]);
        let at = matrix::numbers(&a[1]);
        if let Some(sound) = data {
            vm.host.net.hear(Heard::At(sound, at));
        }
        play(vm, data, Place::At(at));
        text_of(data.is_some())
    }),
    ("playVoice", 2, 2, |vm, a| {
        let id = vm.host.server.client(&a[0]).map(|client| client.id);
        let body = id.and_then(|id| client_body(&vm.host, id));
        if let Some((id, body)) = id.zip(body) {
            let line: String = a[1].chars().take(LINE).collect();
            let place = Place::At(vm.host.place(body).position);
            vm.host.net.hear(Heard::Voice(id, line.as_str().into()));
            speak(vm, id, &line, place);
        }
        text_of(id.is_some())
    }),
    // One way to play is as good as another.
    ("sfxQuery", 1, 1, |_, a| text_of(to_int(&a[0]) == 1)),
];
/// For objects.
pub(super) const BASE: &[Row] = &[("playSound", 3, 3, |vm, a| {
    let id = vm.host.object(&a[0]);
    let data = vm.host.find_data(&a[1]);
    if let Some(id) = id {
        let slot = to_int(&a[2]);
        vm.host.net.hear(Heard::With {
            object: id,
            slot,
            sound: data,
        });
        start(vm, id, Part::Slot(slot), data);
    }
    text_of(id.is_some() && data.is_some())
})];

fn client_body(world: &World, id: u32) -> Option<u32> {
    world.server.client_by_id(id)?.owned
}

fn clip(vm: &mut Vm<World>, name: &str) -> Option<Rc<Clip>> {
    let name = name.to_ascii_lowercase();
    if let Some(known) = vm.host.sounds.clips.get(&name) {
        return known.clone();
    }
    let read = vm.files.read(&name);
    let wav = read.and_then(|bytes| Ok(audio::playable(&bytes)?.into_owned()));
    let clip = match wav {
        Ok(wav) => {
            let word = |i: usize| wav.get(i..i + 4)?.try_into().ok().map(u32::from_le_bytes);
            // The header says how many bytes a second takes.
            let rate = word(28).unwrap_or(0).max(1);
            let seconds = wav.len().saturating_sub(44) as f64 / f64::from(rate);
            Some(Rc::new(Clip {
                number: vm.host.sounds.clips.len() as u32 + 1,
                wav,
                seconds,
            }))
        }
        Err(e) => {
            vm.print(Level::Warning, format!("Could not play {name}: {e}"));
            None
        }
    };
    vm.host.sounds.clips.insert(name, clip.clone());
    clip
}
fn add(vm: &mut Vm<World>, file: &str, manner: Manner, place: Place) -> Option<u32> {
    if !vm.host.sounds.is_on {
        return None;
    }
    let clip = clip(vm, file)?;
    let at = match place {
        Place::Flat => [0.; 3],
        Place::At(at) => at,
        Place::With(id) => vm.host.place(id).position,
    };
    let sounds = &mut vm.host.sounds;
    sounds.last += 1;
    let voice = Voice {
        clip,
        manner,
        place,
        at,
        begun: sounds.time,
        data: None,
    };
    sounds.voices.insert(sounds.last, voice);
    Some(sounds.last)
}
fn manner(world: &World, profile: u32) -> (Manner, bool) {
    let n = |field| world.number(profile, field);
    let flags = world.text(profile, "flags").to_ascii_uppercase();
    let near = n("minDistance");
    let manner = Manner {
        quieter: n("baseVolume"),
        range: [near, n("maxDistance").max(near + 0.01)],
        repeats: flags.contains("SFX_IS_LOOPING"),
    };
    (manner, flags.contains("_3D"))
}
/// Play a `SoundData`.
pub(super) fn play(vm: &mut Vm<World>, data: Option<u32>, place: Place) -> Option<u32> {
    let data = data?;
    let file = vm.host.text(data, "wavFileName").to_owned();
    let profile = vm.host.find_data(vm.host.text(data, "profile"))?;
    let (manner, has_place) = manner(&vm.host, profile);
    let place = if has_place { place } else { Place::Flat };
    let voice = add(vm, &file, manner, place)?;
    vm.host.sounds.voices.get_mut(&voice)?.data = Some(data);
    Some(voice)
}
/// Play what a field of a data block names.
pub(super) fn play_field(vm: &mut Vm<World>, data: u32, field: &str, place: Place) {
    if vm.host.sounds.is_on {
        let sound = vm.host.find_data(vm.host.text(data, field));
        play(vm, sound, place);
    }
}
/// A foot of a player touches the ground: 1 is the right one.
pub(super) fn step(vm: &mut Vm<World>, player: u32, data: u32, foot: u32) {
    let field = match foot {
        1 => "rFootSounds",
        2 => "lFootSounds",
        _ => return,
    };
    if !vm.host.sounds.is_on {
        return;
    }
    let Some(kind) = floor::under(vm, player) else {
        return;
    };
    let names = vm.host.text(data, field);
    let sound = names.split('\t').nth(kind);
    let sound = sound.and_then(|name| vm.host.find_data(name));
    play(vm, sound, Place::With(player));
}
/// Play a file that has no place.
pub(super) fn flat(vm: &mut Vm<World>, file: &str) {
    let manner = Manner {
        quieter: 0.,
        range: [0.; 2],
        repeats: false,
    };
    add(vm, file, manner, Place::Flat);
}
/// Start the sound of a part of an object, instead of what it plays now.
pub(super) fn start(vm: &mut Vm<World>, id: u32, part: Part, data: Option<u32>) {
    stop(&mut vm.host, id, part);
    if let Some(voice) = play(vm, data, Place::With(id)) {
        vm.host.sounds.parts.insert((id, part), voice);
    }
}
fn stop(world: &mut World, id: u32, part: Part) {
    if let Some(voice) = world.sounds.parts.remove(&(id, part)) {
        world.sounds.voices.remove(&voice);
    }
}
/// The same, but a sound that already plays goes on.
fn keep(vm: &mut Vm<World>, id: u32, part: Part, data: Option<u32>) {
    let sounds = &vm.host.sounds;
    let voice = sounds.parts.get(&(id, part));
    let voice = voice.and_then(|voice| sounds.voices.get(voice));
    if voice.and_then(|voice| voice.data) != data {
        start(vm, id, part, data);
    }
}
fn has_voices(vm: &Vm<World>) -> bool {
    let wanted = vm.global("pref::playVoices");
    wanted.is_empty() || super::functions::truth(&wanted)
}
/// A line in the voice of a client, who says one at a time.
pub(super) fn speak(vm: &mut Vm<World>, client: u32, line: &str, place: Place) {
    let person = vm.host.server.client_by_id(client);
    let Some(voice) = person.map(|client| client.person.voice.clone()) else {
        return;
    };
    if !has_voices(vm) || !vm.host.sounds.is_on {
        return;
    }
    // Lines that no voice has are there for all of them.
    let files = [format!("{voice}.w{line}.wav"), format!("w{line}.wav")];
    let Some(file) = files.iter().find(|file| vm.files.is_file(file)) else {
        return;
    };
    let profile = vm.host.find_data(VOICE);
    let Some(profile) = profile else { return };
    let (manner, _) = manner(&vm.host, profile);
    stop(&mut vm.host, client, Part::Line);
    if let Some(voice) = add(vm, file, manner, place) {
        vm.host.sounds.parts.insert((client, Part::Line), voice);
    }
}
/// The sound that a message names after its text.
pub(super) fn message(vm: &mut Vm<World>, sender: Option<u32>, name: &str) {
    match sender {
        Some(client) => speak(vm, client, name, Place::Flat),
        None if has_voices(vm) => flat(vm, name),
        None => {}
    }
}

/// Follow what moves, and drop what is over.
pub(super) fn tick(vm: &mut Vm<World>) {
    if !vm.host.sounds.is_on {
        return;
    }
    vm.host.sounds.time += f64::from(TICK);
    for name in std::mem::take(&mut vm.host.screens.sounds) {
        flat(vm, name);
    }
    watch::tick(vm);
    let mut sounds = std::mem::take(&mut vm.host.sounds);
    let world = &vm.host;
    let is_there = |id| world.base(id).is_some() || world.server.client_by_id(id).is_some();
    let time = sounds.time;
    sounds.voices.retain(|_, voice| {
        if let Place::With(id) = voice.place {
            match world.base(id) {
                Some(base) => voice.at = base.position,
                // Something short goes on after its object is gone.
                None if voice.manner.repeats => return false,
                None => voice.place = Place::At(voice.at),
            }
        }
        voice.manner.repeats || time - voice.begun < voice.clip.seconds
    });
    let voices = &sounds.voices;
    sounds
        .parts
        .retain(|(id, _), voice| is_there(*id) && voices.contains_key(voice));
    vm.host.sounds = sounds;
}

/// A volume of the settings.
fn setting(vm: &Vm<World>, name: &str) -> f32 {
    match &*vm.global(name) {
        "" => 0.,
        text => -number(text).clamp(LEAST, 1.).log2() * HALF,
    }
}
/// List everything for the next picture. Without an eye, only sounds that have
/// no place are heard.
pub(super) fn listen(vm: &mut Vm<World>, eye: Option<Transform>, to: &mut Speaker) {
    let settings = ["pref::sfx2dVolume", "pref::sfx3dVolume"].map(|name| setting(vm, name));
    let sounds = &mut vm.host.sounds;
    let mut heard = Vec::new();
    for (id, voice) in &sounds.voices {
        let Some((gain, pan)) = hear(voice, eye, settings) else {
            continue;
        };
        let heard_voice = speaker::Voice {
            id: *id,
            clip: voice.clip.number,
            endless: voice.manner.repeats.into(),
            since: (sounds.time - voice.begun) as f32,
            gain,
            pan,
        };
        heard.push((heard_voice, voice.clip.clone()));
    }
    heard.sort_by(|(a, _), (b, _)| b.gain.total_cmp(&a.gain));
    heard.truncate(MOST);
    to.voices.clear();
    for (voice, clip) in heard {
        if sounds.sent.insert(clip.number) {
            to.new_clips.push(speaker::Clip {
                id: clip.number,
                wav: clip.wav.clone(),
            });
        }
        to.voices.push(voice);
    }
}
/// How loud it is, and from which side it comes.
fn hear(voice: &Voice, eye: Option<Transform>, settings: [f32; 2]) -> Option<(f32, f32)> {
    let [flat, placed] = settings;
    let quieter = |n: f32| 10f32.powf(-5. * n);
    if voice.place == Place::Flat {
        return Some((quieter(voice.manner.quieter + flat), 0.));
    }
    let eye = eye?;
    let way: Vector = std::array::from_fn(|i| voice.at[i] - eye.position[i]);
    let away = way.iter().map(|n| n * n).sum::<f32>().sqrt();
    let [near, far] = voice.manner.range;
    if away >= far {
        return None;
    }
    let own = voice.manner.quieter + placed;
    let part = ((away - near) / (far - near)).max(0.);
    let [right, ..] = matrix::transpose(eye.rotation);
    let side = (0..3).map(|i| way[i] * right[i]).sum::<f32>() / away.max(1.);
    // The speakers turn from one ear to the other. The closer ear hears it as
    // loud as without a side.
    let turned = SIDE.powf(side.abs()).atan();
    let gain = quieter(own + (1. - own) * part) * std::f32::consts::FRAC_1_SQRT_2 / turned.sin();
    Some((gain, (turned / FRAC_PI_2 * 2. - 1.) * side.signum()))
}

#[cfg(test)]
impl Sounds {
    /// The files that play now.
    pub(super) fn playing(&self) -> Vec<&str> {
        let name = |number: u32| {
            let mut all = self.clips.iter();
            all.find(|(_, clip)| clip.as_ref().is_some_and(|clip| clip.number == number))
        };
        let voices = self.voices.values();
        voices
            .filter_map(|voice| Some(name(voice.clip.number)?.0.as_str()))
            .collect()
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sounds_fade_and_have_a_side() {
        let clip = Rc::new(Clip {
            number: 1,
            wav: Vec::new(),
            seconds: 1.,
        });
        let voice = |at, place| Voice {
            clip: clip.clone(),
            manner: Manner {
                quieter: 0.,
                range: [5., 45.],
                repeats: false,
            },
            place,
            at,
            begun: 0.,
            data: None,
        };
        let eye = Some(Transform::parse(""));
        let hear = |at| hear(&voice(at, Place::At(at)), eye, [0.; 2]);
        let is_near = |a: f32, b: f32| (a - b).abs() < 1e-4;
        let (gain, pan) = hear([0., 5., 0.]).unwrap();
        assert!(is_near(gain, 1.) && is_near(pan, 0.));
        // A tenth of the way is ten decibels.
        let (gain, _) = hear([0., 9., 0.]).unwrap();
        assert!(is_near(gain, 10f32.powf(-0.5)));
        assert!(hear([0., 45., 0.]).is_none());
        let [(_, right), (_, left)] = [2., -2.].map(|x| hear([x, 0., 0.]).unwrap());
        assert!(right > 0.8 && is_near(left, -right));
        let flat = voice([900.; 3], Place::Flat);
        let (gain, _) = super::hear(&flat, None, [HALF, 0.]).unwrap();
        assert!(is_near(gain, 10f32.powf(-0.345)));
    }
}
