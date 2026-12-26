//! What every shape in the world has: damage, energy, repair and a view.
//! The rules come from the original's `ShapeBase`. What a loss of health means
//! is decided by the scripts.
use super::{
    animation::Animation,
    camera::Orbit,
    image::Images,
    input::Move,
    item::Item,
    lock::Lock,
    methods::{add_rows, this, truth, Row},
    space::forward,
    Sim,
};
use crate::{
    collision::V,
    engine::{
        matrix::{self, Transform, Vector},
        vm::{
            number::{to_float, to_int},
            Value, Vm,
        },
    },
    movement::Body,
};
use std::rc::Rc;

/// How much the red and white flashes fade in one tick.
const FLASH_FADE: f32 = 0.007;
const TRIGGERS: usize = 6;
/// How much of a cloaked shape still shows.
const CLOAKED: f32 = 0.1;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Health {
    #[default]
    Enabled,
    Disabled,
    Destroyed,
}
impl Health {
    fn name(self) -> &'static str {
        match self {
            Self::Enabled => "Enabled",
            Self::Disabled => "Disabled",
            Self::Destroyed => "Destroyed",
        }
    }
}

/// What shows when a shield takes a hit.
#[derive(Clone, Copy, Default)]
pub(super) struct Shield {
    /// Counts up, so that each is drawn once.
    pub hits: u32,
    pub normal: Vector,
    pub power: f32,
}
impl Shield {
    pub fn hit(&mut self, normal: Vector, power: f32) {
        *self = Self {
            hits: self.hits + 1,
            normal,
            power,
        };
    }
}
#[derive(Default)]
pub(super) struct Shape {
    pub damage: f32,
    pub health: Health,
    /// Damage removed in each tick.
    repair_rate: f32,
    /// Repair that a kit still has to give.
    repair_reserve: f32,
    pub energy: f32,
    pub recharge: f32,
    damage_flash: f32,
    white_out: f32,
    /// From 0 to 1. Seekers follow what is warm.
    pub heat: f32,
    pub lock: Lock,
    hidden: bool,
    pub cloaked: bool,
    /// Hidden from ordinary sensors.
    pub passive_jammed: bool,
    pub powered: bool,
    /// It broke into pieces.
    pub blown: bool,
    /// What scripts let it play in each slot, and how often that changed.
    pub sounds: [(Option<u32>, u32); 4],
    /// What its player did last.
    pub step: Move,
    triggers: [bool; TRIGGERS],
    pub body: Body,
    /// Looking down is positive.
    pub pitch: f32,
    /// How far a player's head is turned to the right.
    pub head: f32,
    /// What a player steers instead of itself.
    pub control: Option<u32>,
    pub yaw: f32,
    pub jump_held: bool,
    pub move_disabled: bool,
    pub orbit: Option<Orbit>,
    pub item: Item,
    pub images: Images,
    pub animation: Animation,
    /// What it sits on and at which node.
    pub mount: Option<(u32, u32)>,
    pub riders: Vec<u32>,
    /// What was touched lately, and until when it counts as the same touch.
    pub contacts: Vec<(u32, u32)>,
    /// The kind of liquid around it.
    pub liquid: Option<usize>,
    /// Beyond the edge of the mission.
    pub outside: bool,
    pub shield: Shield,
}

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, DAMAGE);
    add_rows(vm, ENERGY);
    add_rows(vm, STATE);
}

impl Sim {
    pub(super) fn shape(&mut self, id: u32) -> &mut Shape {
        self.shapes.entry(id).or_default()
    }
    /// From 0, unharmed, to 1.
    pub(super) fn damage_share(&self, id: u32) -> f32 {
        let damage = self.shapes.get(&id).map_or(0., |shape| shape.damage);
        damage / self.data_number(id, "maxDamage").max(0.01)
    }
    pub(super) fn is_hidden(&self, id: u32) -> bool {
        self.shapes.get(&id).is_some_and(|shape| shape.hidden)
    }
    pub(super) fn is_alive(&self, id: u32) -> bool {
        let shape = self.shapes.get(&id);
        shape.is_none_or(|shape| shape.health == Health::Enabled)
    }
    pub(super) fn data_number(&self, id: u32, name: &str) -> f32 {
        let data = self.reference(id, "dataBlock");
        data.map_or(0., |data| self.number(data, name))
    }
    pub(super) fn data_is_on(&self, id: u32, name: &str) -> bool {
        let data = self.reference(id, "dataBlock");
        data.is_some_and(|data| self.is_on(data, name))
    }
    /// Whose energy a shape uses: its own, or that of what it sits on.
    fn source(&self, id: u32) -> Option<u32> {
        if self.data_is_on(id, "inheritEnergyFromMount") {
            return self.source(self.mount(id)?.0);
        }
        Some(id)
    }
    pub(super) fn energy(&self, id: u32) -> f32 {
        let shape = self.source(id).and_then(|id| self.shapes.get(&id));
        shape.map_or(0., |shape| shape.energy)
    }
    /// What a shape gets back in a tick.
    pub(super) fn refill(&mut self, id: u32) {
        let shape = self.shape(id);
        let energy = shape.energy + shape.recharge;
        self.set_energy(id, energy);
    }
    pub(super) fn set_energy(&mut self, id: u32, energy: f32) {
        let Some(id) = self.source(id).filter(|id| self.is_alive(*id)) else {
            return;
        };
        let most = self.data_number(id, "maxEnergy");
        self.shape(id).energy = energy.min(most).max(0.);
    }
}

impl Vm<Sim> {
    /// Call `name(datablock, object, args...)`. These scripts decide about the
    /// game, so they only run where the game does.
    pub(super) fn notify_data(&mut self, id: u32, name: &str, args: &[Rc<str>]) {
        if self.host.mirrored {
            return;
        }
        if let Some(data) = self.host.reference(id, "dataBlock") {
            let mut all: Vec<Rc<str>> = vec![id.to_string().into()];
            all.extend_from_slice(args);
            self.notify(data, name, &all);
        }
    }
    pub(super) fn set_damage(&mut self, id: u32, damage: f32) {
        let damage = damage.min(self.host.data_number(id, "maxDamage")).max(0.);
        if self.host.data_is_on(id, "isInvincible") || self.host.shape(id).damage == damage {
            return;
        }
        self.host.shape(id).damage = damage;
        self.damage_changed(id);
    }
    fn damage_changed(&mut self, id: u32) {
        // Players die by themselves. Scripts decide for everything else.
        if self.host.is_a(id, "Player") {
            let dead = self.host.shape(id).damage >= self.host.data_number(id, "maxDamage");
            let health = if dead {
                Health::Disabled
            } else {
                Health::Enabled
            };
            self.set_health(id, health);
        }
        if self.host.get(id).is_some() {
            self.notify_data(id, "onDamage", &[]);
        }
    }
    fn set_health(&mut self, id: u32, health: Health) {
        let old = self.host.shape(id).health;
        if old == health {
            return;
        }
        let call = match health {
            Health::Enabled => Some("onEnabled"),
            Health::Disabled => (old == Health::Enabled).then_some("onDisabled"),
            Health::Destroyed => {
                if old == Health::Enabled {
                    self.set_health(id, Health::Disabled);
                }
                Some("onDestroyed")
            }
        };
        if self.host.get(id).is_none() {
            return;
        }
        let shape = self.host.shape(id);
        shape.health = health;
        shape.blown = false;
        if health != Health::Enabled {
            (shape.repair_reserve, shape.energy) = (0., 0.);
        }
        // Bodies stay whole unless a script says otherwise.
        if health == Health::Destroyed && !self.host.is_a(id, "Player") {
            self.host.shape(id).blown = true;
            self.blow_up(id);
        }
        if let Some(call) = call {
            self.notify_data(id, call, &[old.name().into()]);
        }
    }

    /// One tick of what all shapes share.
    pub(super) fn tick_shape(&mut self, id: u32, input: Option<&Move>) {
        if self.host.shape(id).health == Health::Enabled
            && !self.host.data_is_on(id, "inheritEnergyFromMount")
        {
            let energy = self.host.shape(id).energy + self.host.shape(id).recharge;
            self.host.set_energy(id, energy);
        }
        if !self.host.data_is_on(id, "isInvincible") {
            self.repair(id);
        }
        self.tick_animation(id);
        if self.host.get(id).is_none() {
            return;
        }
        self.wet_images(id);
        self.seek_images(id, input.is_some());
        self.tick_images(id);
        let Some(input) = input else { return };
        for (i, &down) in input.triggers.iter().enumerate() {
            // A callback can delete the object.
            if self.host.get(id).is_none() {
                return;
            }
            if std::mem::replace(&mut self.host.shape(id).triggers[i], down) != down {
                let down = if down { "1" } else { "0" };
                self.notify_data(id, "onTrigger", &[i.to_string().into(), down.into()]);
            }
        }
        if self.host.get(id).is_some() {
            let shape = self.host.shape(id);
            shape.damage_flash = (shape.damage_flash - FLASH_FADE).max(0.);
            shape.white_out = (shape.white_out - FLASH_FADE).max(0.);
        }
    }
    fn repair(&mut self, id: u32) {
        let shape = self.host.shape(id);
        // Most shapes are undamaged most of the time.
        if shape.repair_rate == 0. && shape.repair_reserve == 0. {
            return;
        }
        let most = self.host.data_number(id, "maxDamage");
        let kit = self.host.data_number(id, "repairRate");
        let stays_wrecked = !self.host.data_is_on(id, "renderWhenDestroyed");
        let shape = self.host.shape(id);
        if stays_wrecked && shape.damage >= most {
            shape.repair_rate = 0.;
        }
        let old = shape.damage;
        shape.damage = (old - shape.repair_rate).min(most).max(0.);
        shape.repair_reserve = shape.repair_reserve.min(shape.damage);
        if shape.repair_reserve > 0. {
            let repaired = shape.repair_reserve.min(kit);
            shape.damage -= repaired;
            shape.repair_reserve -= repaired;
        }
        if shape.damage != old {
            self.damage_changed(id);
        }
    }

    /// Where a shape sees from.
    pub(super) fn eye(&mut self, id: u32) -> Transform {
        let mut place = self.host.transform(id);
        if let Some(eye) = self.node(id, "eye") {
            place.position = place.point(eye.position);
        }
        if let Some(way) = self.host.barrel(id) {
            // Someone who steers a turret looks along its barrel.
            let [x, y, z] = way;
            let turn = matrix::rotation([0., 0., 1.], x.atan2(y));
            let tilt = matrix::rotation([1., 0., 0.], -z.clamp(-1., 1.).asin());
            place.rotation = matrix::multiply(turn, tilt);
        }
        let shape = self.host.shape(id);
        let (pitch, head) = (shape.pitch, shape.head);
        if self.host.is_a(id, "Player") {
            let turn = matrix::rotation([0., 0., 1.], head);
            let tilt = matrix::rotation([1., 0., 0.], pitch);
            let look = matrix::multiply(turn, tilt);
            place.rotation = matrix::multiply(place.rotation, look);
        }
        place
    }
    /// Where something held at a mount point is.
    pub(super) fn slot(&mut self, id: u32, slot: u32) -> Transform {
        let node = self.node(id, &format!("mount{slot}"));
        let place = self.host.transform(id);
        node.map_or(place, |node| place.then(node))
    }
}

impl Shape {
    pub(super) fn set_flashes(&mut self, damage: f32, white: f32) {
        (self.damage_flash, self.white_out) = (damage, white);
    }
    pub(super) fn set_recharge(&mut self, rate: f32) {
        self.recharge = rate;
    }
    /// How red and how white the view is.
    pub(super) fn flashes(&self) -> [f32; 2] {
        [self.damage_flash, self.white_out]
    }
    /// How much of it shows, from 0 to 1.
    pub(super) fn opacity(&self) -> f32 {
        let cloak = if self.cloaked { CLOAKED } else { 1. };
        self.animation.opacity() * cloak
    }
}

fn number(value: f32) -> Value {
    f64::from(value).into()
}
fn share(part: f32, whole: f32) -> Value {
    number(if whole > 0. { part / whole } else { 0. })
}

const DAMAGE: &[Row] = &[
    ("ShapeBase", "setDamageLevel", |vm, a| {
        vm.set_damage(this(a), to_float(&a[1]) as f32);
        ().into()
    }),
    ("ShapeBase", "getDamageLevel", |vm, a| {
        number(vm.host.shape(this(a)).damage)
    }),
    ("ShapeBase", "getDamagePercent", |vm, a| {
        let most = vm.host.data_number(this(a), "maxDamage");
        share(vm.host.shape(this(a)).damage, most)
    }),
    ("ShapeBase", "applyDamage", |vm, a| {
        let amount = to_float(&a[1]) as f32;
        if amount > 0. {
            let damage = vm.host.shape(this(a)).damage;
            vm.set_damage(this(a), damage + amount);
        }
        ().into()
    }),
    ("ShapeBase", "applyRepair", |vm, a| {
        let amount = to_float(&a[1]) as f32;
        let shape = vm.host.shape(this(a));
        if amount > 0. {
            shape.repair_reserve = (shape.repair_reserve + amount).min(shape.damage);
        }
        ().into()
    }),
    ("ShapeBase", "setRepairRate", |vm, a| {
        vm.host.shape(this(a)).repair_rate = (to_float(&a[1]) as f32).max(0.);
        ().into()
    }),
    ("ShapeBase", "getRepairRate", |vm, a| {
        number(vm.host.shape(this(a)).repair_rate)
    }),
    ("ShapeBase", "setDamageState", |vm, a| {
        let states = [Health::Enabled, Health::Disabled, Health::Destroyed];
        let state = states.iter().find(|s| s.name().eq_ignore_ascii_case(&a[1]));
        if let Some(state) = state {
            vm.set_health(this(a), *state);
        }
        state.is_some().into()
    }),
    ("ShapeBase", "getDamageState", |vm, a| {
        vm.host.shape(this(a)).health.name().into()
    }),
    ("ShapeBase", "isEnabled", |vm, a| {
        (vm.host.shape(this(a)).health == Health::Enabled).into()
    }),
    ("ShapeBase", "isDisabled", |vm, a| {
        (vm.host.shape(this(a)).health == Health::Disabled).into()
    }),
    ("ShapeBase", "isDestroyed", |vm, a| {
        (vm.host.shape(this(a)).health == Health::Destroyed).into()
    }),
    ("ShapeBase", "setDamageFlash", |vm, a| {
        vm.host.shape(this(a)).damage_flash = (to_float(&a[1]) as f32).clamp(0., 1.);
        ().into()
    }),
    ("ShapeBase", "getDamageFlash", |vm, a| {
        number(vm.host.shape(this(a)).damage_flash)
    }),
    ("ShapeBase", "setWhiteOut", |vm, a| {
        vm.host.shape(this(a)).white_out = (to_float(&a[1]) as f32).clamp(0., 1.);
        ().into()
    }),
    ("ShapeBase", "getWhiteOut", |vm, a| {
        number(vm.host.shape(this(a)).white_out)
    }),
];

const ENERGY: &[Row] = &[
    ("ShapeBase", "setEnergyLevel", |vm, a| {
        vm.host.set_energy(this(a), to_float(&a[1]) as f32);
        ().into()
    }),
    ("ShapeBase", "getEnergyLevel", |vm, a| {
        number(vm.host.energy(this(a)))
    }),
    ("ShapeBase", "getEnergyPercent", |vm, a| {
        let source = vm.host.source(this(a));
        let most = source.map_or(0., |id| vm.host.data_number(id, "maxEnergy"));
        share(vm.host.energy(this(a)), most)
    }),
    ("ShapeBase", "setRechargeRate", |vm, a| {
        vm.host.shape(this(a)).recharge = to_float(&a[1]) as f32;
        ().into()
    }),
    ("ShapeBase", "getRechargeRate", |vm, a| {
        number(vm.host.shape(this(a)).recharge)
    }),
    ("StaticShape", "setPoweredState", |vm, a| {
        vm.host.shape(this(a)).powered = truth(&a[1]);
        ().into()
    }),
    ("StaticShape", "getPoweredState", |vm, a| {
        vm.host.shape(this(a)).powered.into()
    }),
];

fn blow_up(vm: &mut Vm<Sim>, a: &[Rc<str>]) -> Value {
    vm.host.shape(this(a)).blown = true;
    vm.blow_up(this(a));
    ().into()
}
const STATE: &[Row] = &[
    ("ShapeBase", "hide", |vm, a| {
        vm.host.shape(this(a)).hidden = truth(&a[1]);
        vm.host.moved(this(a));
        ().into()
    }),
    ("ShapeBase", "isHidden", |vm, a| {
        vm.host.is_hidden(this(a)).into()
    }),
    ("ShapeBase", "setCloaked", |vm, a| {
        vm.host.shape(this(a)).cloaked = truth(&a[1]);
        ().into()
    }),
    ("ShapeBase", "isCloaked", |vm, a| {
        vm.host.shape(this(a)).cloaked.into()
    }),
    ("ShapeBase", "setPassiveJammed", |vm, a| {
        vm.host.shape(this(a)).passive_jammed = truth(&a[1]);
        ().into()
    }),
    ("ShapeBase", "isPassiveJammed", |vm, a| {
        vm.host.shape(this(a)).passive_jammed.into()
    }),
    ("ShapeBase", "canCloak", |vm, a| {
        // Scripts expect a word.
        let jammed = vm.host.targets.is_jammed(this(a));
        if jammed { "jammed" } else { "true" }.into()
    }),
    ("ShapeBase", "blowup", blow_up),
    ("Item", "blowup", blow_up),
    ("StaticShape", "blowup", blow_up),
    // Only changes how it looks, which is not drawn yet.
    ("ShapeBase", "setJammerFX", |_, _| ().into()),
    ("ShapeBase", "playShieldEffect", |vm, a| {
        let normal = matrix::numbers(&a[1]);
        vm.host.shape(this(a)).shield.hit(normal, 1.);
        ().into()
    }),
    ("ShapeBase", "setVelocity", |vm, a| {
        let [x, y, z] = matrix::numbers(&a[1]);
        let shape = vm.host.shape(this(a));
        shape.body.velocity = V(x, y, z);
        shape.item.wake();
        true.into()
    }),
    ("ShapeBase", "getVelocity", |vm, a| {
        let V(x, y, z) = vm.host.shape(this(a)).body.velocity;
        matrix::print(&[x, y, z]).into()
    }),
    // The point it is applied at only matters for vehicles, which can spin.
    ("ShapeBase", "applyImpulse", |vm, a| {
        let [at, push] = [&a[1], &a[2]].map(|text| {
            let [x, y, z] = matrix::numbers(text);
            V(x, y, z)
        });
        let push = push * (1. / vm.host.mass(this(a)).max(0.01));
        let shape = vm.host.shape(this(a));
        shape.body.velocity = shape.body.velocity + push;
        shape.item.wake();
        vm.host.spin_vehicle(this(a), at, push);
        true.into()
    }),
    ("ShapeBase", "getEyeTransform", |vm, a| {
        vm.eye(this(a)).to_string().into()
    }),
    ("ShapeBase", "getEyeVector", |vm, a| {
        let ahead: Vector = forward(vm.eye(this(a)).rotation);
        matrix::print(&ahead).into()
    }),
    ("ShapeBase", "getSlotTransform", |vm, a| {
        vm.slot(this(a), to_int(&a[1])).to_string().into()
    }),
    // Where bots aim to repair something, if its model says so.
    ("ShapeBase", "getAIRepairPoint", |vm, a| {
        let node = vm.node(this(a), "AIRepairNode");
        let place = node.map(|node| vm.host.transform(this(a)).then(node).position);
        matrix::print(&place.unwrap_or_default()).into()
    }),
];
