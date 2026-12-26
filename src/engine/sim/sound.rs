//! What can be heard. Scripts and the engine start voices, and the scene asks
//! how loud each of them is for the player.
use super::{
    connection::CLIENT,
    methods::{add_rows, this, truth, Row},
    Sim, TICK,
};
use crate::{
    audio,
    engine::{
        matrix::{self, Vector},
        vm::{number::to_float, number::to_int, Objects, Value, Vm},
    },
    network::wire,
};
use std::{
    collections::{BTreeMap, HashMap},
    rc::Rc,
};

pub(super) mod ears;
mod steps;

/// Milliseconds in which sounds from outside fade behind walls.
const FADE: f32 = 300.;
/// Channels with a volume of their own.
const CHANNELS: usize = 6;

/// Samples that are ready to play.
struct Clip {
    #[cfg(test)]
    name: Rc<str>,
    number: u32,
    wav: Vec<u8>,
    /// Milliseconds.
    length: u32,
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
    Slot(usize),
    Image(usize),
    Jet,
    Engine,
    Slide,
    Flight,
    Room,
    Breath,
}
/// The fields of an AudioDescription, which emitters have as well.
#[derive(Clone)]
struct Manner {
    volume: f32,
    /// Where it starts to fade and where it ends, if the place matters.
    range: Option<[f32; 2]>,
    channel: usize,
    repeats: bool,
    /// Times to play. None goes on.
    count: Option<i32>,
    /// Shortest and longest pause between two.
    pause: [u32; 2],
}
struct Voice {
    profile: u32,
    clip: Rc<Clip>,
    manner: Manner,
    place: Place,
    /// The latest known place.
    at: Vector,
    /// Time of its start. None waits for a script.
    begun: Option<u32>,
    /// Fades inside of buildings and under water.
    outside: bool,
    /// Another number for each time it plays.
    number: u32,
}
impl Voice {
    fn is_endless(&self) -> bool {
        self.manner.repeats && self.manner.count.is_none() && self.manner.pause[1] == 0
    }
}
pub(super) struct Sounds {
    clips: HashMap<Rc<str>, Option<Rc<Clip>>>,
    voices: BTreeMap<u32, Voice>,
    parts: HashMap<(u32, Part), u32>,
    /// What targets say.
    lines: HashMap<u32, u32>,
    /// The last handle, and the last number of a voice for the speakers.
    last: [u32; 2],
    volumes: [f32; CHANNELS],
    master: f32,
    /// A file, with another number each time.
    music: Option<(Rc<str>, u32)>,
    tracks: u32,
    /// The building around the listener.
    room: Option<u32>,
    /// How much comes in from outside.
    open: f32,
    dice: u32,
    steps: HashMap<u32, steps::Feet>,
    ground: Option<(Rc<str>, Option<crate::terrain::Materials>)>,
    /// What footsteps on a texture do.
    surfaces: HashMap<Rc<str>, steps::Surface>,
}
impl Default for Sounds {
    fn default() -> Self {
        Self {
            clips: HashMap::new(),
            voices: BTreeMap::new(),
            parts: HashMap::new(),
            lines: HashMap::new(),
            last: [0; 2],
            volumes: [1.; CHANNELS],
            master: 1.,
            music: None,
            tracks: 0,
            room: None,
            open: 1.,
            dice: 1,
            steps: HashMap::new(),
            ground: None,
            surfaces: HashMap::new(),
        }
    }
}
impl Sounds {
    pub(super) fn forget(&mut self, id: u32) {
        self.steps.remove(&id);
        let own = self.parts.keys().filter(|(object, _)| *object == id);
        for key in own.copied().collect::<Vec<_>>() {
            self.stop_part(key);
        }
    }
    fn stop_part(&mut self, key: (u32, Part)) {
        if let Some(handle) = self.parts.remove(&key) {
            // Something short goes on after its object is gone.
            if self.voices.get(&handle).is_some_and(|v| v.manner.repeats) {
                self.voices.remove(&handle);
            }
        }
    }
}

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}

impl Manner {
    fn read(sim: &Sim, id: u32) -> Self {
        let n = |name| sim.number(id, name);
        let kind = sim.text(id, "type");
        let named = sim.class(id).field("type").and_then(|field| {
            let mut words = field.words.iter();
            words.position(|word| word.eq_ignore_ascii_case(&kind))
        });
        let near = n("minDistance").max(0.);
        Self {
            volume: n("volume").clamp(0., 1.),
            range: sim
                .is_on(id, "is3D")
                .then(|| [near, n("maxDistance").max(near + 0.01)]),
            channel: named.unwrap_or(to_int(&kind) as usize).min(CHANNELS - 1),
            repeats: sim.is_on(id, "isLooping"),
            count: Some(n("loopCount") as i32).filter(|count| *count >= 0),
            pause: ["minLoopGap", "maxLoopGap"].map(|name| n(name).max(0.) as u32),
        }
    }
}

impl Vm<Sim> {
    /// Without a screen there is nobody to listen.
    fn has_ears(&self) -> bool {
        self.host.find("Canvas").is_some()
    }
    fn clip(&mut self, name: &str) -> Option<Rc<Clip>> {
        let key: Rc<str> = name.to_ascii_lowercase().into();
        if let Some(known) = self.host.sounds.clips.get(&key) {
            return known.clone();
        }
        let mut path = format!("audio/{key}");
        if !path.ends_with(".wav") {
            path += ".wav";
        }
        let read = self.files.read(&path);
        let read = read.and_then(|bytes| audio::playable(&bytes).map(|wav| wav.into_owned()));
        let number = self.host.sounds.clips.len() as u32 + 1;
        let clip = match read {
            Ok(wav) => {
                let word = |i: usize| wav.get(i..i + 4)?.try_into().ok().map(u32::from_le_bytes);
                // The header says how many bytes a second takes.
                let rate = word(28).unwrap_or(0).max(1);
                let length = (wav.len().saturating_sub(44) as u64 * 1000 / u64::from(rate)) as u32;
                Some(Rc::new(Clip {
                    #[cfg(test)]
                    name: key.clone(),
                    number,
                    wav,
                    length,
                }))
            }
            Err(e) => {
                self.unusable(&path, e);
                None
            }
        };
        self.host.sounds.clips.insert(key, clip.clone());
        clip
    }
    fn add_voice(&mut self, name: &str, manner: Manner, place: Place) -> Option<u32> {
        if !self.has_ears() {
            return None;
        }
        let clip = self.clip(name)?;
        let sounds = &mut self.host.sounds;
        for last in &mut sounds.last {
            *last += 1;
        }
        let [handle, number] = sounds.last;
        let voice = Voice {
            profile: 0,
            clip,
            manner,
            place,
            at: [0.; 3],
            begun: None,
            outside: false,
            number,
        };
        sounds.voices.insert(handle, voice);
        Some(handle)
    }
    /// A voice for an AudioProfile, which waits for its start.
    fn profile_voice(&mut self, profile: u32, place: Place) -> Option<u32> {
        let description = self.host.reference(profile, "description")?;
        let manner = Manner::read(&self.host, description);
        let name = self.host.text(profile, "filename");
        let handle = self.add_voice(&name, manner, place)?;
        self.host.sounds.voices.get_mut(&handle)?.profile = profile;
        Some(handle)
    }
    fn start_voice(&mut self, handle: u32) {
        let now = self.host.time;
        let known = |place| match place {
            Place::With(id) if self.host.get(id).is_some() => Some(self.host.position(id)),
            Place::At(at) => Some(at),
            _ => None,
        };
        let voices = &self.host.sounds.voices;
        let at = voices.get(&handle).and_then(|voice| known(voice.place));
        if let Some(voice) = self.host.sounds.voices.get_mut(&handle) {
            voice.begun = Some(now);
            voice.at = at.unwrap_or(voice.at);
        }
    }
    /// Play an AudioProfile. The result is a handle for scripts.
    pub(super) fn sound(&mut self, profile: Option<u32>, place: Place) -> Option<u32> {
        let handle = self.profile_voice(profile?, place)?;
        self.start_voice(handle);
        Some(handle)
    }
    /// A line in the voice that a target has. Without a place it comes from the
    /// target's object. A target can be limited to a `single` line at a time.
    pub(super) fn speak(
        &mut self,
        target: u32,
        file: &str,
        description: u32,
        place: Option<Place>,
        single: bool,
    ) {
        let Some((voice, object)) = self.host.targets.voice(target) else {
            return;
        };
        let voice = self.tagged(&voice);
        let object = object.filter(|id| self.host.get(*id).is_some());
        let at = object.map(|id| Place::At(self.host.position(id)));
        let Some(place) = place.or(at) else {
            return;
        };
        if voice.is_empty() || file.is_empty() {
            return;
        }
        let manner = Manner::read(&self.host, description);
        let handle = self.add_voice(&format!("voice/{voice}/{file}"), manner, place);
        if let Some(handle) = handle {
            self.start_voice(handle);
            if single {
                let old = self.host.sounds.lines.insert(target, handle);
                self.host.sounds.voices.remove(&old.unwrap_or(0));
            }
        }
    }
    /// Play the sound that a datablock has in a field.
    pub(super) fn sound_of(&mut self, data: u32, field: &str, place: Place) {
        let profile = self.host.reference(data, field);
        self.sound(profile, place);
    }
    /// Start the sound of a part of an object again, or end it.
    pub(super) fn set_sound(&mut self, id: u32, part: Part, profile: Option<u32>) {
        self.host.sounds.stop_part((id, part));
        if let Some(handle) = self.sound(profile, Place::With(id)) {
            self.host.sounds.parts.insert((id, part), handle);
        }
    }
    /// The same, but a sound that already plays goes on.
    pub(super) fn keep_sound(&mut self, id: u32, part: Part, profile: Option<u32>) {
        let sounds = &self.host.sounds;
        let playing = sounds.parts.get(&(id, part));
        let playing = playing.and_then(|handle| sounds.voices.get(handle));
        if playing.map(|voice| voice.profile) != profile {
            self.set_sound(id, part, profile);
        }
    }
    /// The same for a sound that a field of the datablock names.
    fn keep_field(&mut self, id: u32, part: Part, field: Option<&str>) {
        let data = self.host.reference(id, "dataBlock");
        let profile = data.zip(field);
        let profile = profile.and_then(|(data, field)| self.host.reference(data, field));
        self.keep_sound(id, part, profile);
    }

    /// Follow what moves, start what lasts and drop what is over.
    pub(super) fn tick_sounds(&mut self) {
        if !self.has_ears() {
            return;
        }
        for id in self.host.space.placed.clone() {
            if self.host.is_a(id, "Projectile") {
                let flies = self
                    .host
                    .shots
                    .get(&id)
                    .is_some_and(|shot| shot.is_flying());
                self.keep_field(id, Part::Flight, flies.then_some("sound"));
            } else if self.host.is_a(id, "Player") {
                self.tick_steps(id);
            } else if self.host.is_a(id, "Vehicle") {
                self.vehicle_sounds(id);
            } else if self.host.is_a(id, "Precipitation") {
                let falls = self.host.strength(id, super::storm::Part::Drops) > 0.;
                let open = falls && self.host.sounds.room.is_none();
                self.keep_field(id, Part::Flight, open.then_some("soundProfile"));
            } else if self.host.is_a(id, "AudioEmitter") {
                self.emit(id);
            }
        }
        let room = self.host.sounds.room;
        let rooms = self.host.sounds.parts.keys();
        let rooms: Vec<_> = rooms.filter(|(_, part)| *part == Part::Room).collect();
        let left = rooms.into_iter().find(|(id, _)| Some(*id) != room);
        if let Some(key) = left.copied() {
            self.host.sounds.stop_part(key);
        }
        if let Some(room) = room.filter(|id| self.host.get(*id).is_some()) {
            let profile = self.host.reference(room, "audioProfile");
            self.keep_sound(room, Part::Room, profile);
        }

        let now = self.host.time;
        let mut voices = std::mem::take(&mut self.host.sounds.voices);
        let sounds = &mut self.host.sounds;
        voices.retain(|_, voice| {
            let Some(begun) = voice.begun else {
                return true;
            };
            if voice.is_endless() || now < begun.saturating_add(voice.clip.length) {
                return true;
            }
            voice.manner.count = voice.manner.count.map(|count| count - 1);
            let again = voice.manner.repeats && voice.manner.count.is_none_or(|n| n > 0);
            if again {
                sounds.last[1] += 1;
                voice.number = sounds.last[1];
                sounds.dice = sounds.dice.wrapping_mul(48271) % 0x7fff_ffff;
                let [least, most] = voice.manner.pause;
                let wait = least + sounds.dice % (most.saturating_sub(least) + 1);
                voice.begun = Some(now + wait);
            }
            again
        });
        for voice in voices.values_mut() {
            if let Place::With(id) = voice.place {
                if self.host.get(id).is_some() {
                    voice.at = self.host.position(id);
                }
            }
        }
        self.host.sounds.voices = voices;
        let sounds = &mut self.host.sounds;
        let step = TICK as f32 / FADE;
        let goal = if sounds.room.is_some() { 0. } else { 1. };
        sounds.open += (goal - sounds.open).clamp(-step, step);
    }
    fn vehicle_sounds(&mut self, id: u32) {
        let Some(data) = self.host.reference(id, "dataBlock") else {
            return;
        };
        let runs = self.host.is_alive(id);
        self.keep_field(id, Part::Engine, runs.then_some("engineSound"));
        let jets = runs && self.host.vehicle_works(id).is_some_and(|works| works.jets);
        self.keep_field(id, Part::Jet, jets.then_some("jetSound"));
        let floats = runs && self.host.is_a(data, "HoverVehicleData");
        self.keep_field(id, Part::Slide, floats.then_some("floatSound"));
    }
    /// An emitter has a profile, or a file and its own description.
    fn emit(&mut self, id: u32) {
        if self.host.sounds.parts.contains_key(&(id, Part::Slot(0))) {
            return;
        }
        let name = self.host.text(id, "fileName");
        let place = Place::At(self.host.position(id));
        let profile = self.host.reference(id, "profile");
        let description = self.host.reference(id, "description");
        let description = match profile {
            Some(profile) if self.host.is_on(id, "useProfileDescription") => {
                self.host.reference(profile, "description")
            }
            _ => description,
        };
        let shared = self.host.is_on(id, "useProfileDescription");
        let source = description.filter(|_| shared).unwrap_or(id);
        let manner = Manner::read(&self.host, source);
        let name = match profile {
            Some(profile) if name.is_empty() => self.host.text(profile, "filename"),
            _ => name,
        };
        if name.is_empty() {
            return;
        }
        if let Some(handle) = self.add_voice(&name, manner, place) {
            self.start_voice(handle);
            let outside = self.host.is_on(id, "outsideAmbient");
            if let Some(voice) = self.host.sounds.voices.get_mut(&handle) {
                voice.outside = outside;
            }
            self.host.sounds.parts.insert((id, Part::Slot(0)), handle);
        }
    }

    /// The files that play now, for tests.
    #[cfg(test)]
    pub(super) fn playing(&self) -> Vec<String> {
        let voices = self.host.sounds.voices.values();
        let playing = voices.filter(|voice| voice.begun.is_some_and(|t| t <= self.host.time));
        playing.map(|voice| voice.clip.name.to_string()).collect()
    }
    /// The track has come to its end. Scripts choose the next one.
    pub fn end_music(&mut self) {
        if self.host.sounds.music.take().is_some() {
            self.call("finishedMusicStream", &["false".into()]);
        }
    }
}

fn channel(text: &str) -> Option<usize> {
    Some(to_int(text) as usize).filter(|i| *i < CHANNELS)
}
fn handle(handle: Option<u32>) -> Value {
    handle.unwrap_or(0).into()
}
/// Three numbers from an argument on, together or one by one.
fn place(a: &[Rc<str>], from: usize) -> Place {
    match a.len().saturating_sub(from) {
        0 => Place::Flat,
        1 => Place::At(matrix::numbers(&a[from])),
        _ => Place::At(std::array::from_fn(|i| {
            a.get(from + i).map_or(0., |n| to_float(n) as f32)
        })),
    }
}
impl Vm<Sim> {
    /// Tell a player elsewhere about a sound. False if it isn't elsewhere.
    fn post_sound(&mut self, id: u32, profile: Option<u32>, place: Place) -> bool {
        let elsewhere = self.host.net.guests.contains_key(&id);
        let Some(guest) = self.hearer(id) else {
            return false;
        };
        let number = profile.and_then(|id| guest.seen.datablocks.get(&id));
        if let Some(number) = number {
            let mut fields = vec![("profile", wire::Value::Number((*number).into()))];
            let class = match place {
                Place::At(at) => {
                    fields.push(("position", wire::Value::Place(at)));
                    "Sim3DAudioEvent"
                }
                _ => "Sim2DAudioEvent",
            };
            guest.peer.link.post(wire::Record { class, fields });
        }
        elsewhere
    }
    /// Tell everyone elsewhere what a target says.
    fn post_line(&mut self, target: u32, file: &str, description: u32, single: bool) {
        let object = self.host.targets.object(target as i32);
        let at = object.map(|id| self.host.position(id));
        for guest in self.host.hearers() {
            let number = |n: u32| wire::Value::Number(n.into());
            let mut fields = vec![
                ("target", number(target)),
                ("file", guest.peer.link.tag(file)),
            ];
            if let Some(data) = guest.seen.datablocks.get(&description) {
                fields.push(("description", number(*data)));
            }
            fields.push(("placed", number(at.is_some().into())));
            if let Some(at) = at {
                fields.push(("position", wire::Value::Place(at)));
            }
            fields.push(("single", number(single.into())));
            guest.peer.link.post(wire::Record {
                class: "SimTargetAudioEvent",
                fields,
            });
        }
    }
}
/// Send a sound to a player. Only the one at this computer hears it here.
fn send(vm: &mut Vm<Sim>, a: &[Rc<str>], place: Place) -> Value {
    let profile = vm.host.find(&a[1]);
    if vm.post_sound(this(a), profile, place) {
        return profile.is_some().into();
    }
    if vm.host.find(CLIENT) != Some(this(a)) {
        return true.into();
    }
    vm.sound(profile, place).is_some().into()
}

const CALLS: &[Row] = &[
    ("GameConnection", "play2D", |vm, a| send(vm, a, Place::Flat)),
    ("GameConnection", "play3D", |vm, a| {
        send(vm, a, Place::At(matrix::numbers(&a[2])))
    }),
    ("", "playTargetAudio", |vm, a| {
        let file = vm.tagged(&a[1]);
        if let Some(description) = vm.host.find(&a[2]) {
            let (target, single) = (to_int(&a[0]), truth(&a[3]));
            vm.post_line(target, &file, description, single);
            vm.speak(target, &file, description, None, single);
        }
        ().into()
    }),
    // A handle or a profile, then a place.
    ("", "alxPlay", |vm, a| {
        let known = to_int(&a[0]);
        if a.len() == 1 && vm.host.sounds.voices.contains_key(&known) {
            vm.start_voice(known);
            return known.into();
        }
        let profile = vm.host.find(&a[0]);
        handle(vm.sound(profile, place(a, 1)))
    }),
    ("", "alxCreateSource", |vm, a| {
        let Some(id) = vm.host.find(&a[0]) else {
            return 0u32.into();
        };
        let made = if vm.host.is_a(id, "AudioDescription") {
            let manner = Manner::read(&vm.host, id);
            let name = a.get(1).cloned().unwrap_or_default();
            vm.add_voice(&name, manner, place(a, 2))
        } else {
            vm.profile_voice(id, place(a, 1))
        };
        handle(made)
    }),
    ("", "alxStop", |vm, a| {
        vm.host.sounds.voices.remove(&to_int(&a[0]));
        ().into()
    }),
    ("", "alxStopAll", |vm, _| {
        vm.host.sounds.voices.clear();
        vm.host.sounds.parts.clear();
        ().into()
    }),
    // Milliseconds of a file, or of a profile.
    ("", "alxGetWaveLen", |vm, a| {
        let name = match vm.host.find(&a[0]) {
            Some(profile) if !a[0].contains('.') => vm.host.text(profile, "filename"),
            _ => a[0].clone(),
        };
        vm.clip(&name).map_or(0, |clip| clip.length).into()
    }),
    ("", "alxSourcef", |vm, a| {
        let voice = vm.host.sounds.voices.get_mut(&to_int(&a[0]));
        if let Some(voice) = voice.filter(|_| a[1].to_ascii_uppercase().starts_with("AL_GAIN")) {
            voice.manner.volume = (to_float(&a[2]) as f32).clamp(0., 1.);
        }
        ().into()
    }),
    ("", "alxListenerf", |vm, a| {
        if a[0].to_ascii_uppercase().starts_with("AL_GAIN") {
            vm.host.sounds.master = (to_float(&a[1]) as f32).clamp(0., 1.);
        }
        ().into()
    }),
    ("", "alxGetListenerf", |vm, a| {
        let gain = a[0].to_ascii_uppercase().starts_with("AL_GAIN");
        f64::from(if gain { vm.host.sounds.master } else { 0. }).into()
    }),
    ("", "alxSetChannelVolume", |vm, a| {
        if let Some(i) = channel(&a[0]) {
            vm.host.sounds.volumes[i] = (to_float(&a[1]) as f32).clamp(0., 1.);
        }
        ().into()
    }),
    ("", "alxGetChannelVolume", |vm, a| {
        let volume = channel(&a[0]).map_or(0., |i| vm.host.sounds.volumes[i]);
        f64::from(volume).into()
    }),
    ("", "alxPlayMusic", |vm, a| {
        // Scripts give the path from the game's folder.
        let path = a[0].replace('\\', "/").to_ascii_lowercase();
        let path = path.split_once('/').map_or(&*path, |(_, rest)| rest);
        let sounds = &mut vm.host.sounds;
        sounds.tracks += 1;
        sounds.music = Some((path.into(), sounds.tracks));
        ().into()
    }),
    ("", "alxStopMusic", |vm, _| {
        if vm.host.sounds.music.take().is_some() {
            vm.call("finishedMusicStream", &["true".into()]);
        }
        ().into()
    }),
    // The Mac chooses the device, and there is only one way to mix.
    ("", "audioDetect", |_, _| ().into()),
    ("", "audioSetDriver", |_, _| true.into()),
    ("", "alxGetContexti", |_, _| 0u32.into()),
    ("", "alxGetContextstr", |_, _| "".into()),
    ("", "alxContexti", |_, _| ().into()),
    ("", "alxIsEnabled", |_, _| true.into()),
    ("", "alxEnableEnvironmental", |_, _| ().into()),
    ("", "alxDisableOuterFalloffs", |_, _| ().into()),
    ("", "alxSetInnerFalloffScale", |_, _| ().into()),
    ("", "alxEnableForceFeedback", |_, _| ().into()),
    ("", "alxSetCaptureGainScale", |_, _| ().into()),
    ("", "alxCaptureInit", |_, _| false.into()),
    ("ShapeBase", "playAudio", |vm, a| {
        let profile = vm.host.find(&a[2]);
        if profile.is_some() {
            let slot = to_int(&a[1]) as usize;
            if let Some(sound) = vm.host.shape(this(a)).sounds.get_mut(slot) {
                *sound = (profile, sound.1 + 1);
            }
            vm.set_sound(this(a), Part::Slot(slot), profile);
        }
        profile.is_some().into()
    }),
    ("ShapeBase", "stopAudio", |vm, a| {
        let slot = to_int(&a[1]) as usize;
        if let Some(sound) = vm.host.shape(this(a)).sounds.get_mut(slot) {
            *sound = (None, sound.1 + 1);
        }
        let key = (this(a), Part::Slot(slot));
        let playing = vm.host.sounds.parts.contains_key(&key);
        if let Some(handle) = vm.host.sounds.parts.remove(&key) {
            vm.host.sounds.voices.remove(&handle);
        }
        playing.into()
    }),
    ("", "addMaterialMapping", |vm, a| {
        vm.map_surface(a);
        true.into()
    }),
];
