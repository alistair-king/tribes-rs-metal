//! Linear projectiles from mounted weapons.
use super::{rotated, Combat, V};
use crate::combat::{Hit, TracerSegment, Water, World};
use crate::settings::{shield::SHRIKE, Bolt as Spec};

enum Source {
    Vehicle(usize),
    Turret(u32, u8, usize),
}
pub(in crate::combat) struct Bolt {
    source: Source,
    pub(super) spec: Spec,
    pub(super) impact: bool,
    pub(super) position: V,
    direction: V,
    inherited: V,
    life: f32,
    segment: TracerSegment,
}

fn travel(water: Water, p: V, dir: V, inherited: V, dt: f32, spec: Spec) -> V {
    let wet = water.submerged(p) || (water.on_surface(p) && (dir.2 * spec.dry + inherited.2) < 0.);
    let (speed, next) = if wet {
        (spec.wet, spec.dry)
    } else {
        (spec.dry, spec.wet)
    };
    let delta = (dir * speed + inherited) * dt;
    if let Some(q) = water.crossing(p, delta).filter(|q| p.2 != q.2) {
        let left = dt * (1. - (q.2 - p.2) / delta.2);
        return (q - p) + (dir * next + inherited) * left;
    }
    delta
}
impl Combat {
    pub(crate) fn turret_sound(&mut self, id: u32, voice: u32, at: V) {
        self.turret_sounds.insert(id, (voice, at));
    }
    pub(crate) fn turret_bolt(
        &mut self,
        id: u32,
        team: u8,
        position: V,
        direction: V,
        barrel: &crate::settings::turret::Barrel,
    ) {
        let spec = barrel.bolt;
        self.bolts.push(Bolt {
            source: Source::Turret(id, team, barrel.slot),
            spec,
            impact: false,
            position,
            direction,
            inherited: V::default(),
            life: spec.life,
            segment: Default::default(),
        });
    }
    pub(crate) fn bolt_audio(&self, eye: V, right: V) -> (u32, [f32; 2]) {
        let mut voice = self.settings.shrike.flight;
        let mut mix = [0.; 2];
        for b in self
            .bolts
            .iter()
            .filter(|b| b.life > 0. && b.spec.flight != 0)
        {
            let d = b.position - eye;
            let gain = self.settings.sounds[b.spec.flight as usize - 1].gain(d.length());
            if gain > mix[0] {
                voice = b.spec.flight;
                mix = [gain, crate::combat::stereo_pan(d, right)];
            }
        }
        (voice, mix)
    }

    pub(crate) fn bolt_segment(&self, i: usize) -> [f32; 8] {
        self.bolts.get(i).map_or([0.; 8], |b| b.segment.0)
    }
    pub(in crate::combat) fn step_bolts(
        &mut self,
        world: &World,
        dt: f32,
        eye: V,
        velocity: &mut V,
    ) {
        let half = self.player_size() * 0.5;
        let player = (
            eye + crate::collision::UP * (half.2 - self.eye_height()),
            half,
        );
        let spec = self.settings.shrike;
        for smoke in &mut self.bolt_hits {
            smoke.age(dt);
        }
        let mut bolts = std::mem::take(&mut self.bolts);
        for (source, body) in self.tracking.vehicles.iter_mut().enumerate() {
            for shot in body.shots.drain(..) {
                let world_vector = |[x, y, z]: [f32; 3]| rotated(body.rotation, V(x, y, z));
                bolts.push(Bolt {
                    source: Source::Vehicle(source),
                    spec,
                    impact: false,
                    position: body.origin + world_vector(shot.offset),
                    direction: world_vector(shot.direction),
                    inherited: body.motion.velocity * spec.inherit,
                    life: spec.life,
                    segment: Default::default(),
                });
            }
        }
        bolts.retain_mut(|b| {
            if b.life <= 0. {
                b.segment.fade(dt);
                return b.segment.0[3] > 0.;
            }
            let spec = b.spec;
            let from = b.position;
            let elapsed = dt.min(b.life);
            let mut surface = None;
            let delta = if spec.wet < 0. {
                let delta = b.direction * (spec.dry * elapsed);
                surface = if self.water.submerged(from) {
                    Some(from)
                } else if delta.2 < 0. {
                    self.water.crossing(from, delta)
                } else {
                    None
                };
                surface.map_or(delta, |p| p - from)
            } else {
                travel(self.water, from, b.direction, b.inherited, elapsed, spec)
            };
            let (hit, slot) = match b.source {
                Source::Vehicle(source) => (self.mounted_sweep(world, from, delta, source), SHRIKE),
                Source::Turret(_, _, slot) => (
                    self.sweep(
                        world,
                        from,
                        delta,
                        None,
                        (self.status.health > 0.).then_some(player),
                    ),
                    slot,
                ),
            };
            if let Source::Turret(
                id,
                team,
                crate::settings::shield::TURRET_PLASMA | crate::settings::shield::LANDSPIKE,
            ) = b.source
            {
                if let Some(point) = hit.as_ref().map(|h| h.point).or(surface) {
                    b.position = point;
                    b.life = 0.;
                    b.impact = true;
                    let cover = hit.as_ref().map_or(V::default(), |h| h.normal * 0.01);
                    self.turret_blast(world, eye, velocity, (id, team, slot), point, cover);
                } else {
                    b.position = from + delta;
                    b.life -= dt;
                }
            } else if let Some(hit) = hit {
                b.position = hit.point;
                b.impact = true;
                if let Some(fx) = self
                    .settings
                    .shrike_burst
                    .as_ref()
                    .filter(|_| slot == SHRIKE)
                {
                    self.bolt_hits[self.water.submerged(hit.point) as usize]
                        .burst(fx, hit.point, hit.normal);
                }
                b.life = 0.;
                let speed = if self.water.submerged(b.position) {
                    spec.wet
                } else {
                    spec.dry
                };
                let remaining = |c: &Combat| {
                    hit.target
                        .map_or(c.status.health, |i| 1. - c.range.damage_fraction(i))
                };
                let before = remaining(self);
                self.direct_hit(
                    world,
                    &hit,
                    Hit {
                        slot,
                        owner: match b.source {
                            Source::Turret(_, team, _) => Some(Hit::turret_owner(team)),
                            Source::Vehicle(_) => None,
                        },
                        point: b.position,
                        amount: spec.damage,
                        momentum: b.direction * speed + b.inherited,
                    },
                );
                if let Source::Turret(id, _, _) = b.source {
                    if (hit.player || hit.target.is_some()) && remaining(self) < before {
                        self.turret_hits.push((
                            id,
                            hit.target,
                            self.settings.damage.armour.kinds[slot],
                        ));
                    }
                }
            } else {
                b.position = from + delta;
                b.life -= dt;
            }
            let (style, length) = match slot {
                SHRIKE => (6., self.settings.shrike_tracer.length),
                crate::settings::shield::TURRET_PLASMA => (9., self.settings.turret_plasma.width),
                crate::settings::shield::LANDSPIKE | crate::settings::shield::SPIDER => self
                    .settings
                    .deployed_bolt_style(slot == crate::settings::shield::LANDSPIKE),
                crate::settings::shield::AA => (8., self.settings.aa_tracer.length),
                _ => (7., self.settings.sentry_flare.width),
            };
            b.segment.advance(from, b.position, length);
            b.segment.0[7] = style;
            true
        });
        self.bolts = bolts;
    }
}

#[test]
fn crossing_uses_only_remaining_time_in_second_medium() {
    let w = Water {
        width: 10.,
        height: 10.,
        ..Default::default()
    };
    let spec = Spec {
        dry: 20.,
        wet: 5.,
        ..Default::default()
    };
    let up = crate::collision::UP;
    // Descending hull crosses half way through the step, firing horizontally.
    assert_eq!(
        travel(w, up, V(1., 0., 0.), V(0., 3., -2.), 1., spec),
        V(12.5, 3., -2.)
    );
    assert_eq!(
        travel(w, up * 10., up * -1., V::default(), 1., spec).2,
        -12.5
    );
    assert_eq!(travel(w, up * (-2.5), up, V::default(), 1., spec).2, 12.5);
    assert_eq!(
        travel(w, V::default(), up * (-1.), V::default(), 1., spec).2,
        -5.
    );
}

#[test]
#[ignore = "requires local installer"]
fn turret_plasma() {
    use crate::collision::UP;
    let (_, settings) =
        crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    let barrel = settings
        .turret_images
        .iter()
        .find(|b| b.slot == crate::settings::shield::TURRET_PLASMA)
        .unwrap();
    let (_, blast) = barrel.explosion.as_ref().unwrap();
    assert_eq!((blast.radius, blast.damage, blast.kick), (10., 0.5, 500.));
    let scene = World::empty();
    for distance in [3., 13.] {
        let mut c = Combat::new(
            Water {
                width: 50.,
                height: 50.,
                ..Default::default()
            },
            settings.clone(),
        );
        let origin = V(10., 10., 1.);
        let eye = V(10. + distance, 10., c.eye_height());
        let start = c.status.health;
        let mut velocity = V::default();
        c.turret_bolt(99, 2, origin, UP * -1., barrel);
        c.step_bolts(&scene, 0.008, eye, &mut velocity);
        assert_eq!(c.bolt_segment(0)[7], 9.);
        assert!(!c.bolts[0].impact);
        c.step_bolts(&scene, 0.032, eye, &mut velocity);
        assert_eq!(c.bolts[0].position, V(10., 10., 0.));
        assert!(c.bolts[0].impact);
        assert_eq!(c.status.health < start, distance < blast.radius);
        assert_eq!(velocity.0 > 0., distance < blast.radius);
        assert_eq!(c.turret_hits.len(), usize::from(distance < blast.radius));
        assert!(!c.callback_error);
    }
}
