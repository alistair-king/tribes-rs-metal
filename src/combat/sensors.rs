//! Offline sensor hulls use the same mounting rotation as dropVertex.
use super::{Blast, Combat, World, UP, V};
use crate::{
    settings::sensor::Hull,
    targets::{intersect, Contact},
};

pub(crate) struct Sensor {
    pub point: V,
    pub normal: V,
    pub age: u64,
    pub damage: f32,
    pub recent: f32,
    pub delete_in: Option<u32>,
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
            point,
            normal,
            hull,
            age: 0,
            damage: 0.,
            recent: 0.,
            delete_in: None,
            axes: [turn(V(1., 0., 0.)), turn(V(0., 1., 0.)), normal],
        }
    }
    fn local(&self, v: V) -> V {
        V(
            v.dot(self.axes[0]),
            v.dot(self.axes[1]),
            v.dot(self.axes[2]),
        )
    }
    fn rotate(&self, v: V) -> V {
        self.axes[0] * v.0 + self.axes[1] * v.1 + self.axes[2] * v.2
    }
    fn center(&self) -> V {
        self.point + self.rotate(self.hull.center)
    }
    pub fn enabled(&self) -> bool {
        self.damage < self.hull.disabled
    }
    pub fn intact(&self) -> bool {
        self.damage < self.hull.destroyed
    }
    pub fn fraction(&self) -> f32 {
        1. - self.damage / self.hull.destroyed
    }
    pub fn hit(&mut self, source: usize, amount: f32) {
        if !self.intact() || amount <= 0. {
            return;
        }
        self.damage = (self.damage + self.hull.scale[source] * amount).min(self.hull.destroyed);
        self.recent = 2.;
    }
    pub fn repair(&mut self, amount: f32) -> Option<f32> {
        if !self.intact() || self.damage <= 0. {
            return None;
        }
        self.damage = (self.damage - amount).max(0.);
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
        let mut hit = self.range.sweep(world, origin, delta, owner, player);
        let mut nearest = hit
            .as_ref()
            .map_or(f32::INFINITY, |h| (h.point - origin).length());
        for (k, group) in self.sensors.iter().enumerate() {
            for (i, s) in group.iter().enumerate() {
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
                            point: origin + delta * t,
                            normal: s.rotate(n),
                            generator: 0,
                            player: false,
                            target: None,
                            sensor: Some((k, i)),
                        });
                    }
                }
            }
        }
        hit
    }

    pub(super) fn blast_sensors(
        &mut self,
        world: &World,
        point: V,
        blast: Blast,
        source: usize,
        ignore: u8,
    ) {
        for s in self.sensors.iter_mut().flatten().filter(|s| s.intact()) {
            let d = s.center() - point;
            let local = s.local(d);
            let h = s.hull.half;
            let distance = V(
                (local.0.abs() - h.0).max(0.),
                (local.1.abs() - h.1).max(0.),
                (local.2.abs() - h.2).max(0.),
            )
            .length();
            if distance <= blast.radius && world.cast_except(point, d * 0.999, ignore).is_none() {
                if let Some(amount) =
                    self.settings
                        .damage
                        .amount(distance, blast.radius, blast.damage)
                {
                    s.hit(source, amount);
                }
            }
        }
    }

    pub(super) fn advance_sensors(&mut self, elapsed: u32) {
        for group in &mut self.sensors {
            group.retain_mut(|s| {
                if let Some(ms) = &mut s.delete_in {
                    *ms = ms.saturating_sub(elapsed);
                    return *ms > 0;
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
        for s in self.sensors.iter_mut().flatten() {
            if s.intact() || s.delete_in.is_some() {
                continue;
            }
            s.delete_in = Some(s.hull.delete_ms);
            let Some(fx) = &self.settings.sensor_fx else {
                continue;
            };
            let p = s.center();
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
            scale: [1.; 5],
            disabled: 0.4,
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
        c.blast_sensors(
            &w,
            UP,
            Blast {
                damage: 1.,
                radius: 10.,
                kick: 0.,
            },
            0,
            0,
        );
        assert_eq!(c.sensors[0][0].damage, 0.);
        c.shots[0] = Some(Shot {
            position: V(2.5, 0., 1.),
            velocity: ray * 70.,
            owner: None,
            life: 1.,
            weapon: Weapon::Chain,
        });
        c.tick(0.008, &w, UP, &mut V::default(), UP);
        assert_eq!(c.sensors[0][0].damage, c.settings.damage.bullet);
    }
}
