//! What a bot knows: its own state, that of its target, and which players it
//! has seen.
use super::{agree, flat, unit, Sim, CLIENTS, GRAVITY, SOLID, UP};
use crate::{
    collision::V,
    engine::{
        sim::space::v,
        vm::{Objects, Vm},
    },
};

const TICKS_A_SECOND: f32 = 1000. / 32.;
const SIGHT: f32 = 300.;
/// Closer than this it notices anybody.
const BESIDE: f32 = 1.5;
/// How well a look must point at someone to notice them, for no skill.
const NARROW: f32 = 0.4;
/// Ticks in which every client has a turn, and the least between two.
const ROUND: i32 = 30;
const LEAST_WAIT: i32 = 3;
/// Milliseconds between the places that it remembers of a target.
const TRAIL_STEP: u32 = 300;
/// Slower than this counts as standing.
const STANDING: f32 = 4.;

/// The state of its own player at the start of a tick.
#[derive(Clone, Copy, Default)]
pub(super) struct Facts {
    pub feet: V,
    pub eye: V,
    pub velocity: V,
    /// A share of the most it can have.
    pub energy: f32,
    /// How fast the jets lift it, and the share of energy they use, a second.
    pub thrust: [f32; 2],
    pub indoors: bool,
    pub wet: bool,
    pub grounded: bool,
    pub foe: Option<Foe>,
    /// The middle of the thing it was told to work on, and how far that is.
    pub prey: Option<(V, f32)>,
}
#[derive(Clone, Copy)]
pub(super) struct Foe {
    pub player: u32,
    pub feet: V,
    pub velocity: V,
    pub energy: f32,
    pub far: f32,
    pub indoors: bool,
    /// Where it was lately, newest first.
    pub trail: [V; 4],
    trail_at: u32,
    /// When it began to run.
    pub moving_since: Option<u32>,
}

/// What a bot knows about one player.
pub(super) struct Sight {
    client: u32,
    pub seen: bool,
    /// When that last changed.
    pub since: u32,
    pub place: V,
}

impl Vm<Sim> {
    /// Whether a place belongs to the terrain and not to a building.
    fn is_outdoors(&mut self, place: V) -> bool {
        if !self.is_clear(place + UP, place + UP * 60., &["Interior"], &[]) {
            return false;
        }
        let known = self.graph().and_then(|graph| {
            let cell = graph.locate(place)?;
            Some(!graph.is_indoor(cell))
        });
        known.unwrap_or(true)
    }
    pub(super) fn gather(&mut self, id: u32, body: u32) {
        let feet = v(self.host.position(body));
        let eye = v(self.eye(body).position);
        let shape = self.host.shape(body);
        let (velocity, wet) = (shape.body.velocity, shape.liquid.is_some());
        let grounded = shape.animation.airborne == 0;
        let indoors = !self.is_outdoors(feet);
        let foe = self.look_up_foe(id, feet);
        let prey = self.host.bot(id).prey.map(|prey| prey.object);
        let prey = prey.filter(|prey| self.host.get(*prey).is_some());
        if prey.is_none() {
            self.host.bot(id).prey = None;
        }
        let prey = prey.map(|prey| {
            let middle = self.center(prey);
            (middle, flat(middle - feet).length())
        });
        let energy = self.energy_share(body);
        self.host.bot(id).now = Facts {
            feet,
            eye,
            velocity,
            energy,
            thrust: self.thrust(body),
            indoors,
            wet,
            grounded,
            foe,
            prey,
        };
    }
    fn thrust(&self, body: u32) -> [f32; 2] {
        let n = |name| self.host.data_number(body, name);
        let lift = n("jetForce") / self.host.mass(body).max(1.) - GRAVITY;
        let drain = (n("jetEnergyDrain") - n("rechargeRate")) * TICKS_A_SECOND;
        [lift.max(0.5), drain.max(0.) / n("maxEnergy").max(1.)]
    }
    fn energy_share(&self, body: u32) -> f32 {
        self.host.energy(body) / self.host.data_number(body, "maxEnergy").max(0.01)
    }
    /// The target's state. A dead one is forgotten.
    fn look_up_foe(&mut self, id: u32, feet: V) -> Option<Foe> {
        let client = self.host.bot(id).foe?;
        let player = Some(client).filter(|id| self.host.get(*id).is_some());
        let Some(player) = player.and_then(|client| self.host.player_of(client)) else {
            self.host.bot(id).foe = None;
            return None;
        };
        let now = self.host.time;
        let middle = self.center(player);
        let place = v(self.host.position(player));
        let velocity = self.host.shape(player).body.velocity;
        let old = self.host.bot(id).now.foe;
        let old = old.filter(|old| old.player == player);
        let mut trail = old.map_or([middle; 4], |old| old.trail);
        let mut trail_at = old.map_or(now, |old| old.trail_at);
        if now - trail_at > TRAIL_STEP {
            trail.rotate_right(1);
            trail[0] = middle;
            trail_at = now;
        }
        let moving = velocity.length() > STANDING;
        let since = old.and_then(|old| old.moving_since).or(Some(now));
        Some(Foe {
            player,
            feet: place,
            velocity,
            energy: self.energy_share(player),
            far: flat(place - feet).length(),
            indoors: !self.is_outdoors(place),
            trail,
            trail_at,
            moving_since: since.filter(|_| moving),
        })
    }

    /// What is known about a client: whether it is in view, for how long that
    /// has been so, and where it was.
    pub(super) fn sight(&mut self, id: u32, client: u32) -> (bool, u32, V) {
        let now = self.host.time;
        let mut sights = self.host.bot(id).sights.iter();
        let found = sights.find(|sight| sight.client == client);
        found.map_or((false, now, V::default()), |sight| {
            (sight.seen, now - sight.since, sight.place)
        })
    }
    fn note(&mut self, id: u32, client: u32, seen: bool, place: Option<V>) {
        let now = self.host.time;
        let sights = &mut self.host.bot(id).sights;
        let at = sights.iter().position(|sight| sight.client == client);
        let at = at.unwrap_or_else(|| {
            sights.push(Sight {
                client,
                seen: false,
                since: 0,
                place: V::default(),
            });
            sights.len() - 1
        });
        let sight = &mut sights[at];
        if sight.seen != seen {
            (sight.seen, sight.since) = (seen, now);
        }
        sight.place = place.unwrap_or(sight.place);
    }
    /// Look for one other client. The next one has its turn a little later.
    pub(super) fn watch_clients(&mut self, id: u32, body: u32) {
        let now = self.host.time;
        let bot = self.host.bot(id);
        bot.watch.1 -= 1;
        if now < bot.blind_until || bot.watch.1 > 0 {
            return;
        }
        let (skill, facts, look) = (bot.skill, bot.now, bot.look);
        let group = self.host.find(CLIENTS).expect("a built-in group");
        let clients = self.host.objects[&group].members.clone();
        let others: Vec<u32> = clients.into_iter().filter(|other| *other != id).collect();
        let bot = self.host.bot(id);
        bot.watch.1 = (ROUND / (others.len() as i32 + 1)).max(LEAST_WAIT);
        let Some(&client) = others.get(bot.watch.0 % others.len().max(1)) else {
            return;
        };
        bot.watch.0 = (bot.watch.0 + 1) % others.len();
        let Some(player) = self.host.player_of(client) else {
            return self.note(id, client, false, None);
        };
        let from = facts.eye;
        let to = v(self.eye(player).position);
        let far = (to - from).length();
        let faces = agree(look - from, to - from) >= NARROW * (1. - skill);
        let near = far < SIGHT && (faces || far < BESIDE);
        let seen = near && self.is_clear(from, to, &SOLID, &[body, player]);
        let place = seen.then(|| self.center(player));
        self.note(id, client, seen, place);
    }
    /// Learn at once that a client is there, for example from being hit.
    pub(super) fn notice(&mut self, id: u32, client: u32) {
        if let Some(player) = self.host.player_of(client) {
            let middle = self.center(player);
            self.note(id, client, true, Some(middle));
        }
    }
    /// A flash grenade: see nothing for a while and stagger away.
    pub(super) fn blind(&mut self, id: u32, time: u32) {
        let now = self.host.time;
        let bot = self.host.bot(id);
        bot.blind_until = now + time;
        for sight in bot.sights.iter_mut().filter(|sight| sight.seen) {
            (sight.seen, sight.since) = (false, now);
        }
        let feet = bot.now.feet;
        let danger = feet + V(self.stray(2.), self.stray(2.), 0.);
        self.evade(id, danger, 30);
    }
    /// Get out of the way of something, to whichever side is quicker.
    pub(super) fn evade(&mut self, id: u32, danger: V, ticks: i32) {
        let bot = self.host.bot(id);
        let feet = bot.now.feet;
        let away = unit(flat(danger - feet));
        let side = V(away.1, -away.0, 0.);
        let towards = bot.now.foe.map_or(bot.legs.toward, |foe| foe.feet) - feet;
        let going = if flat(bot.now.velocity).length() > 1. {
            bot.now.velocity
        } else {
            towards
        };
        let side = if side.dot(going) < 0. {
            side * -1.
        } else {
            side
        };
        bot.legs.evade_to = feet + side * 30.;
        bot.legs.evade = ticks;
    }
}
