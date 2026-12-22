//! Plan a jump into a raised opening. Script tasks still choose the goal.
//! Aim for the requested height at arrival, with the armour's running speed
//! as the horizontal limit. Check the arc for low ceilings and platform lips.
use crate::{
    collision::{World, UP, V},
    movement::{DT, ENERGY_INTERVAL},
    targets::Profile,
};

#[derive(Clone, Copy, Debug)]
pub(super) struct Flight {
    pub velocity: V,
    pub burn: f32,
    pub energy: f32,
}
#[derive(PartialEq)]
enum Arrival {
    PassThrough,
    Landing,
    ShortHop,
}
pub(super) fn plan(world: &World, profile: &Profile, center: V, goal: V) -> Option<Flight> {
    arc(world, profile, center, goal, Arrival::PassThrough)
}
pub(super) fn landing(world: &World, profile: &Profile, center: V, goal: V) -> Option<Flight> {
    arc(world, profile, center, goal, Arrival::Landing)
}
// Bound simulation cost when probing several points along a blocked link.
// Try only the first unobstructed descending arc at each point.
pub(super) fn short_hop(world: &World, profile: &Profile, center: V, goal: V) -> Option<Flight> {
    arc(world, profile, center, goal, Arrival::ShortHop)
}
fn arc(world: &World, profile: &Profile, center: V, goal: V, arrival: Arrival) -> Option<Flight> {
    let a = profile.movement?;
    let g = profile.gravity;
    let d = goal - center;
    let span = V(d.0, d.1, 0.);
    let half = profile.size.2 * 0.5;
    // A runner can be supported on the side of its foot capsule on a
    // steep slope. Check the same contact used during movement.
    let feet = center - UP * half;
    let normal = world
        .resolve(&mut (feet - UP * 0.01), &mut V::default())
        .map(|(n, _)| n)
        .or_else(|| {
            world
                .cast_normal(feet + UP * 0.15, UP * -0.3)
                .map(|(_, n)| n)
        })?;
    if normal.2 < a.jump_angle.to_radians().cos() {
        return None;
    }
    let max_burn = (a.capacity - a.min_jet) * ENERGY_INTERVAL / a.drain;
    let max_time = 2. * (a.jump + a.jet * max_burn) / g;
    let mut time = (span.length() / a.forward).max(DT);
    while time < max_time {
        // h(t) = jump*t - g*t²/2 + thrust*burn*(t-burn/2)
        let h = d.2 - a.jump * time + 0.5 * g * time * time;
        let burn = time - (time * time - 2. * h / a.jet).sqrt();
        if (0. ..=max_burn).contains(&burn)
            && (arrival == Arrival::PassThrough || a.jump + a.jet * burn - g * time <= 0.)
        {
            let horizontal = span * (1. / time);
            let pos = |t: f32| {
                let b = t.min(burn);
                center
                    + horizontal * t
                    + UP * ((a.jump - 0.5 * g * t) * t + a.jet * b * (t - 0.5 * b))
            };
            let mut prev = center;
            let clear = (1..=24).all(|i| {
                let next = pos(time * (i as f32 / 24.));
                let ok = [-half + 0.1, half - 0.1]
                    .into_iter()
                    .all(|z| world.cast(prev + UP * z, next - prev).is_none());
                prev = next;
                ok
            });
            if clear {
                let jump = Flight {
                    velocity: horizontal + UP * a.jump,
                    burn,
                    energy: burn * a.drain / ENERGY_INTERVAL + a.min_jet,
                };
                if arrival == Arrival::PassThrough
                    || crate::targets::Range::landing(
                        world,
                        *profile,
                        feet,
                        jump.velocity,
                        jump.burn,
                        jump.energy,
                        time + 0.75,
                    )
                    .is_some_and(|p| (p - goal).length() < 1.5)
                {
                    return Some(jump);
                }
                if arrival == Arrival::ShortHop {
                    return None;
                }
                time += DT * 12.;
            }
        }
        time += DT * 4.;
    }
    None
}

/// Look for a launch point on nearby terrain when the direct climb is too high.
pub(super) fn approach(world: &World, profile: &Profile, center: V, goal: V) -> Option<V> {
    let a = profile.movement?;
    let max_burn = (a.capacity - a.min_jet) * ENERGY_INTERVAL / a.drain;
    let peak = (a.jump + a.jet * max_burn).powi(2) / (2. * profile.gravity)
        - 0.5 * a.jet * max_burn.powi(2);
    let mut candidates = Vec::new();
    for ring in 1..=16 {
        let r = ring as f32 * a.forward * 0.25;
        for step in 0..32 {
            let (s, c) = (step as f32 * std::f32::consts::TAU / 32.).sin_cos();
            let start = goal + V(c * r, s * r, 0.);
            let Some(point) = world.cast(start, UP * (-peak - profile.size.2)) else {
                continue;
            };
            let candidate = point + UP * (profile.size.2 * 0.5);
            if candidate.2 - center.2 > peak {
                continue;
            }
            let distance = (candidate - center).length() + r;
            candidates.push((distance, point));
        }
    }
    // Each arc may test many times of flight against the interior. Try the
    // cheapest launch points first and defer wider detours to steering.
    candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
    candidates.into_iter().take(12).find_map(|(_, point)| {
        let candidate = point + UP * (profile.size.2 * 0.5);
        plan(world, profile, candidate, goal).map(|_| point)
    })
}

// A steep face may support the capsule without permitting a ground jump.
// Preview a powered departure using the runner's normal collision and energy
// integration. A short lateral escape can open a route around a tower lip.
pub(super) fn depart(
    world: &World,
    profile: &Profile,
    center: V,
    goal: V,
    side: f32,
) -> Option<Flight> {
    let a = profile.movement?;
    let delta = goal - center;
    let forward = V(delta.0, delta.1, 0.);
    if forward.length() < 0.01 {
        return None;
    }
    let forward = forward * (1. / forward.length());
    let right = V(forward.1, -forward.0, 0.) * side;
    let feet = center - UP * (profile.size.2 * 0.5);
    let maximum = (a.capacity - a.min_jet) * ENERGY_INTERVAL / a.drain;
    let mut best = None;
    let mut cost = f32::INFINITY;
    for direction in [
        forward,
        forward + right,
        forward - right,
        right,
        right * (-1.),
        forward * (-1.),
    ] {
        let velocity = direction.limited(1.) * a.forward;
        let burn = maximum * if delta.2 > 6. { 0.88 } else { 0.44 };
        let energy = burn * a.drain / ENERGY_INTERVAL + a.min_jet;
        let time = 2. * a.jet * burn / profile.gravity + 2.;
        if let Some(end) =
            crate::targets::Range::landing(world, *profile, feet, velocity, burn, energy, time)
        {
            let distance = (goal - end).length();
            if (end - center).length() > 3. && distance < cost {
                cost = distance;
                best = Some(Flight {
                    velocity,
                    burn,
                    energy,
                });
                if distance + 8. < delta.length() {
                    break;
                }
            }
        }
    }
    best
}

// A direct arc to the centre can hit the underside of the platform.
// Preview a landing on the rim first, then try nearby intermediate decks.
pub(super) fn platform(
    world: &World,
    profile: &Profile,
    center: V,
    goal: V,
    half: f32,
) -> Option<Flight> {
    let delta = center - goal;
    let side = V(delta.0, delta.1, 0.).limited(1.);
    let top = goal - UP * (half - profile.size.2 * 0.5);
    for offset in [2., 3., 4., 5.] {
        if let Some(jump) = short_hop(world, profile, center, top + side * offset) {
            return Some(jump);
        }
    }
    let right = V(side.1, -side.0, 0.);
    for r in [12., 9., 7.] {
        for t in [0., 3., -3.] {
            let aim = goal + side * r + right * t;
            let Some(z) = world.floor(aim) else {
                continue;
            };
            if z > center.2 + 2. {
                let pos = V(aim.0, aim.1, z + profile.size.2 * 0.5);
                if let Some(jump) = short_hop(world, profile, center, pos) {
                    return Some(jump);
                }
            }
        }
    }
    None
}
