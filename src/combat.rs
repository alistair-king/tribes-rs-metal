// Offline weapons. Native integration, spread and blast falloff are provisional.
use crate::collision::{World, UP, V};

const MAX_HEALTH: f32 = 0.66;
pub const FIRE: u32 = 1;
pub const RELOAD: u32 = 2;
pub const IMPACT: u32 = 4;
pub const EMPTY: u32 = 8;
pub const DEATH: u32 = 16;
pub const LAND: u32 = 32;
pub const WET_IMPACT: u32 = 64;

#[derive(Clone, Copy, Default)]
pub(crate) struct Water {
    x: f32,
    y: f32,
    z: f32,
    width: f32,
    height: f32,
}
impl Water {
    pub fn from_environment(env: crate::Environment) -> Self {
        let [x, y, z, _] = env.water;
        Self {
            x,
            y,
            z,
            width: env.extent[0],
            height: env.extent[1],
        }
    }
    fn covers(self, p: V) -> bool {
        self.width > 0.
            && (self.x..=self.x + self.width).contains(&p.0)
            && (self.y..=self.y + self.height).contains(&p.1)
    }
    fn crossing(self, p: V, delta: V) -> Option<V> {
        if self.width <= 0. || delta.2.abs() < 1e-6 {
            return None;
        }
        let t = (self.z - p.2) / delta.2;
        let q = p + delta * t;
        ((0.0..=1.).contains(&t) && self.covers(q)).then_some(q)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum Weapon {
    #[default]
    Disc,
    Chain,
    Grenade,
}
impl Weapon {
    pub fn cycle(self) -> f32 {
        match self {
            Self::Disc => 1.75,
            Self::Chain => 0.15,
            Self::Grenade => 0.9,
        }
    }
}
pub const SPIN_UP: u32 = 128;
pub const SPIN_DOWN: u32 = 256;
pub const BULLET_HIT: u32 = 512;
pub const GRENADE_HIT: u32 = 1024;
pub const WET_GRENADE: u32 = 2048;
const GRENADE_LIFE: f32 = 10.; // safety timeout for shots outside the map
#[derive(Clone, Copy, Debug)]
struct Shot {
    weapon: Weapon,
    position: V,
    velocity: V,
    life: f32,
}

// xyz + signed seconds remaining (negative for impacts), velocity + weapon ID.
pub type Effect = [f32; 8];
#[derive(Clone, Copy, Debug)]
pub struct Status {
    pub health: f32,
    pub weapon: Weapon,
    pub ammo: u32,
    pub cooldown: f32,
    pub angle: f32,
    pub respawn: f32,
    pub events: u32,
    pub effects: [Effect; 40],
}

pub(crate) struct Combat {
    pub status: Status,
    pub water: Water,
    shots: [Option<Shot>; 32],
    ammo: [u32; 3],
    timers: [f32; 3],
    equip: f32,
    winding: bool,
    spin: f32,
    seed: u32,
    trigger: bool,
    dry: bool,
}
impl Default for Combat {
    fn default() -> Self {
        let ammo = [15, 100, 10];
        Self {
            water: Water::default(),
            status: Status {
                health: MAX_HEALTH,
                weapon: Weapon::Disc,
                ammo: ammo[0],
                cooldown: 0.,
                angle: 0.,
                respawn: 0.,
                events: 0,
                effects: [[0.; 8]; 40],
            },
            shots: [None; 32],
            ammo,
            timers: [0.; 3],
            equip: 0.,
            winding: false,
            spin: 0.,
            seed: 12345,
            trigger: false,
            dry: false,
        }
    }
}
impl Combat {
    pub fn new(water: Water) -> Self {
        Self {
            water,
            ..Self::default()
        }
    }
    pub fn input(&mut self, fire: bool) {
        self.status.events = 0;
        self.hold(fire);
        if !fire {
            self.dry = false;
        }
    }
    pub fn hold(&mut self, fire: bool) {
        self.trigger |= fire;
    }
    pub fn select(&mut self, weapon: Weapon) {
        let s = &mut self.status;
        if weapon == s.weapon || s.health <= 0. {
            return;
        }
        if self.winding {
            s.events |= SPIN_DOWN;
        }
        self.winding = false;
        self.spin = 0.;
        self.dry = false;
        self.equip = 0.5;
        s.weapon = weapon;
        s.ammo = self.ammo[weapon as usize];
        s.cooldown = self.timers[weapon as usize];
    }
    pub fn damage(&mut self, amount: f32) {
        let s = &mut self.status;
        if s.health <= 0. {
            return;
        }
        s.health = (s.health - amount).max(0.);
        if s.health == 0. {
            s.respawn = 2.5;
            s.events |= DEATH;
        }
    }
    fn spread(&mut self, aim: V) -> V {
        // Deterministic cone for reproducible offline traces.
        let mut sample = || {
            self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
            self.seed as f32 / u32::MAX as f32
        };
        let (a, b) = (sample() * std::f32::consts::TAU).sin_cos();
        let radius = sample().sqrt() * 0.008;
        let right = if aim.2.abs() > 0.999 {
            V(1., 0., 0.)
        } else {
            aim.cross(UP)
        };
        let right = right * (1. / right.length());
        let dir = aim + (right * a + aim.cross(right) * b) * radius;
        dir * (1. / dir.length())
    }
    fn fire(&mut self, dt: f32, eye: V, velocity: V, aim: V) {
        let weapon = self.status.weapon;
        let i = weapon as usize;
        let trigger = std::mem::take(&mut self.trigger) && self.status.health > 0.;
        self.equip = (self.equip - dt).max(0.);
        for t in &mut self.timers {
            *t = (*t - dt).max(0.);
        }
        let s = &mut self.status;
        if weapon != Weapon::Chain && s.cooldown > 0.5 && self.timers[i] <= 0.5 && s.ammo > 0 {
            s.events |= RELOAD;
        }
        s.cooldown = self.timers[i];
        if self.equip > 0. {
            return;
        }
        if weapon == Weapon::Chain {
            let winding = trigger && s.ammo > 0;
            if winding != self.winding {
                s.events |= if winding { SPIN_UP } else { SPIN_DOWN };
                self.winding = winding;
                if winding {
                    self.spin = 0.;
                }
            }
            self.spin = (self.spin + if winding { dt * 2. } else { -dt }).clamp(0., 1.);
            s.angle = (s.angle + dt * 32. * self.spin) % std::f32::consts::TAU;
            if winding && self.spin < 1. {
                return;
            }
        }
        if !trigger || s.cooldown > 0. {
            return;
        }
        if s.ammo == 0 {
            if !self.dry {
                s.events |= EMPTY;
                self.dry = true;
            }
            return;
        }
        let wet = self.water.covers(eye) && eye.2 < self.water.z;
        let (velocity, life) = match weapon {
            Weapon::Disc => (aim * if wet { 50. } else { 90. } + velocity * 0.5, 5.),
            Weapon::Chain => (
                self.spread(aim) * if wet { 100. } else { 425. } + velocity,
                3.,
            ),
            Weapon::Grenade => (aim * 47. + velocity * 0.5, GRENADE_LIFE),
        };
        if let Some(slot) = self.shots.iter_mut().find(|p| p.is_none()) {
            *slot = Some(Shot {
                weapon,
                position: eye,
                velocity,
                life,
            });
            self.ammo[i] -= 1;
            self.timers[i] = weapon.cycle();
            self.status.ammo = self.ammo[i];
            self.status.cooldown = self.timers[i];
            self.status.events |= FIRE;
        }
    }

    pub fn tick(&mut self, dt: f32, world: &World, eye: V, velocity: &mut V, aim: V) {
        self.fire(dt, eye, *velocity, aim);
        for effect in &mut self.status.effects[32..] {
            effect[3] = (effect[3] + dt).min(0.);
        }
        for i in 0..self.shots.len() {
            let Some(mut d) = self.shots[i] else { continue };
            let mut impact = false;
            let mut wet = false;
            if d.weapon == Weapon::Grenade {
                d.velocity.2 -= 20. * dt;
            }
            let mut delta = d.velocity * dt.min(d.life);
            let mut solid = world.cast_normal(d.position, delta);
            let water = self.water.crossing(d.position, delta).filter(|q| {
                solid.is_none_or(|(p, _)| (*q - d.position).length() < (p - d.position).length())
            });
            // Split the sweep at the surface so the underwater portion travels
            // at the new speed, including when a tick ends exactly on the plane.
            if let Some(q) = water.filter(|_| d.weapon == Weapon::Chain) {
                let ratio = if delta.2 < 0. {
                    100. / 425.
                } else {
                    425. / 100.
                };
                if (d.position.2 - self.water.z) * delta.2 < 0. {
                    delta = (d.position + delta - q) * ratio;
                    d.velocity = d.velocity * ratio;
                    d.position = q;
                    solid = world.cast_normal(q, delta);
                }
            }
            d.life -= dt;
            if let Some(q) = water.filter(|_| d.weapon == Weapon::Disc) {
                if delta.2 < 0. && -delta.2 < delta.length() * 15f32.to_radians().sin() {
                    d.velocity.2 = -d.velocity.2;
                    d.position = q + UP * 0.001;
                } else {
                    wet = true;
                    impact = true;
                    d.position = q;
                }
            } else if let Some((point, n)) = solid {
                if d.weapon == Weapon::Grenade && d.life > GRENADE_LIFE - 1. {
                    d.velocity = d.velocity.planar(n) * 0.8 - n * (d.velocity.dot(n) * 0.35);
                    d.position = point + n * 0.002;
                } else {
                    impact = true;
                    d.position = point;
                }
            } else {
                d.position = d.position + delta;
            }
            let V(x, y, z) = d.position;
            let V(a, b, c) = d.velocity;
            if !impact && d.life > 0. {
                self.shots[i] = Some(d);
                self.status.effects[i] = [x, y, z, d.life, a, b, c, d.weapon as u32 as f32];
                continue;
            }
            self.shots[i] = None;
            self.status.effects[i] = [0.; 8];
            if !impact && d.weapon != Weapon::Disc {
                continue;
            }
            let slot = self.status.effects[32..]
                .iter_mut()
                .max_by(|a, b| a[3].total_cmp(&b[3]))
                .unwrap();
            *slot = [
                x,
                y,
                z,
                if d.weapon == Weapon::Chain {
                    -0.1
                } else {
                    -0.56
                },
                0.,
                0.,
                0.,
                d.weapon as u32 as f32,
            ];
            let (radius, damage, kick) = match d.weapon {
                Weapon::Chain => {
                    self.status.events |= BULLET_HIT;
                    continue;
                }
                Weapon::Disc => {
                    self.status.events |= if wet { WET_IMPACT } else { IMPACT };
                    (7.5, 0.5, 1750.)
                }
                Weapon::Grenade => {
                    self.status.events |= if self.water.covers(d.position) && z < self.water.z {
                        WET_GRENADE
                    } else {
                        GRENADE_HIT
                    };
                    (15., 0.4, 1500.)
                }
            };
            let away = eye - UP * 0.8 - d.position;
            let distance = away.length();
            let strength = (1. - distance / radius).clamp(0., 1.);
            if strength > 0. && world.cast(d.position + away * 0.01, away * 0.98).is_none() {
                self.damage(damage * strength);
                *velocity = *velocity + away * (strength * kick / 90. / distance.max(0.01));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const DT: f32 = 0.008;
    #[test]
    fn inherited_velocity_and_fire_cycle() {
        let world = World::empty();
        let mut c = Combat::default();
        let mut v = V(10., 0., 0.);
        c.input(true);
        c.tick(DT, &world, UP, &mut v, V(0., 1., 0.));
        assert_eq!(c.status.events, FIRE);
        assert_eq!(c.shots[0].unwrap().velocity, V(5., 90., 0.));
        let mut reloads = 0;
        for _ in 0..218 {
            c.input(true);
            c.tick(DT, &world, UP, &mut v, UP);
            if c.status.events & RELOAD != 0 {
                reloads += 1;
            }
        }
        assert_eq!(reloads, 1);
        assert_eq!(c.status.ammo, 14);
        c.input(true);
        c.tick(DT, &world, UP, &mut v, UP);
        assert_eq!(c.status.ammo, 13);
    }
    #[test]
    fn stops_at_empty_and_expires_old_discs() {
        let world = World::empty();
        let mut c = Combat::default();
        let mut empty = 0;
        for _ in 0..4000 {
            c.input(true);
            c.tick(DT, &world, UP, &mut V::default(), UP);
            if c.status.events & EMPTY != 0 {
                empty += 1;
            }
        }
        assert_eq!(c.status.ammo, 0);
        assert_eq!(empty, 1);
        assert!(c.shots.iter().all(Option::is_none));
    }
    #[test]
    fn shallow_water_skip_and_steep_impact() {
        let world = World::empty();
        let water = Water {
            x: -10.,
            y: -10.,
            width: 20.,
            height: 20.,
            z: 0.,
        };
        let mut c = Combat::new(water);
        c.input(true);
        c.tick(DT, &world, UP * 0.02, &mut V::default(), V(0.995, 0., -0.1));
        assert!(c.shots[0].unwrap().velocity.2 > 0.);
        assert_eq!(c.status.events, FIRE);
        let mut c = Combat::new(water);
        c.input(true);
        c.tick(DT, &world, UP * 0.5, &mut V::default(), UP * (-1.));
        assert_eq!(c.status.events, FIRE | WET_IMPACT);
        assert!(c.shots[0].is_none());
        let mut c = Combat::new(water);
        c.input(true);
        c.tick(DT, &world, UP * (-1.), &mut V::default(), UP);
        assert_eq!(c.shots[0].unwrap().velocity.2, 50.);
    }

    #[test]
    fn swept_hit_picks_nearest_wall() {
        let mut w = World::empty();
        for x in [4., 2.] {
            w.insert(V(x, -2., 0.), V(x, 2., 0.), V(x, 0., 3.));
        }
        assert_eq!(w.cast(UP, V(8., 0., 0.)), Some(V(2., 0., 1.)));
        assert!(w.cast(UP, V(-8., 0., 0.)).is_none());
    }
    #[test]
    fn switch_preserves_rounds_timers_and_flying_shots() {
        let w = World::empty();
        let mut c = Combat::default();
        c.input(true);
        c.tick(DT, &w, UP, &mut V::default(), UP);
        c.select(Weapon::Grenade);
        assert_eq!(c.status.ammo, 10);
        for _ in 0..62 {
            c.input(true);
            c.tick(DT, &w, UP, &mut V::default(), UP);
            assert_eq!(c.status.ammo, 10);
        }
        c.input(true);
        c.tick(DT, &w, UP, &mut V::default(), UP);
        assert_eq!(c.status.ammo, 9);
        assert_eq!(c.shots[0].unwrap().weapon, Weapon::Disc);
        assert_eq!(c.shots[1].unwrap().weapon, Weapon::Grenade);
        c.select(Weapon::Disc);
        assert_eq!(c.status.ammo, 14);
        assert!((1.24..1.25).contains(&c.status.cooldown));
        c.select(Weapon::Grenade);
        assert_eq!(c.status.ammo, 9);
        assert_eq!(c.status.cooldown, 0.9);
    }

    #[test]
    fn bullet_crosses_water_once_then_stops_at_thin_wall() {
        let mut w = World::empty();
        w.insert(V(-3., -3., -1.), V(3., -3., -1.), V(0., 3., -1.));
        let mut c = Combat::new(Water {
            x: -5.,
            y: -5.,
            width: 10.,
            height: 10.,
            z: 0.,
        });
        c.shots[0] = Some(Shot {
            weapon: Weapon::Chain,
            position: UP * (425. * DT),
            velocity: UP * -425.,
            life: 3.,
        });
        for _ in 0..2 {
            c.tick(DT, &w, UP, &mut V::default(), UP);
        }
        assert_eq!(c.shots[0].unwrap().velocity.2, -100.);
        c.tick(DT, &w, UP, &mut V::default(), UP);
        assert!(c.shots[0].is_none());
        assert_eq!(c.status.events, BULLET_HIT);
        assert_eq!(c.status.health, MAX_HEALTH);
    }

    #[test]
    fn chain_winds_up_fires_repeatedly_and_coasts_down() {
        let w = World::empty();
        let mut c = Combat::default();
        c.select(Weapon::Chain);
        let mut v = V(5., 0., 0.);
        for i in 1..=144 {
            c.input(true);
            c.tick(DT, &w, UP, &mut v, UP);
            assert_eq!(c.status.events & SPIN_UP != 0, i == 63);
            assert_eq!(c.status.events & FIRE != 0, i == 125 || i == 144);
        }
        let relative = c.shots[0].unwrap().velocity - v;
        assert!((relative.length() - 425.).abs() < 0.001);
        assert!(relative.2 > 424.98);
        assert_eq!(c.status.ammo, 98);
        c.input(false);
        c.tick(DT, &w, UP, &mut v, UP);
        assert_eq!(c.status.events, SPIN_DOWN);
        assert!(c.spin > 0. && c.spin < 1.);
        for _ in 0..126 {
            c.tick(DT, &w, UP, &mut v, UP);
        }
        assert_eq!(c.spin, 0.);
        assert_eq!(c.status.ammo, 98);
    }

    #[test]
    fn grenades_bounce_before_arming_then_explode_even_after_switch() {
        let mut w = World::empty();
        // Reversed winding exercises two-sided surface normals.
        w.insert(V(-10., -10., 0.), V(0., 10., 0.), V(10., -10., 0.));
        let mut c = Combat::default();
        c.select(Weapon::Grenade);
        let mut v = V::default();
        for _ in 0..63 {
            c.input(true);
            c.tick(DT, &w, UP, &mut v, UP * -1.);
        }
        c.select(Weapon::Chain);
        for _ in 0..2 {
            c.input(false);
            c.tick(DT, &w, UP, &mut v, UP);
        }
        let rebound = c.shots[0].unwrap();
        assert!((16.0..17.0).contains(&rebound.velocity.2));
        for _ in 0..250 {
            c.input(false);
            c.tick(DT, &w, UP * 2., &mut v, UP);
            if c.status.events & GRENADE_HIT != 0 {
                break;
            }
        }
        assert_eq!(c.status.events, GRENADE_HIT);
        assert!(c.shots[0].is_none());
        assert!(c.status.health < MAX_HEALTH && v.2 > 0.);
        assert_eq!(c.status.ammo, 100);
    }
}
