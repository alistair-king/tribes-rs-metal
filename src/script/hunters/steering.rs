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
    climb: Option<(V, V, V)>,
    anchor: V,
    since: f32,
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
        if (feet - self.anchor).length() > 0.5 || (point - feet).length() <= tolerance {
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
        c: &mut Combat,
        actor: Actor,
        world: &crate::collision::World,
        destination: Option<V>,
    ) -> Option<(V, f32)> {
        if let (Some(p), Some(graph)) = (destination, &state.graph) {
            let goal = (p, state.tolerance);
            let up = crate::collision::UP * actor.half.2;
            let feet = actor.center - up;
            let profile = &c.settings.damage.profiles[actor.armour];
            let mut next = self
                .route
                .steer(graph, actor, goal, world, &c.settings.damage);
            if let Some((target, start, end)) = self.climb {
                if target != p || (feet - end).length() < 2. {
                    *self = Default::default();
                } else if (feet - start).length() > 1. {
                    next = (start, 0.2);
                } else if let Some(jump) = flight::landing(world, profile, actor.center, end + up) {
                    if c.range.start_jump(0, jump.velocity, jump.burn, jump.energy) {
                        *self = Default::default();
                        next = (end, 0.2);
                    } else {
                        return None;
                    }
                } else {
                    self.climb = None;
                }
            }
            if self.stalled(state.now, feet, next) && c.range.at_rest(0) {
                self.route = Route::default();
                next = self
                    .route
                    .steer(graph, actor, goal, world, &c.settings.damage);
                if p.2 - feet.2 > 6. {
                    self.climb = graph
                        .climb(feet, p, |start, end| {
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
                            if c.range.start_jump(0, jump.velocity, jump.burn, jump.energy) {
                                self.via = Some(point);
                                break;
                            }
                        }
                    }
                }
            }
            Some(self.via.map_or(next, |point| (point, 0.2)))
        } else {
            *self = Default::default();
            destination.map(|p| (p, state.tolerance))
        }
    }
}
