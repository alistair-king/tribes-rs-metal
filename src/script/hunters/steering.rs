//! Short detours while preserving the destination requested by the active AITask.
use super::*;
use crate::{combat::Combat, script::ctf::nav::Route, targets::Actor};

// Recheck a stalled route from the actor's actual position. Short interior
// links sometimes require going through the room centre before a portal.
#[derive(Default)]
pub(super) struct Steering {
    route: Route,
    waypoint: Option<V>,
    via: Option<V>,
    crossing: Option<(V, V, V)>,
    anchor: V,
    since: f32,
    next_probe: f32,
    side: f32,
}
impl Steering {
    fn stalled(&mut self, now: f32, feet: V, (point, tolerance): (V, f32)) -> bool {
        if self.waypoint != Some(point) {
            self.waypoint = Some(point);
            self.via = None;
            self.anchor = feet;
            self.since = now;
        }
        if self.via.is_some_and(|p| (p - feet).length() < 0.4) {
            self.via = None;
        }
        if (point - self.anchor).length() - (point - feet).length() > 0.5
            || (point - feet).length() <= tolerance
        {
            self.anchor = feet;
            self.since = now;
        }
        if now - self.since < 1500. {
            return false;
        }
        self.since = now;
        true
    }

    pub(super) fn steer(
        &mut self,
        state: &World,
        client: u32,
        c: &mut Combat,
        actor: Actor,
        world: &crate::collision::World,
        destination: Option<V>,
    ) -> Option<(V, f32)> {
        if let (Some(p), Some(graph)) = (destination, &state.graph) {
            let goal = match self.crossing {
                Some((target, start, end)) if target == p && end.2 < start.2 => (start, 0.2),
                _ => (p, state.ai_clients[&client].tolerance),
            };
            let up = crate::collision::UP * actor.half.2;
            let feet = actor.center - up;
            let profile = &c.settings.damage.profiles[actor.armour];
            let mut next = self
                .route
                .steer(graph, actor, goal, world, &c.settings.damage);
            if let Some((target, start, end)) = self.crossing {
                if target != p || (feet - end).length() < 2. {
                    *self = Default::default();
                } else if (feet - start).length() > 1. {
                    if end.2 >= start.2 {
                        next = (start, 0.2);
                    }
                } else if let Some(jump) = flight::landing(world, profile, actor.center, end + up) {
                    if c.range.start_jump(
                        state.ai_clients[&client].slot,
                        jump.velocity,
                        jump.burn,
                        jump.energy,
                    ) {
                        *self = Default::default();
                        next = (end, 0.2);
                    } else {
                        return None;
                    }
                } else {
                    self.crossing = None;
                }
            }
            if c.range.at_rest(state.ai_clients[&client].slot)
                && self.stalled(state.now, feet, next)
            {
                // A long link can have several lips. Try a shorter landing
                // along it when a single flight cannot reach the next node.
                let delta = next.0 - feet;
                let level_link = delta.length() > 4. && delta.2.abs() < 2.;
                let fractions: &[f32] = if level_link {
                    &[1., 0.75, 0.5, 0.25]
                } else {
                    &[1.]
                };
                if let Some(jump) = fractions.iter().find_map(|&fraction| {
                    let preview = if level_link {
                        flight::short_hop
                    } else {
                        flight::landing
                    };
                    preview(
                        world,
                        profile,
                        actor.center,
                        actor.center + delta * fraction,
                    )
                }) {
                    if c.range.start_jump(
                        state.ai_clients[&client].slot,
                        jump.velocity,
                        jump.burn,
                        jump.energy,
                    ) {
                        return Some(next);
                    }
                    return None;
                }
                self.route = Route::default();
                next = self
                    .route
                    .steer(graph, actor, goal, world, &c.settings.damage);
                let exiting = next.0 .2 < feet.2 - 6.;
                if exiting || p.2 - feet.2 > 6. {
                    self.crossing = graph
                        .jet_crossing(feet, p, exiting, |start, end| {
                            flight::landing(world, profile, start + up, end + up).is_some()
                        })
                        .map(|(start, end)| (p, start, end));
                } else {
                    let can_cross = |a, b| {
                        crate::targets::can_cross(world, &c.settings.damage, actor.armour, a, b)
                    };
                    for point in graph.nearby(feet, next.0).into_iter().take(6) {
                        if (point - next.0).length() <= 0.4 || !can_cross(point, next.0) {
                            continue;
                        }
                        if can_cross(feet, point) {
                            self.via = Some(point);
                            break;
                        }
                        if let Some(jump) = flight::plan(world, profile, actor.center, point + up) {
                            if c.range.start_jump(
                                state.ai_clients[&client].slot,
                                jump.velocity,
                                jump.burn,
                                jump.energy,
                            ) {
                                self.via = Some(point);
                                break;
                            }
                        }
                    }
                }
            }
            Some(self.via.map_or(next, |point| (point, 0.2)))
        } else if let Some(point) = destination {
            let agent = &state.ai_clients[&client];
            let up = crate::collision::UP;
            let feet = actor.center - up * actor.half.2;
            let delta = point - feet;
            let distance = delta.0.hypot(delta.1);
            let rest = c.range.at_rest(agent.slot);
            let blocked = rest && self.stalled(state.now, feet, (point, agent.tolerance));
            // Without authored navigation, follow terrain instead of aiming
            // at the final elevation from across a valley.
            if rest
                && state.now >= self.next_probe
                && (blocked || (distance < 50. && delta.2 > 4. && self.via.is_none()))
            {
                self.next_probe = state.now + 1500.;
                let profile = &c.settings.damage.profiles[actor.armour];
                if let Some(jump) = flight::plan(world, profile, actor.center, point) {
                    self.via = None;
                    return c
                        .range
                        .start_jump(agent.slot, jump.velocity, jump.burn, jump.energy)
                        .then_some((point, agent.tolerance));
                }
                if delta.2 > 4. && distance < 50. {
                    self.via = flight::approach(world, profile, actor.center, point)
                        .filter(|p| (*p - feet).length() > 1.);
                }
                if blocked && distance > 0.01 {
                    self.side = if self.side == 0. { 1. } else { -self.side };
                    if let Some(jump) =
                        flight::depart(world, profile, actor.center, point, self.side)
                    {
                        self.via = None;
                        return c
                            .range
                            .start_jump(agent.slot, jump.velocity, jump.burn, jump.energy)
                            .then_some((point, agent.tolerance));
                    }
                }
            }
            if let Some(p) = self.via {
                return Some((p, 0.3));
            }
            if distance > 8. && delta.2 > 6. {
                return Some((V(point.0, point.1, feet.2), agent.tolerance));
            }
            Some((point, agent.tolerance))
        } else {
            *self = Default::default();
            None
        }
    }
}

// On uncharted terrain the straight-line distance is provisional. Report a
// failed route to getPathDistance when repeated detours make no progress.
// The task script decides whether to retry or select a different object.
#[derive(Clone, Default)]
pub(super) struct Travel {
    best: Option<(V, f32, f32)>,
    failure: Option<(V, V, f32)>,
}
impl Travel {
    pub fn observe(&mut self, now: f32, feet: V, goal: Option<V>, tolerance: f32) {
        let Some(point) = goal else {
            self.best = None;
            return;
        };
        let distance = (point - feet).length();
        if distance <= tolerance {
            self.best = None;
            if self.failure.is_some_and(|(_, p, _)| p == point) {
                self.failure = None;
            }
            return;
        }
        if let Some((p, best, since)) = self.best {
            if p == point && distance + 0.5 >= best {
                if now - since >= 15000. {
                    self.failure = Some((feet, p, now + 30000.));
                    self.best = None;
                }
                return;
            }
        }
        self.best = Some((point, distance, now));
    }
    pub fn failed(&self, now: f32, feet: V, goal: V) -> bool {
        self.failure.is_some_and(|(from, p, until)| {
            now < until && p == goal && (feet - from).length() < 40.
        })
    }
}
#[test]
fn only_repeated_stalls_reject_a_local_route() {
    let mut travel = Travel::default();
    let target = V(0., 0., 20.);
    let from = V::default();
    travel.observe(0., from, Some(target), 1.);
    travel.observe(12000., V(0., 0., 5.), Some(target), 1.);
    travel.observe(16000., from, Some(target), 1.);
    assert!(!travel.failed(16000., from, target));
    travel.observe(28000., from, Some(target), 1.);
    assert!(travel.failed(28000., from, target));
    assert!(!travel.failed(28000., from, target + V(2., 0., 0.)));
    assert!(!travel.failed(28000., V(50., 0., 0.), target));
    assert!(!travel.failed(59000., from, target));
}
