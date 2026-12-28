//! Which teams see whom, by the sensors of the mission and by the eyes of the
//! players. Turrets only shoot at what their team sees. Follows the original
//! program, see `docs/original-executable.md`.
use super::{
    collision::{dot, minus},
    ray,
    world::{self, State, World},
};
use crate::matrix::{self, Vector};

/// With so many players, two are looked at in each tick.
const PLAYERS: usize = 16;
/// What is this close is always seen.
const CLOSE: f32 = 1.;
/// Half of what a player sees from side to side, as a cosine and a tangent.
const VIEW: [f32; 2] = [std::f32::consts::FRAC_1_SQRT_2, 1.];
/// The smallest part of the picture that a player notices.
const SMALLEST: f32 = 0.0287;
/// Metres, for data blocks without a value.
const RANGE: f32 = 100.;

/// Look for some of those who move, and for one thing that doesn't, one after
/// the other.
pub(super) fn tick(world: &mut World, [turn, still]: &mut [usize; 2]) {
    let is_there = |base: &world::Base| !base.gear.is_mounted() && !base.gear.is_dead();
    let all = world.all(&["Player", "Flier"]);
    let all: Vec<_> = all
        .filter(|id| world.base(*id).is_some_and(is_there))
        .collect();
    for _ in 0..(all.len() / PLAYERS).max(1).min(all.len()) {
        *turn = (*turn + 1) % all.len();
        let id = all[*turn];
        let (seen, is_jammed) = seen_by(world, id);
        let base = world.base_mut(id).unwrap();
        (base.seen_by, base.is_jammed) = (seen, is_jammed);
    }
    let marks: Vec<_> = world.server.marks.iter().flatten().copied().collect();
    if !marks.is_empty() {
        *still = (*still + 1) % marks.len();
        let id = marks[*still];
        let (seen, _) = seen_by(world, id);
        if let Some(base) = world.base_mut(id) {
            base.seen_by = seen;
        }
    }
}
/// The teams that see an object, one bit for each, and whether something
/// near it jams sensors.
fn seen_by(world: &World, id: u32) -> (u32, bool) {
    let own = world.base(id).map_or(-1, |base| base.team);
    let sensors: Vec<_> = world
        .all(&["Sensor", "Turret"])
        .filter_map(|sensor| {
            let base = world.base(sensor)?;
            let data = base.data?;
            let is_on = base.is_active && base.state == State::Enabled;
            is_on.then_some((sensor, data, base.team))
        })
        .collect();
    // Those that jam don't see anything themselves.
    let jams = |data| world.flag(data, "supression");
    let place = world.place(id).position;
    let is_jammed = sensors
        .iter()
        .any(|(sensor, data, _)| jams(*data) && detects(world, *sensor, *data, id))
        || world.all(&["Player"]).any(|player| {
            let reach = world.base(player).map_or(0, |base| base.gear.suppression);
            distance(place, world.place(player).position) < reach as f32
        });
    let mut seen = bit(own);
    for (sensor, data, team) in sensors {
        let is_blind = is_jammed && is_usual(world, data, "supressable");
        if seen & bit(team) == 0 && !jams(data) && !is_blind && detects(world, sensor, data, id) {
            seen |= bit(team);
        }
    }
    for client in &world.server.clients {
        if seen & bit(client.team) == 0 && client.control.is_some_and(|by| sees(world, by, id)) {
            seen |= bit(client.team);
        }
    }
    (seen, is_jammed)
}
/// The mark of a team. Those without one see nothing.
pub(super) fn bit(team: i32) -> u32 {
    u32::try_from(team)
        .ok()
        .and_then(|team| 1u32.checked_shl(team))
        .unwrap_or(0)
}
/// A flag of a data block that is on unless it says otherwise.
fn is_usual(world: &World, data: u32, field: &str) -> bool {
    world.text(data, field).is_empty() || world.flag(data, field)
}
/// The middle of the box around an object.
pub(super) fn middle(world: &World, id: u32) -> Vector {
    let [low, high] = world.bounds(id);
    std::array::from_fn(|i| (low[i] + high[i]) * 0.5)
}
pub(super) fn distance(a: Vector, b: Vector) -> f32 {
    let way = minus(a, b);
    dot(way, way).sqrt()
}
fn detects(world: &World, sensor: u32, data: u32, id: u32) -> bool {
    let to = middle(world, id);
    let range = world.number_or(data, "range", RANGE).trunc();
    if distance(world.place(sensor).position, to) > range {
        return false;
    }
    let least = world.number(data, "dopplerVelocity");
    let speed = world.base(id).map_or([0.; 3], |base| base.velocity);
    if least != 0. && dot(speed, speed).sqrt() < least {
        return false;
    }
    !world.flag(data, "castLOS") || is_free(world, middle(world, sensor), to, [sensor, id])
}
/// Whether nothing of the mission is between two objects.
pub(super) fn is_free(world: &World, from: Vector, to: Vector, [by, id]: [u32; 2]) -> bool {
    ray::cast_to(world, from, to, by, &[]).is_none_or(|hit| hit.object == id)
}
/// Whether a player notices something.
fn sees(world: &World, by: u32, id: u32) -> bool {
    if by == id || !world.is_a(by, "Player") {
        return false;
    }
    let [from, ahead] = ray::view(world, by, None);
    let to = middle(world, id);
    let far = distance(from, to);
    if far < CLOSE {
        return true;
    }
    let [low, high] = world.bounds(id);
    let size = (high[2] - low[2]).max(high[0] - low[0]);
    dot(minus(to, from), ahead) / far >= VIEW[0]
        && size / (far * VIEW[1]) > SMALLEST
        && is_free(world, from, to, [by, id])
}

/// The angles to the left and up of a way.
pub(super) fn angles([x, y, z]: Vector) -> [f32; 2] {
    [(-x).atan2(y), z.atan2(x.hypot(y))]
}
/// Turned so that ahead goes to the left and up by these angles.
pub(super) fn turned([left, up]: [f32; 2]) -> matrix::Rotation {
    matrix::from_euler([up, 0., left])
}
