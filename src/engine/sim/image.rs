//! What a shape carries: weapons, packs and flags. Each image runs the state
//! machine from its datablock, which decides when a weapon may fire. Firing
//! itself is up to the scripts.
mod motion;

use super::{
    lock::Aim,
    methods::{add_rows, this, truth, Row},
    sound::Part,
    space::forward,
    Sim,
};
use crate::engine::{
    matrix::{self, Transform, Vector},
    model::Model,
    vm::{
        number::{to_float, to_int},
        Level, Objects, Value, Vm,
    },
};
use motion::{Motion, Moves};
use std::rc::Rc;

const SLOTS: usize = 8;
const STATES: usize = 31;
/// As in the original, images advance by this many seconds in a tick of 32 ms.
const STEP: f32 = 1. / 32.;
/// Changes of state at one moment. Only a faulty image needs more.
const MOST_CHANGES: usize = 64;
/// How far a shape must be under water for its weapon to be wet.
const WET_COVERAGE: f32 = 0.4;
/// How far ahead a player's weapon aims, and the least distance it aims at.
const AIM: f32 = 500.;
const AIM_NEAR: f32 = 6.;

/// Changes of state between a ready weapon and its shot.
const READY_DEPTH: u32 = 5;

/// Conditions that move an image to another state, in the order they are
/// looked at, with the names for "no" and "yes".
const LOADED: usize = 0;
const AMMO: usize = 1;
const TARGET: usize = 2;
const WET: usize = 3;
const TRIGGER: usize = 4;
const CONDITIONS: [[&str; 2]; 5] = [
    ["notloaded", "loaded"],
    ["noammo", "ammo"],
    ["notarget", "target"],
    ["notwet", "wet"],
    ["triggerup", "triggerdown"],
];

struct State {
    name: Rc<str>,
    /// Where to go for each condition, when it is false and when it is true.
    next: [[Option<usize>; 2]; CONDITIONS.len()],
    after: Option<usize>,
    /// Seconds until `after`.
    time: f32,
    /// Stay for the whole time.
    waits: bool,
    fires: bool,
    /// Counts as loaded when someone asks whether the image is ready.
    ready_unloaded: bool,
    can_change: bool,
    /// Energy a second.
    drain: f32,
    loads: Option<bool>,
    spin: Rc<str>,
    script: Rc<str>,
    sound: Option<u32>,
    emitter: Option<u32>,
    /// Seconds that the emitter works.
    emits: f32,
    ejects: bool,
    moves: Moves,
}
struct Kind {
    data: u32,
    states: Vec<State>,
    uses_energy: bool,
    /// Takes its energy from the turret's own store.
    uses_capacitor: bool,
    min_energy: f32,
    shape: Option<Rc<Model>>,
    /// Gives light, at least now and then.
    lit: bool,
}
pub(super) struct Image {
    model: Rc<Kind>,
    state: usize,
    delay: f32,
    /// Game time when the state began.
    since: u32,
    /// Game time of the last shot.
    fired: Option<u32>,
    flags: [bool; CONDITIONS.len()],
    skin: u32,
    /// What to change to as soon as the current state allows it.
    pending: Option<Pending>,
    /// Shots so far, as a server counts them.
    fire_count: u32,
    motion: Motion,
}
#[derive(Clone, Copy)]
struct Pending {
    data: u32,
    loaded: bool,
    skin: u32,
}
impl Image {
    /// The number of the tag that names its skin.
    pub(super) fn skin(&self) -> u32 {
        self.skin
    }
    pub(super) fn is_firing(&self) -> bool {
        self.state().fires
    }
    fn state(&self) -> &State {
        &self.model.states[self.state]
    }
    fn way_out(&self) -> Option<usize> {
        let ways = self.state().next.iter().zip(self.flags);
        ways.filter_map(|(next, flag)| next[usize::from(flag)])
            .next()
    }
}
/// An image as a server describes it.
#[derive(Clone, Default)]
pub(super) struct Seen {
    pub data: Option<u32>,
    pub skin: Option<Rc<str>>,
    /// Trigger, loaded, ammo, wet and target.
    pub flags: Vec<bool>,
    /// Goes up with each shot.
    pub fire_count: u32,
}
/// An image as it is drawn.
pub(super) struct Carried {
    pub file: Rc<str>,
    pub place: Transform,
    /// A tag.
    pub skin: Rc<str>,
    pub running: Vec<(usize, f32)>,
    /// Reflects what is around it.
    pub shines: bool,
}
pub(super) type Images = [Option<Image>; SLOTS];

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}

impl Sim {
    fn images(&self, id: u32) -> impl Iterator<Item = (usize, &Image)> {
        let images = self.shapes.get(&id).into_iter().flat_map(|s| &s.images);
        images
            .enumerate()
            .filter_map(|(i, image)| Some((i, image.as_ref()?)))
    }
    fn image(&mut self, id: u32, slot: usize) -> Option<&mut Image> {
        self.shapes.get_mut(&id)?.images.get_mut(slot)?.as_mut()
    }
    /// The image in a slot as clients see it.
    pub(super) fn seen(&self, id: u32, slot: usize) -> Option<(&Image, Seen)> {
        let image = self.images(id).find(|(i, _)| *i == slot)?.1;
        let order = [TRIGGER, LOADED, AMMO, WET, TARGET];
        let seen = Seen {
            data: Some(image.model.data),
            skin: None,
            flags: order.map(|i| image.flags[i]).to_vec(),
            fire_count: image.fire_count,
        };
        Some((image, seen))
    }
    /// Images that may give light, and the milliseconds since they fired.
    pub(super) fn lit_images(&self, id: u32) -> Vec<(u32, Option<f32>)> {
        let lit = self.images(id).filter(|(_, image)| image.model.lit);
        let lit = lit.filter(|(_, image)| self.get(image.model.data).is_some());
        lit.map(|(_, image)| {
            let fired = image.fired.map(|then| (self.time - then) as f32);
            (image.model.data, fired)
        })
        .collect()
    }
    /// The datablock of the image in a slot.
    pub(super) fn mounted(&self, id: u32, slot: usize) -> Option<u32> {
        let image = self.images(id).find(|(i, _)| *i == slot)?.1;
        Some(image.model.data).filter(|data| self.get(*data).is_some())
    }
    /// Whether pulling the trigger would lead to a shot before long.
    pub(super) fn is_image_ready(&self, id: u32, slot: usize) -> bool {
        fn fires(image: &Image, state: usize, depth: u32) -> bool {
            let state = &image.model.states[state];
            if state.fires || depth == 0 {
                return state.fires;
            }
            let mut flags = image.flags;
            flags[TRIGGER] = true;
            flags[LOADED] |= state.ready_unloaded;
            let ways = state.next.iter().zip(flags);
            let mut ways = ways.map(|(next, flag)| next[usize::from(flag)]);
            // Conditions come before the time running out.
            ways.find_map(|way| way)
                .or(state.after)
                .is_some_and(|next| fires(image, next, depth - 1))
        }
        let mut images = self.images(id);
        images.any(|(i, image)| i == slot && fires(image, image.state, READY_DEPTH))
    }
    /// The weight of a shape and all it carries.
    pub(super) fn mass(&self, id: u32) -> f32 {
        let own = self.reference(id, "dataBlock").map(|d| (0, d));
        let carried = self.images(id).map(|(i, image)| (i, image.model.data));
        let all = own.into_iter().chain(carried);
        all.filter(|(_, data)| self.get(*data).is_some())
            .map(|(_, data)| self.number(data, "mass"))
            .sum()
    }
}

impl Vm<Sim> {
    fn image_kind(&mut self, data: u32) -> Kind {
        let text = |vm: &Self, name: &str, i: usize| vm.host.text_at(data, name, &i.to_string());
        let names: Vec<_> = (0..STATES).map(|i| text(self, "statename", i)).collect();
        let shape = self.model(&self.host.text(data, "shapeFile"));
        let mut unknown = Vec::new();
        let mut states = Vec::new();
        for (i, name) in names.iter().enumerate() {
            let number = |name| to_float(&text(self, name, i)) as f32;
            let is_on = |name| truth(&text(self, name, i));
            let mut way = |condition: &str| {
                let wanted = text(self, &format!("statetransitionon{condition}"), i);
                if wanted.is_empty() {
                    return None;
                }
                let found = names.iter().position(|n| n.eq_ignore_ascii_case(&wanted));
                if found.is_none() {
                    unknown.push(wanted);
                }
                Some(found.unwrap_or(0))
            };
            states.push(State {
                name: name.clone(),
                next: CONDITIONS.map(|names| names.map(&mut way)),
                after: way("timeout"),
                time: number("statetimeoutvalue"),
                waits: is_on("statewaitfortimeout"),
                fires: is_on("statefire"),
                ready_unloaded: is_on("stateignoreloadedforready"),
                can_change: is_on("stateallowimagechange"),
                drain: number("stateenergydrain"),
                loads: match &*text(self, "stateloadedflag", i) {
                    "Loaded" => Some(true),
                    "Empty" => Some(false),
                    _ => None,
                },
                spin: text(self, "statespinthread", i),
                script: text(self, "statescript", i),
                sound: self.host.find(&text(self, "statesound", i)),
                emitter: self.host.find(&text(self, "stateemitter", i)),
                emits: number("stateemittertime"),
                ejects: is_on("stateejectshell"),
                moves: Moves::new(
                    shape.as_ref(),
                    &text(self, "statesequence", i),
                    is_on("statesequencerandomflash"),
                    !is_on("statedirection"),
                ),
            });
        }
        for state in unknown {
            let name = self.host.objects[&data].name.clone();
            let text = format!(
                "ShapeBaseImageData:: Could not resolve state \"{state}\" for image \"{name}\""
            );
            self.print(Level::Error, text);
        }
        Kind {
            data,
            states,
            uses_energy: self.host.is_on(data, "usesEnergy"),
            uses_capacitor: self.host.is_on(data, "useCapacitor"),
            min_energy: self.host.number(data, "minEnergy"),
            shape,
            lit: &*self.host.text(data, "lightType") != "NoLight",
        }
    }
    /// Call `image.name(object, slot)`.
    fn notify_image(&mut self, id: u32, slot: usize, name: &str) {
        if self.host.mirrored {
            return;
        }
        if let Some(data) = self.host.image(id, slot).map(|i| i.model.data) {
            let args = [id.to_string().into(), slot.to_string().into()];
            self.notify(data, name, &args);
        }
    }

    fn mount_image(&mut self, id: u32, slot: usize, wanted: Pending) {
        if self.host.get(wanted.data).is_none() {
            return;
        }
        if let Some(image) = self.host.image(id, slot) {
            if image.model.data == wanted.data {
                (image.pending, image.skin) = (None, wanted.skin);
                return;
            }
            if !image.state().can_change {
                image.pending = Some(wanted);
                return;
            }
            self.notify_image(id, slot, "onUnmount");
        }
        let model = Rc::new(self.image_kind(wanted.data));
        if self.host.get(id).is_none() {
            return;
        }
        let mut flags = [false; CONDITIONS.len()];
        flags[LOADED] = wanted.loaded;
        self.host.shape(id).images[slot] = Some(Image {
            motion: Motion::new(model.shape.clone()),
            model,
            state: 0,
            delay: 0.,
            since: 0,
            fired: None,
            flags,
            skin: wanted.skin,
            pending: None,
            fire_count: 0,
        });
        self.name_barrel(id, slot, &self.host.objects[&wanted.data].name.clone());
        self.enter(id, slot, 0, true);
        self.notify_image(id, slot, "onMount");
    }
    fn unmount_image(&mut self, id: u32, slot: usize) -> bool {
        if self.host.image(id, slot).is_none() {
            return false;
        }
        self.notify_image(id, slot, "onUnmount");
        if self.host.get(id).is_some() {
            self.host.shape(id).images[slot] = None;
            self.set_sound(id, Part::Image(slot), None);
            self.name_barrel(id, slot, "");
        }
        true
    }
    /// Scripts read from this field which barrel a turret has.
    fn name_barrel(&mut self, id: u32, slot: usize, barrel: &str) {
        if slot == 0 && self.host.is_a(id, "Turret") {
            self.host.set(id, "initialBarrel", barrel);
        }
    }

    /// Change to a state, and on to the next one while nothing keeps the image
    /// there.
    fn enter(&mut self, id: u32, slot: usize, mut to: usize, mut fresh: bool) {
        // Only for looks, so the game's own dice stay as they are.
        let random = (self.host.time.wrapping_mul(2_654_435_761) >> 16) as f32 / 65_536.;
        for _ in 0..MOST_CHANGES {
            let Some(image) = self.host.image(id, slot) else {
                return;
            };
            let model = image.model.clone();
            let state = &model.states[to];
            if !fresh && to == image.state {
                image.delay = state.time;
                image.motion.enter(state, true, random);
                self.run_state(id, slot, state);
                return;
            }
            fresh = false;
            let (left, before) = (image.delay, &model.states[image.state].spin);
            image.state = to;
            if let Some(next) = image.pending.filter(|_| state.can_change) {
                image.pending = None;
                return self.mount_image(id, slot, next);
            }
            if let Some(next) = image.way_out() {
                to = next;
                continue;
            }
            image.delay = state.time;
            if let Some(loaded) = state.loads {
                image.flags[LOADED] = loaded;
            }
            // Turning a barrel round halfway takes only as long as it spun.
            let turned = matches!(
                (&**before, &*state.spin),
                ("SpinUp", "SpinDown") | ("SpinDown", "SpinUp")
            );
            if turned && state.time > 0. {
                image.delay *= 1. - left / state.time;
            }
            image.motion.enter(state, false, random);
            self.run_state(id, slot, state);
            // The script may have taken the image away.
            let image = self.host.image(id, slot);
            let done = image.is_some_and(|i| Rc::ptr_eq(&i.model, &model) && i.delay == 0.);
            match state.after.filter(|_| done) {
                Some(next) => to = next,
                None => return,
            }
        }
        if self.host.mirrored {
            // Scripts would let go of the trigger of an empty pack.
            return;
        }
        let data = self.host.image(id, slot).map(|i| i.model.data);
        let name = data.and_then(|data| Some(self.host.get(data)?.name.clone()));
        let text = format!("The states of {} never settle.", name.unwrap_or_default());
        self.print(Level::Error, text);
    }
    fn run_state(&mut self, id: u32, slot: usize, state: &State) {
        let now = self.host.time;
        if let Some(image) = self.host.image(id, slot) {
            image.since = now;
            if state.fires {
                image.fired = Some(now);
            }
        }
        if state.fires && !self.host.mirrored {
            if let Some(image) = self.host.image(id, slot) {
                image.fire_count += 1;
            }
        }
        if state.ejects {
            self.eject(id, slot);
        }
        // A sound that goes on is not started again by the same state.
        let lasts = state
            .sound
            .and_then(|id| self.host.reference(id, "description"));
        if lasts.is_some_and(|id| self.host.is_on(id, "isLooping")) {
            self.keep_sound(id, Part::Image(slot), state.sound);
        } else {
            self.set_sound(id, Part::Image(slot), state.sound);
        }
        if !state.script.is_empty() {
            self.notify_image(id, slot, &state.script);
        }
    }

    pub(super) fn receive_image(&mut self, id: u32, slot: usize, seen: Seen, new: bool) {
        if slot >= SLOTS {
            return;
        }
        let Some(data) = seen.data.filter(|id| self.host.get(*id).is_some()) else {
            self.unmount_image(id, slot);
            return;
        };
        let skin = seen.skin.map_or(0, |skin| to_int(&self.add_tag(&skin)));
        let old = self.host.image(id, slot).map(|image| image.model.data);
        if old != Some(data) {
            let model = Rc::new(self.image_kind(data));
            self.host.shape(id).images[slot] = Some(Image {
                motion: Motion::new(model.shape.clone()),
                model,
                state: 0,
                delay: 0.,
                since: 0,
                fired: None,
                flags: [false; CONDITIONS.len()],
                skin,
                pending: None,
                fire_count: seen.fire_count,
            });
        }
        let Some(image) = self.host.image(id, slot) else {
            return;
        };
        image.skin = skin;
        if let [trigger, loaded, ammo, wet, target] = seen.flags[..] {
            image.flags[TRIGGER] = trigger;
            image.flags[LOADED] = loaded;
            image.flags[AMMO] = ammo;
            image.flags[TARGET] = target;
            image.flags[WET] = wet;
        }
        let fired = std::mem::replace(&mut image.fire_count, seen.fire_count) != seen.fire_count;
        let fires = image.model.states.iter().position(|state| state.fires);
        let state = image.state;
        if old != Some(data) {
            self.enter(id, slot, 0, true);
        } else if let Some(fires) = fires.filter(|fires| fired && !new && *fires != state) {
            // It shot, whatever our own copy was doing.
            self.enter(id, slot, fires, true);
        }
    }

    /// The weapon notices when it is under water.
    pub(super) fn wet_images(&mut self, id: u32) {
        if self.host.image(id, 0).is_some() {
            let [_, _, height] = self.object_box(id)[1];
            let liquid = self.host.liquid(self.host.position(id), height);
            let wet = liquid.is_some_and(|l| l.medium.coverage > WET_COVERAGE);
            if let Some(image) = self.host.image(id, 0) {
                image.flags[WET] = wet;
            }
        }
    }
    /// Search for a target if the weapon is a seeker and someone holds it.
    pub(super) fn seek_images(&mut self, id: u32, held: bool) {
        let Some(image) = self.host.image(id, 0) else {
            return;
        };
        let (data, wet) = (image.model.data, image.flags[WET]);
        let seeks = self.host.get(data).is_some() && self.host.is_on(data, "isSeeker");
        self.tick_lock(id, (seeks && held && !wet).then_some(data));
        let locked = self.host.shape(id).lock.aim != Aim::None;
        if let Some(image) = self.host.image(id, 0).filter(|_| seeks) {
            image.flags[TARGET] = locked;
        }
    }
    /// One tick of everything a shape carries.
    pub(super) fn tick_images(&mut self, id: u32) {
        for slot in 0..SLOTS {
            self.update_image(id, slot, STEP);
        }
    }
    fn update_image(&mut self, id: u32, slot: usize, seconds: f32) {
        let Some(image) = self.host.image(id, slot) else {
            return;
        };
        image.delay -= seconds;
        let model = image.model.clone();
        let state = &model.states[image.state];
        image.motion.advance(state, image.delay, seconds);
        if model.uses_energy {
            let energy = (self.host.energy(id) - state.drain * seconds).max(0.);
            self.host.set_energy(id, energy);
            let store = self.host.capacitor(id).filter(|_| model.uses_capacitor);
            let enough = store.map_or(energy > model.min_energy, |n| n >= model.min_energy);
            if let Some(image) = self.host.image(id, slot) {
                image.flags[AMMO] = enough;
            }
        }
        let Some(image) = self.host.image(id, slot) else {
            return;
        };
        let over = image.delay <= 0.;
        let next = image.way_out().filter(|_| over || !state.waits);
        if let Some(next) = next.or(state.after.filter(|_| over)) {
            self.enter(id, slot, next, false);
        }
    }
    pub(super) fn load_image(&mut self, id: u32, slot: usize, loaded: bool) {
        if let Some(image) = self.host.image(id, slot) {
            image.flags[LOADED] = loaded;
        }
    }
    pub(super) fn pull_trigger(&mut self, id: u32, slot: usize, down: bool) {
        let Some(image) = self.host.image(id, slot) else {
            return;
        };
        if std::mem::replace(&mut image.flags[TRIGGER], down) != down {
            self.update_image(id, slot, 0.);
        }
    }

    /// A spent shell flies out.
    fn eject(&mut self, id: u32, slot: usize) {
        let Some(data) = self.host.mounted(id, slot) else {
            return;
        };
        let Some(casing) = self.host.reference(data, "casing") else {
            return;
        };
        let Some(place) = self.image_node(id, slot, &["ejectPoint"]) else {
            return;
        };
        let way = matrix::apply(place.rotation, self.host.floats(data, "shellExitDir"));
        let speed = self.host.number(data, "shellVelocity");
        let moving = super::space::array(self.host.shape(id).body.velocity);
        let velocity = matrix::add(way.map(|n| n * speed), moving);
        self.show(casing, place, way, velocity);
    }
    /// Slots and emitters of images that throw out particles now.
    pub(super) fn image_emitters(&self, id: u32) -> Vec<(usize, u32)> {
        let now = self.host.time;
        let active = self.host.images(id).filter_map(|(slot, image)| {
            let state = image.state();
            let time = (now - image.since) as f32 / 1000.;
            Some((slot, state.emitter.filter(|_| time < state.emits)?))
        });
        active.collect()
    }
    /// Everything that shows on a shape.
    pub(super) fn carried(&mut self, id: u32) -> Vec<Carried> {
        let images = self.host.images(id);
        let images: Vec<_> = images
            .map(|(i, m)| (i, m.model.data, m.skin, m.motion.running()))
            .collect();
        let shown = images
            .into_iter()
            .filter_map(|(slot, data, skin, running)| {
                self.host.get(data)?;
                Some(Carried {
                    file: self.host.text(data, "shapeFile"),
                    // Without a name this is where the shape itself goes.
                    place: self.image_node(id, slot, &[])?,
                    skin: format!("\u{1}{skin}").into(),
                    running,
                    shines: self.host.is_on(data, "emap"),
                })
            });
        shown.collect()
    }
    /// Where a named node of a carried shape is.
    fn image_node(&mut self, id: u32, slot: usize, nodes: &[&str]) -> Option<Transform> {
        let data = self.host.image(id, slot)?.model.data;
        self.host.get(data)?;
        let mount = to_int(&self.host.text(data, "mountPoint"));
        let held = self.slot(id, mount);
        let file = self.host.text(data, "shapeFile");
        let shape = self.model(&file);
        let find = |name: &str| {
            let shape = shape.as_ref()?;
            Some(shape.pose(&[]).nodes[shape.find_node(name)?])
        };
        let [x, y, z, degrees] = self.host.floats(data, "rotation");
        let offset = Transform {
            position: self.host.floats(data, "offset"),
            rotation: matrix::rotation([x, y, z], degrees.to_radians()),
        };
        let grip = find("mountPoint").map_or(offset, |grip| offset.then(grip.inverse()));
        let place = held.then(grip);
        let node = nodes.iter().find_map(|name| find(name));
        Some(node.map_or(place, |node| place.then(node)))
    }
    pub(super) fn muzzle(&mut self, id: u32, slot: usize) -> Transform {
        let place = self.host.transform(id);
        let Some(mut muzzle) = self.image_node(id, slot, &["muzzlePoint"]) else {
            return place;
        };
        if self.host.is_a(id, "Player") {
            // A weapon that sticks through a wall fires from the wall.
            if self.host.is_alive(id) {
                let hand = self.slot(id, slot as u32).position;
                let end = self.image_node(id, slot, &["retractionPoint", "muzzlePoint"]);
                let end = end.map_or(muzzle.position, |end| end.position);
                let ship = self.host.ship(id);
                if let Some(hit) = self.cast(hand, end, u32::MAX, &ship) {
                    muzzle.position = hit.point;
                }
            }
            muzzle.rotation = self.eye(id).rotation;
        }
        muzzle
    }
    /// A player's weapon points at whatever is in the middle of the view.
    pub(super) fn muzzle_vector(&mut self, id: u32, slot: usize) -> Vector {
        let muzzle = self.muzzle(id, slot);
        let client = self.host.controller(id);
        let person = client.is_some_and(|client| !self.host.is_a(client, "AIConnection"));
        let first = self.global("firstPerson");
        let first = first.is_empty() || truth(&first);
        let aimed = if person && first {
            self.aim(id, muzzle.position)
        } else {
            None
        };
        let along = aimed.or_else(|| self.host.barrel(id));
        along.unwrap_or_else(|| forward(muzzle.rotation))
    }
    fn aim(&mut self, id: u32, from: Vector) -> Option<Vector> {
        let eye = self.eye(id);
        let ahead = forward(eye.rotation);
        let along = |far: f32| std::array::from_fn(|i| eye.position[i] + ahead[i] * far);
        let mut point = along(AIM);
        let ship = self.host.ship(id);
        if let Some(hit) = self.cast(eye.position, point, u32::MAX, &ship) {
            let far = length(between(eye.position, hit.point));
            point = if (0.2..AIM_NEAR).contains(&far) {
                along(AIM_NEAR)
            } else {
                hit.point
            };
        }
        let way = between(from, point);
        let far = length(way);
        (far > 0.2).then(|| way.map(|n| n / far))
    }
}

fn between(a: Vector, b: Vector) -> Vector {
    std::array::from_fn(|i| b[i] - a[i])
}
fn length(v: Vector) -> f32 {
    v.iter().map(|n| n * n).sum::<f32>().sqrt()
}

fn slot(a: &[Rc<str>]) -> usize {
    to_int(&a[1]) as usize
}
/// A yes or no question about the image in a slot.
fn look(vm: &mut Vm<Sim>, a: &[Rc<str>], what: fn(&Image) -> bool) -> Value {
    let image = vm.host.image(this(a), slot(a));
    image.is_some_and(|image| what(image)).into()
}
fn flag(vm: &mut Vm<Sim>, a: &[Rc<str>], which: usize) -> Value {
    let on = truth(&a[2]);
    if let Some(image) = vm.host.image(this(a), slot(a)) {
        // Energy decides by itself whether a weapon has ammunition.
        if which != AMMO || !image.model.uses_energy {
            image.flags[which] = on;
        }
    }
    on.into()
}
fn find_image(vm: &Vm<Sim>, text: &str) -> Option<u32> {
    let found = vm.host.find(text);
    found.filter(|id| vm.host.is_a(*id, "ShapeBaseImageData"))
}

const CALLS: &[Row] = &[
    // Image, slot, whether it is loaded and a tag for the skin. The original
    // never reports success.
    ("ShapeBase", "mountImage", |vm, a| {
        let slot = to_int(&a[2]) as usize;
        if let Some(data) = find_image(vm, &a[1]).filter(|_| slot < SLOTS) {
            let skin = a.get(4).and_then(|tag| tag.strip_prefix('\u{1}'));
            let wanted = Pending {
                data,
                loaded: a.get(3).is_none_or(|text| truth(text)),
                skin: skin.map_or(0, to_int),
            };
            vm.mount_image(this(a), slot, wanted);
        }
        false.into()
    }),
    ("ShapeBase", "unmountImage", |vm, a| {
        vm.unmount_image(this(a), slot(a)).into()
    }),
    ("ShapeBase", "getMountedImage", |vm, a| {
        let image = vm.host.image(this(a), slot(a));
        image.map_or(0, |image| image.model.data).into()
    }),
    ("ShapeBase", "getPendingImage", |vm, a| {
        let image = vm.host.image(this(a), slot(a));
        let next = image.and_then(|image| image.pending);
        next.map_or(0, |next| next.data).into()
    }),
    ("ShapeBase", "getMountSlot", |vm, a| {
        let data = find_image(vm, &a[1]);
        let mut images = vm.host.images(this(a));
        let found = images.find(|(_, image)| Some(image.model.data) == data);
        found.map_or(-1, |(slot, _)| slot as i32).into()
    }),
    ("ShapeBase", "isImageMounted", |vm, a| {
        let data = find_image(vm, &a[1]);
        let mut images = vm.host.images(this(a));
        images
            .any(|(_, image)| Some(image.model.data) == data)
            .into()
    }),
    ("ShapeBase", "isImageFiring", |vm, a| {
        look(vm, a, |image| image.state().fires)
    }),
    ("ShapeBase", "getImageState", |vm, a| {
        let image = vm.host.image(this(a), slot(a));
        let name = image.map(|image| image.state().name.clone());
        name.unwrap_or_else(|| "Error".into()).into()
    }),
    ("ShapeBase", "getImageSkinTag", |vm, a| {
        let image = vm.host.image(this(a), slot(a));
        image.map_or(Value::from(-1), |image| image.skin.into())
    }),
    ("ShapeBase", "getImageAmmo", |vm, a| {
        look(vm, a, |image| image.flags[AMMO])
    }),
    ("ShapeBase", "setImageAmmo", |vm, a| flag(vm, a, AMMO)),
    ("ShapeBase", "getImageLoaded", |vm, a| {
        look(vm, a, |image| image.flags[LOADED])
    }),
    ("ShapeBase", "setImageLoaded", |vm, a| flag(vm, a, LOADED)),
    ("ShapeBase", "getImageTarget", |vm, a| {
        look(vm, a, |image| image.flags[TARGET])
    }),
    ("ShapeBase", "setImageTarget", |vm, a| flag(vm, a, TARGET)),
    ("ShapeBase", "getImageTrigger", |vm, a| {
        look(vm, a, |image| image.flags[TRIGGER])
    }),
    ("ShapeBase", "setImageTrigger", |vm, a| {
        vm.pull_trigger(this(a), slot(a), truth(&a[2]));
        look(vm, a, |image| image.flags[TRIGGER])
    }),
    ("ShapeBase", "getMuzzlePoint", |vm, a| {
        let muzzle = vm.muzzle(this(a), slot(a));
        matrix::print(&muzzle.position).into()
    }),
    ("ShapeBase", "getMuzzleVector", |vm, a| {
        matrix::print(&vm.muzzle_vector(this(a), slot(a))).into()
    }),
];
