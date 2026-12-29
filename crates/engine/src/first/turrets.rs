//! Turrets: they open, aim at whom their team sees, and fire. Players can
//! steer them too. Follows the original program, see
//! `docs/original-executable.md`.
use super::{
    collision::minus,
    player::{Move, TICK},
    ray,
    sensors::{angles, bit, distance, is_free, middle, turned},
    shots,
    space::{look_of, Look},
    world::{self, State, World},
};
use crate::{
    matrix::{self, Transform, Vector},
    vm::{Native, Vm},
};
use std::{
    f32::consts::{PI, TAU},
    rc::Rc,
};

/// Seconds that a turret stays open after the last enemy was close.
const STAYS_OPEN: f64 = 3.;
/// Open enough to aim.
const OPEN: f32 = 0.98;
/// Metres per second, without a shot that says more.
const SHOT_SPEED: f32 = 50.;
/// The animations of those that open and fold up.
const POWER: &str = "power";
const FIRE: &str = "fire";
const MUZZLE: &str = "dummy muzzle";
/// How far a player who steers it aims.
const AIM: f32 = 1000.;
/// Steering is given for ticks of this many in a second.
const STEERING: f32 = 31.25;
/// Shots that look for their target find it up to here beside the middle.
const WIDEST: f32 = 0.996;

#[derive(Default)]
pub(super) struct Barrel {
    /// Radians to the left and up, from where it stands.
    pub turned: [f32; 2],
    phase: Phase,
    /// From 0 to 1.
    opened: f32,
    /// Until then it stays open.
    until: f64,
    /// The next time it can fire.
    next: f64,
    /// How often it has.
    pub fired: u32,
    /// Whom a script wants it to shoot at.
    chosen: Option<u32>,
    /// What still comes out of it, and until when.
    beam: Option<(u32, f64)>,
}
/// What another server says about a turret. Nothing stays as it is.
#[derive(Default)]
pub(super) struct Told {
    pub turned: [Option<f32>; 2],
    pub fired: Option<u32>,
    pub phase: Option<u32>,
    pub beams: bool,
}
impl Barrel {
    pub fn tell(&mut self, told: &Told, [low, high]: [f32; 2]) {
        if let Some(left) = told.turned[0] {
            self.turned[0] = left * TAU;
        }
        if let Some(up) = told.turned[1] {
            self.turned[1] = low + (high - low) * up;
        }
        self.fired = told.fired.unwrap_or(self.fired);
        if let Some(phase) = told.phase {
            self.phase = match phase {
                1 => Phase::Opening,
                2 => Phase::Closing,
                3 => Phase::Open,
                _ => Phase::Closed,
            };
        }
        self.beam = told.beams.then_some((0, 0.));
    }
    /// The other side of `tell`.
    pub fn say(&self, [low, high]: [f32; 2]) -> Told {
        let phase = match self.phase {
            Phase::Closed => 0,
            Phase::Opening => 1,
            Phase::Closing => 2,
            Phase::Open => 3,
        };
        let [left, up] = self.turned;
        Told {
            turned: [
                Some((left / TAU).rem_euclid(1.)),
                Some((up - low) / (high - low).max(f32::MIN_POSITIVE)),
            ],
            fired: Some(self.fired),
            phase: Some(phase),
            beams: self.beams(),
        }
    }
    /// Whether it unfolds or folds up, if it does either.
    pub fn opens(&self) -> Option<bool> {
        match self.phase {
            Phase::Opening => Some(true),
            Phase::Closing => Some(false),
            _ => None,
        }
    }
    pub fn beams(&self) -> bool {
        self.beam.is_some()
    }
}
#[derive(Clone, Copy, Default, PartialEq)]
enum Phase {
    #[default]
    Closed,
    Opening,
    Open,
    Closing,
}
/// Whom it aims at.
struct Target {
    /// The player, or the vehicle around them.
    object: u32,
    way: [f32; 2],
}
/// What stays the same during a tick.
struct Turret {
    id: u32,
    data: u32,
    shot: Option<u32>,
    look: Rc<Look>,
    /// Seconds to open. None if it is always open.
    opens: Option<f32>,
}

type Row = (&'static str, usize, usize, Native<World>);

pub(super) const TABLE: &[Row] = &[("setTarget", 2, 2, |vm, a| {
    let turret = vm.host.object(&a[0]);
    let player = vm.host.object(&a[1]);
    let player = player.filter(|id| vm.host.is_a(*id, "Player"));
    let turret = turret.filter(|id| vm.host.is_a(*id, "Turret"));
    let base = turret.and_then(|id| vm.host.base_mut(id));
    super::functions::text_of(match (base, player) {
        (Some(base), Some(player)) => {
            base.barrel.get_or_insert_default().chosen = Some(player);
            true
        }
        _ => false,
    })
})];

/// How far down and up the barrel goes.
pub(super) fn limits(vm: &mut Vm<World>, id: u32) -> [f32; 2] {
    let data = vm.host.data(id);
    let limits = data.and_then(|data| Turret::of(vm, id, data).limits());
    limits.unwrap_or([-PI / 2., PI / 2.])
}
/// Where the shots of a turret come out now.
pub(super) fn end_of(vm: &mut Vm<World>, id: u32) -> Option<Transform> {
    let data = vm.host.data(id)?;
    let turret = Turret::of(vm, id, data);
    let barrel = vm.host.base(id)?.barrel.as_ref()?;
    Some(turret.muzzle(&vm.host, barrel))
}
pub(super) fn tick(vm: &mut Vm<World>) {
    for id in vm.host.all(&["Turret"]).collect::<Vec<_>>() {
        // The scripts can delete it at any time.
        let Some(data) = vm.host.data(id) else {
            continue;
        };
        let base = vm.host.base_mut(id).unwrap();
        let mut barrel = base.barrel.take().unwrap_or_default();
        let is_on = base.is_active && base.state == State::Enabled;
        let (is_steered, wish) = (base.control != 0, base.wish);
        if is_on {
            let turret = Turret::of(vm, id, data);
            if is_steered {
                turret.steer(vm, &mut barrel, &wish);
            } else {
                turret.guard(vm, &mut barrel);
            }
        } else {
            end(vm, data, &mut barrel);
        }
        if let Some(base) = vm.host.base_mut(id) {
            base.barrel = Some(barrel);
        } else {
            end(vm, data, &mut barrel);
        }
    }
}
/// End what still comes out of it. The next one has to wait.
fn end(vm: &mut Vm<World>, data: u32, barrel: &mut Barrel) {
    if let Some((beam, _)) = barrel.beam.take() {
        shots::release(vm, beam);
        barrel.next = vm.host.server.time + f64::from(vm.host.number(data, "reloadDelay"));
    }
}

impl Turret {
    fn of(vm: &mut Vm<World>, id: u32, data: u32) -> Self {
        let look = look_of(vm, data);
        let shot = vm.host.text(data, "projectileType");
        let has = |name| look.sequences.contains_key(name);
        Self {
            id,
            data,
            shot: vm.host.find_data(shot),
            opens: (has(POWER) && has(FIRE)).then(|| look.sequences[POWER].unwrap_or(0.)),
            look,
        }
    }
    fn number(&self, vm: &Vm<World>, field: &str) -> f32 {
        vm.host.number(self.data, field)
    }
    fn range(&self, world: &World) -> f32 {
        let range = world.number_or(self.data, "gunRange", -1.);
        if range < 0. {
            world.number(self.data, "range").trunc()
        } else {
            range
        }
    }

    /// Nobody steers it.
    fn guard(&self, vm: &mut Vm<World>, barrel: &mut Barrel) {
        let now = vm.host.server.time;
        let (target, is_near) = self.look_around(vm, barrel);
        if is_near {
            barrel.until = now + STAYS_OPEN;
        }
        let Some(target) = target else {
            end(vm, self.data, barrel);
            if !is_near && barrel.until < now {
                self.fold_up(vm, barrel);
            }
            return;
        };
        if !self.open(barrel) {
            return;
        }
        let way = self.lead(&vm.host, barrel, &target);
        let step = self.number(vm, "speed") * TICK;
        let left = &mut barrel.turned[0];
        // The shorter way round.
        let missing = (way[0] - *left + PI).rem_euclid(TAU) - PI;
        *left = (*left + missing.clamp(-step, step) + PI).rem_euclid(TAU) - PI;
        let more = way[1] - barrel.turned[1];
        barrel.turned[1] += more.clamp(-step, step);
        self.limit(barrel);
        if barrel.beam.is_some() {
            self.go_on(vm, barrel);
        } else if missing.abs() <= step && more.abs() <= step && now >= barrel.next {
            self.fire(vm, barrel, Some(&target), None);
        }
    }
    /// A player steers it.
    fn steer(&self, vm: &mut Vm<World>, barrel: &mut Barrel, wish: &Move) {
        if !self.open(barrel) {
            return;
        }
        let most = self.number(vm, "speed") * vm.host.number_or(self.data, "speedModifier", 1.);
        for (angle, more) in barrel.turned.iter_mut().zip(wish.turn) {
            *angle += more.clamp(-most, most) * STEERING * TICK;
        }
        self.limit(barrel);
        if barrel.beam.is_some() {
            if wish.fire {
                self.go_on(vm, barrel);
            } else {
                end(vm, self.data, barrel);
            }
        } else if wish.fire && vm.host.server.time >= barrel.next {
            let at = self.muzzle(&vm.host, barrel);
            let ahead = matrix::apply(at.rotation, [0., 1., 0.]);
            self.fire(vm, barrel, None, Some(ahead));
        }
        if wish.jump {
            world::callback(vm, self.id, "jump", &[]);
        }
    }
    fn limits(&self) -> Option<[f32; 2]> {
        self.look.aim.as_ref().map(|aim| aim.limits)
    }
    fn limit(&self, barrel: &mut Barrel) {
        if let Some([low, high]) = self.limits() {
            barrel.turned[1] = barrel.turned[1].clamp(low, high);
        }
    }
    /// Go on opening. Tells whether it can aim.
    fn open(&self, barrel: &mut Barrel) -> bool {
        let part = match self.opens {
            Some(seconds) if seconds > 0. => TICK / seconds,
            _ => 1.,
        };
        if barrel.phase != Phase::Open {
            barrel.phase = Phase::Opening;
            barrel.opened = (barrel.opened + part).min(1.);
            if barrel.opened >= OPEN {
                barrel.phase = Phase::Open;
            }
        }
        barrel.phase == Phase::Open
    }
    /// First ahead, and then together.
    fn fold_up(&self, vm: &Vm<World>, barrel: &mut Barrel) {
        let Some(seconds) = self.opens.filter(|_| barrel.phase != Phase::Closed) else {
            return;
        };
        barrel.phase = Phase::Closing;
        let step = self.number(vm, "speed") * TICK;
        barrel.turned[0] -= barrel.turned[0].clamp(-step, step);
        if barrel.turned[0] == 0. {
            let part = if seconds > 0. { TICK / seconds } else { 1. };
            barrel.opened = (barrel.opened - part).max(0.);
            if barrel.opened == 0. {
                barrel.phase = Phase::Closed;
            }
        }
    }

    /// Whom to shoot at, and whether any enemy is close enough.
    fn look_around(&self, vm: &mut Vm<World>, barrel: &Barrel) -> (Option<Target>, bool) {
        if self.shot.is_none() {
            return (None, false);
        }
        let mut is_near = false;
        let mut best = f32::MAX;
        if let Some(player) = barrel.chosen {
            if let Some(target) = self.check(vm, barrel, player, &mut best, &mut is_near) {
                return (Some(target), true);
            }
        }
        let players = vm.host.server.clients.iter();
        let players: Vec<_> = players.filter_map(|client| client.owned).collect();
        let mut found = None;
        for player in players {
            if let Some(target) = self.check(vm, barrel, player, &mut best, &mut is_near) {
                found = Some(target);
            }
        }
        (found, is_near)
    }
    /// Whether a player is a better target than the best one until now.
    fn check(
        &self,
        vm: &mut Vm<World>,
        barrel: &Barrel,
        player: u32,
        best: &mut f32,
        is_near: &mut bool,
    ) -> Option<Target> {
        let world = &vm.host;
        let team = world.base(self.id)?.team;
        let base = world.base(player)?;
        let object = base.gear.mount.map_or(player, |(vehicle, _)| vehicle);
        let is_seen = world.base(object)?.seen_by & bit(team) != 0;
        let is_enemy = world.is_a(player, "Player") && base.team != team && !base.gear.is_dead();
        if !is_enemy || !is_seen {
            return None;
        }
        let from = middle(world, self.id);
        let to = middle(world, object);
        let far = distance(from, to);
        if far >= self.range(world) {
            return None;
        }
        let answer = world::callback(vm, self.id, "verifyTarget", &[player.to_string().into()]);
        if answer.is_some_and(|text| text.starts_with(['F', 'f'])) {
            return None;
        }
        *is_near = true;
        if far >= *best {
            return None;
        }
        let way = self.way(&vm.host, barrel, to);
        let is_within = |[low, high]: [f32; 2]| (low..=high).contains(&way[1]);
        if !self.limits().is_none_or(is_within) || !is_free(&vm.host, from, to, [self.id, object]) {
            return None;
        }
        *best = far;
        Some(Target { object, way })
    }
    /// The end of the barrel, seen from the turret.
    fn end(&self, [left, up]: [f32; 2]) -> Vector {
        let end = match &self.look.aim {
            Some(aim) => aim.end(up),
            None => self
                .look
                .nodes
                .get(MUZZLE)
                .map_or([0.; 3], |node| node.position),
        };
        matrix::apply(turned([left, 0.]), end)
    }
    /// The angles to a place.
    fn way(&self, world: &World, barrel: &Barrel, to: Vector) -> [f32; 2] {
        let own = world.place(self.id).inverse().point(to);
        angles(minus(own, self.end(barrel.turned)))
    }
    /// The angles to where the target will be when the shot arrives.
    fn lead(&self, world: &World, barrel: &Barrel, target: &Target) -> [f32; 2] {
        let Some(base) = world.base(target.object) else {
            return target.way;
        };
        let speed = self
            .shot
            .map_or(0., |shot| world.number(shot, "muzzleVelocity"));
        let speed = if speed > 0. { speed } else { SHOT_SPEED };
        let to = middle(world, target.object);
        let time = distance(middle(world, self.id), to) / speed;
        let to = std::array::from_fn(|i| to[i] + base.velocity[i] * time);
        self.way(world, barrel, to)
    }

    /// The end of the barrel, and where it points to.
    fn muzzle(&self, world: &World, barrel: &Barrel) -> Transform {
        world.place(self.id).then(Transform {
            position: self.end(barrel.turned),
            rotation: turned(barrel.turned),
        })
    }
    /// Let something out, for a target or for a player who looks `ahead`.
    fn fire(
        &self,
        vm: &mut Vm<World>,
        barrel: &mut Barrel,
        target: Option<&Target>,
        ahead: Option<Vector>,
    ) {
        let Some(shot) = self.shot else {
            world::callback(vm, self.id, "onFire", &[]);
            return;
        };
        let energy = vm.host.base(self.id).map_or(0., |base| base.energy);
        if energy < self.number(vm, "minGunEnergy") {
            return;
        }
        let mut at = self.muzzle(&vm.host, barrel);
        let mut object = target.map(|target| target.object);
        if let Some(ahead) = ahead {
            let end = std::array::from_fn(|i| at.position[i] + ahead[i] * AIM);
            if let Some(hit) = ray::cast(&vm.host, at.position, end, self.id) {
                let part = AIM * hit.part;
                let seen = std::array::from_fn(|i| at.position[i] + ahead[i] * part);
                at.rotation = super::weapons::towards(at.position, seen).unwrap_or(at.rotation);
            }
            object = self.ahead(&vm.host, at.position, ahead);
        } else {
            let spread = self.number(vm, "deflection") * TAU;
            let mut random = || (vm.next_random() as f32 / i32::MAX as f32 - 0.5) * spread;
            let more = [random(), random()];
            if spread != 0. {
                let way = std::array::from_fn(|i| barrel.turned[i] + more[i]);
                at.rotation = matrix::multiply(vm.host.place(self.id).rotation, turned(way));
            }
        }
        let now = vm.host.server.time;
        if vm.host.flag(self.data, "isSustained") {
            let beam = shots::fire(vm, shot, self.id, at, [1., energy]);
            let time = f64::from(self.number(vm, "firingTimeMS")) * 0.001;
            barrel.beam = beam.map(|beam| (beam, now + time));
            return;
        }
        let used = match self.number(vm, "maxGunEnergy") {
            0. => 0.,
            most => energy.min(most),
        };
        let fired = shots::fire(vm, shot, self.id, at, [1., used]);
        barrel.fired += 1;
        if let Some((fired, object)) = fired.zip(object) {
            shots::aim_at(&mut vm.host, fired, object);
        }
        barrel.next = now + f64::from(vm.host.number_or(self.data, "reloadDelay", 0.));
        if let Some(base) = vm.host.base_mut(self.id) {
            base.energy = energy - used;
        }
    }
    /// The enemy who is closest to the middle of what a player sees.
    fn ahead(&self, world: &World, from: Vector, ahead: Vector) -> Option<u32> {
        let team = world.base(self.id)?.team;
        let view = world.number_or(self.data, "FOV", PI / 2.) * 0.5;
        let part = world.number_or(self.data, "targetableFovRatio", 0.5);
        let mut least = (view * part).cos().min(WIDEST);
        let mut best = None;
        for id in world.all(&["Player", "Flier"]) {
            let base = world.base(id).unwrap();
            if base.team == team || base.gear.is_dead() || base.gear.is_mounted() {
                continue;
            }
            let to = middle(world, id);
            let far = distance(from, to).max(f32::MIN_POSITIVE);
            let part = (0..3).map(|i| (to[i] - from[i]) * ahead[i]).sum::<f32>() / far;
            if part >= least && is_free(world, from, to, [self.id, id]) {
                (least, best) = (part, Some(id));
            }
        }
        best
    }
    /// A beam goes with the barrel, as long as there is energy and time.
    fn go_on(&self, vm: &mut Vm<World>, barrel: &mut Barrel) {
        let Some((beam, until)) = barrel.beam else {
            return;
        };
        let at = self.muzzle(&vm.host, barrel);
        let rate = self.number(vm, "energyRate") * TICK;
        let Some(base) = vm.host.base_mut(self.id) else {
            return;
        };
        base.energy -= rate;
        let is_empty = base.energy < 0.;
        base.energy = base.energy.max(0.);
        shots::point(&mut vm.host, beam, at);
        if is_empty || vm.host.server.time >= until {
            end(vm, self.data, barrel);
        }
    }
}
