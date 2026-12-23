//! Offline sensor hulls use the same mounting rotation as dropVertex.
use super::{Combat, World, UP, V};
use crate::script::events::{Action, Events};
use crate::settings::static_damage::{Change, Condition, State};
use crate::{
    settings::sensor::Hull,
    targets::{intersect, Contact},
};

pub(crate) struct Sensor {
    pub team: u8,
    pub point: V,
    pub normal: V,
    pub age: u64,
    state: State,
    pub recent: f32,
    pub events: Events,
    pub fade_ms: u32,
    pub hull: Hull,
    axes: [V; 3],
}

impl Sensor {
    pub fn new(point: V, normal: V, hull: Hull) -> Self {
        let axis = UP.cross(normal);
        let sine = axis.length();
        let axis = if sine > 0.00001 {
            axis * (1. / sine)
        } else {
            V(1., 0., 0.)
        };
        let turn =
            |v: V| v * normal.2 + axis.cross(v) * sine + axis * (axis.dot(v) * (1. - normal.2));
        Self {
            team: 0,
            point,
            normal,
            hull,
            age: 0,
            state: State::default(),
            recent: 0.,
            events: Events::default(),
            fade_ms: 0,
            axes: [turn(V(1., 0., 0.)), turn(V(0., 1., 0.)), normal],
        }
    }
    pub(super) fn local(&self, v: V) -> V {
        V(
            v.dot(self.axes[0]),
            v.dot(self.axes[1]),
            v.dot(self.axes[2]),
        )
    }
    fn rotate(&self, v: V) -> V {
        self.axes[0] * v.0 + self.axes[1] * v.1 + self.axes[2] * v.2
    }
    pub(super) fn center(&self) -> V {
        self.point + self.rotate(self.hull.center)
    }
    pub fn enabled(&self) -> bool {
        self.state.condition == Condition::Enabled
    }
    pub fn intact(&self) -> bool {
        self.state.condition != Condition::Destroyed
    }
    pub fn damage_level(&self) -> f32 {
        self.state.damage
    }
    pub fn fraction(&self) -> f32 {
        1. - self.state.damage / self.hull.destroyed
    }
    pub fn hit(&mut self, hit: super::Hit, time: u32) {
        if !self.intact() {
            return;
        }
        match self
            .hull
            .rules
            .update(self.state, self.center(), Some(1), Change::Hit(hit), time)
        {
            Ok(state) => {
                self.state = state;
                self.recent = 2.;
            }
            Err(e) => eprintln!("sensor hit: {e}"),
        }
    }
    pub fn repair(&mut self, amount: f32) -> Option<f32> {
        if !self.intact() || self.state.damage <= 0. {
            return None;
        }
        self.state = self
            .hull
            .rules
            .update(
                self.state,
                self.center(),
                Some(1),
                Change::Repair(amount),
                0,
            )
            .map_err(|e| eprintln!("sensor repair: {e}"))
            .ok()?;
        self.recent = 0.;
        Some(self.fraction())
    }
}

impl Combat {
    pub(crate) fn sweep(
        &self,
        world: &World,
        origin: V,
        delta: V,
        owner: Option<usize>,
        player: Option<(V, V)>,
    ) -> Option<Contact> {
        let hit = self.range.sweep(world, origin, delta, owner, player);
        self.sensor_sweep(origin, delta, hit, u32::MAX, None)
    }
    pub(crate) fn ray_cast(
        &self,
        world: &World,
        origin: V,
        delta: V,
        mask: u32,
    ) -> Option<Contact> {
        self.ray_cast_from(world, origin, delta, mask, None)
    }
    pub(crate) fn ray_cast_from(
        &self,
        world: &World,
        origin: V,
        delta: V,
        mask: u32,
        source: Option<usize>,
    ) -> Option<Contact> {
        let hit = self
            .range
            .sweep_masked(world, origin, delta, source, None, mask);
        self.sensor_sweep(origin, delta, hit, mask, None)
    }
    pub(super) fn mounted_sweep(
        &self,
        world: &World,
        origin: V,
        delta: V,
        source: usize,
    ) -> Option<Contact> {
        let hit = self.range.sweep(world, origin, delta, None, None);
        self.sensor_sweep(origin, delta, hit, u32::MAX, Some(source))
    }
    fn sensor_sweep(
        &self,
        origin: V,
        delta: V,
        mut hit: Option<Contact>,
        mask: u32,
        source: Option<usize>,
    ) -> Option<Contact> {
        let mut nearest = hit
            .as_ref()
            .map_or(f32::INFINITY, |h| (h.point - origin).length());
        if mask & crate::collision::VEHICLE_MASK != 0 {
            for (i, body) in self.tracking.vehicles.iter().enumerate() {
                if Some(i) == source {
                    continue;
                }
                if let Some((t, normal)) = body.intersect(origin, delta) {
                    let distance = t * delta.length();
                    if distance < nearest {
                        nearest = distance;
                        hit = Some(Contact {
                            vehicle: Some(i),
                            point: origin + delta * t,
                            normal,
                            generator: 0,
                            player: false,
                            target: None,
                            sensor: None,
                            fixture: None,
                            camera: None,
                            item: None,
                        });
                    }
                }
            }
        }
        {
            for (i, body) in self.fixtures.iter().enumerate() {
                if body.station().is_some() {
                    continue;
                }
                let kind = if body.sensor() {
                    crate::collision::STATIC
                } else {
                    crate::collision::TURRET_MASK
                };
                if mask & kind == 0 {
                    continue;
                }
                if let Some((t, normal)) = body.cast(origin, delta) {
                    let distance = t * delta.length();
                    if distance < nearest {
                        nearest = distance;
                        hit = Some(Contact {
                            fixture: Some(i),
                            vehicle: None,
                            point: origin + delta * t,
                            normal,
                            generator: 0,
                            player: false,
                            target: None,
                            sensor: None,
                            camera: None,
                            item: None,
                        });
                    }
                }
            }
        }
        let sensors = self
            .sensors
            .iter()
            .enumerate()
            .filter(|_| mask & crate::collision::STATIC != 0)
            .flat_map(|(k, group)| {
                group
                    .iter()
                    .enumerate()
                    .map(move |(i, s)| (Some((k, i)), None, s))
            });
        let cameras = self
            .grenades
            .cameras
            .iter()
            .enumerate()
            .filter(|_| mask & crate::collision::TURRET_MASK != 0)
            .map(|(i, c)| (None, Some(i), &c.body));
        for (sensor, camera, s) in sensors.chain(cameras) {
            if !s.intact() {
                continue;
            }
            if let Some((t, n)) = intersect(
                s.hull.center,
                s.hull.half,
                s.local(origin - s.point),
                s.local(delta),
            ) {
                let distance = t * delta.length();
                if distance < nearest {
                    nearest = distance;
                    hit = Some(Contact {
                        vehicle: None,
                        point: origin + delta * t,
                        normal: s.rotate(n),
                        generator: 0,
                        player: false,
                        target: None,
                        sensor,
                        fixture: None,
                        camera,
                        item: None,
                    });
                }
            }
        }
        let items = crate::collision::ITEM_MASK | crate::collision::DAMAGEABLE_ITEM_MASK;
        if mask & (items | crate::collision::STATIC) != 0 {
            for (i, center, half) in self.item_boxes() {
                let class = if matches!(i, crate::targets::DamageableItem::Beacon(_)) {
                    crate::collision::STATIC
                } else {
                    items
                };
                if mask & class == 0 {
                    continue;
                }
                if let Some((t, normal)) = intersect(center, half, origin, delta) {
                    let distance = t * delta.length();
                    if distance < nearest {
                        nearest = distance;
                        hit = Some(Contact {
                            vehicle: None,
                            point: origin + delta * t,
                            normal,
                            generator: 0,
                            player: false,
                            target: None,
                            sensor: None,
                            fixture: None,
                            camera: None,
                            item: Some(i),
                        });
                    }
                }
            }
        }
        hit
    }

    pub(super) fn advance_sensors(&mut self, elapsed: u32) {
        for group in &mut self.sensors {
            group.retain_mut(|s| {
                if s.events.next().is_some() {
                    return !s.events.advance(elapsed).any(|a| a == Action::Delete);
                }
                if s.enabled() {
                    s.age += u64::from(elapsed);
                }
                s.recent = (s.recent - elapsed as f32 * 0.001).max(0.);
                true
            });
        }
    }

    pub(super) fn sensor_explosions(&mut self, eye: V) {
        let mut explode = |p: V| {
            let Some(fx) = &self.settings.sensor_fx else {
                return;
            };

            let gain = fx.sound.gain((p - eye).length());
            if gain > self.sensor_gain {
                self.sensor_gain = gain;
                self.sensor_origin = Some(p);
            }
            let slot = self.status.effects[32..]
                .iter_mut()
                .max_by(|a, b| a[3].total_cmp(&b[3]))
                .unwrap();
            *slot = [
                p.0,
                p.1,
                p.2,
                -fx.duration,
                fx.duration,
                fx.size[0],
                fx.size[1],
                7.,
            ];
        };
        for b in &mut self.beacons.objects {
            if std::mem::take(&mut b.explode) {
                explode(b.body.center())
            }
        }
        for (kind, group) in self.sensors.iter_mut().enumerate() {
            let mut counts = [0u32; 256];
            for sensor in group.iter().filter(|s| s.events.next().is_none()) {
                counts[sensor.team as usize] += 1;
            }
            for s in group {
                if s.intact() || s.events.next().is_some() {
                    continue;
                }
                if let Some(scripts) = &self.settings.equipment {
                    let count = &mut counts[s.team as usize];
                    match scripts.deleted(kind, *count, s.team) {
                        Ok(events) => {
                            s.events = events;
                            *count -= 1;
                        }
                        Err(e) => {
                            eprintln!("Sensor destruction failed: {e}");
                        }
                    }
                }
                if s.events.next().is_none() {
                    s.events
                        .schedule(s.hull.delete_ms as f32, Action::Delete)
                        .expect("validated sensor lifetime");
                }
                s.fade_ms = s.events.remaining().unwrap();
                explode(s.center());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::{Shot, Weapon};

    #[test]
    fn rotated_hull_blocks_shots_but_cover_stops_blast_and_repair() {
        let mut c = Combat::new(Default::default(), crate::settings::baseline());
        let hull = Hull {
            center: UP * 0.45,
            half: V(0.2, 0.2, 0.45),
            rules: crate::settings::static_damage::Rules::fixture(false),
            destroyed: 0.6,
            delete_ms: 500,
        };
        c.sensors[0].push(Sensor::new(V(4., 0., 1.), V(-1., 0., 0.), hull));
        let mut w = World::empty();
        let ray = V(6., 0., 0.);
        let hit = c.sweep(&w, UP, ray, None, None).unwrap();
        assert_eq!(hit.sensor, Some((0, 0)));
        assert!((hit.point.0 - 3.1).abs() < 0.001);
        assert!(hit.normal.0 < -0.99);
        w.insert(V(2., -5., 0.), V(2., 5., 0.), V(2., 0., 5.));
        assert!(c.sweep(&w, UP, ray, None, None).unwrap().sensor.is_none());
        c.test_blast(
            &w,
            crate::combat::Weapon::Disc,
            UP,
            crate::settings::Blast {
                damage: 1.,
                radius: 10.,
                kick: 0.,
            },
        );
        assert_eq!(c.sensors[0][0].state.damage, 0.);
        c.shots[0] = Some(Shot {
            reflected: false,
            position: V(2.5, 0., 1.),
            velocity: ray * 70.,
            owner: None,
            life: 1.,
            weapon: Weapon::Chain,
        });
        c.tick(0.008, &w, UP, &mut V::default(), UP);
        assert_eq!(c.sensors[0][0].state.damage, c.settings.damage.bullet);
    }
}
