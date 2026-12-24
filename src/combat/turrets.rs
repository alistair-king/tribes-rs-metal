//! Fixed turrets, pulse sensors and inventory stations. Keep the damage state and image capacitor together.
use super::{Combat, Hit, UP, V};
use crate::settings::{
    static_damage::{Change, Condition, State},
    turret::Base,
};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Kind {
    Turret,
    Sensor,
    Station(usize),
}
#[derive(Clone)]
pub(crate) struct Fixture {
    pub kind: Kind,
    pub capacity: f32,
    pub position: [f32; 3],
    pub id: u32,
    pub team: u32,
    pub state: State,
    pub disabled: bool,
    pub destroyed_from: Option<Condition>,
    pub center: V,
    pub half: V,
    axes: [V; 3],
    base: Base,
}
impl Fixture {
    pub fn sensor(&self) -> bool {
        self.kind == Kind::Sensor
    }
    pub fn station(&self) -> Option<usize> {
        if let Kind::Station(i) = self.kind {
            Some(i)
        } else {
            None
        }
    }
    pub fn turret(&self) -> bool {
        self.kind == Kind::Turret
    }
    pub fn new(id: u32, team: u32, shape: &crate::Shape, base: Base, energy: f32) -> Self {
        let rotate = |V(a, b, c)| {
            let [x, y, z] = crate::shape::rotate(shape.rotation, [a, b, c]);
            V(x, y, z)
        };
        let [x, y, z] = shape.position;
        let scale = |v: V| {
            V(
                v.0 * shape.scale[0],
                v.1 * shape.scale[1],
                v.2 * shape.scale[2],
            )
        };
        Self {
            kind: Kind::Turret,
            capacity: energy,
            position: shape.position,
            id,
            team,
            disabled: false,
            destroyed_from: None,
            state: State {
                energy,
                ..Default::default()
            },
            center: V(x, y, z) + rotate(scale(base.hull.center)),
            half: scale(base.hull.half),
            axes: [rotate(V(1., 0., 0.)), rotate(V(0., 1., 0.)), rotate(UP)],
            base,
        }
    }
    pub fn enabled(&self) -> bool {
        self.state.condition == Condition::Enabled
    }
    pub fn intact(&self) -> bool {
        self.state.condition != Condition::Destroyed
    }
    pub(super) fn local(&self, v: V) -> V {
        V(
            v.dot(self.axes[0]),
            v.dot(self.axes[1]),
            v.dot(self.axes[2]),
        )
    }
    pub(super) fn cast(&self, origin: V, delta: V) -> Option<(f32, V)> {
        let (t, n) = crate::targets::intersect(
            V::default(),
            self.half,
            self.local(origin - self.center),
            self.local(delta),
        )?;
        // A shot may begin inside its own base's DTS bounds.
        (t > 0.).then(|| {
            (
                t,
                self.axes[0] * n.0 + self.axes[1] * n.1 + self.axes[2] * n.2,
            )
        })
    }
    fn change(&mut self, change: Change, time: u32) -> Result<(), String> {
        let old = self.state.condition;
        self.state =
            self.base
                .hull
                .rules
                .update(self.state, self.center, Some(self.team), change, time)?;
        self.disabled |= old != self.state.condition && self.state.condition == Condition::Disabled;
        Ok(())
    }
    pub(crate) fn damage_frame(&self) -> u8 {
        (self.damage_fraction() * 10.).round().clamp(0., 10.) as u8
    }
    pub fn damage_fraction(&self) -> f32 {
        self.state.damage / self.base.hull.destroyed
    }
    pub fn repair(&mut self, amount: f32) -> Option<f32> {
        if self.state.damage <= 0. {
            return None;
        }
        self.change(Change::Repair(amount), 0)
            .map_err(|e| eprintln!("Fixture repair failed {e}"))
            .ok()?;
        Some(1. - self.damage_fraction())
    }
}
impl Combat {
    // Two four-bit DTS Damage frames per byte, up to 8191 pads.
    pub(crate) fn pad_damage(&self, pads: &mut [u8]) {
        pads.fill(0);
        for body in &self.fixtures {
            if let Some(i) = body.station() {
                pads[i / 2] |= body.damage_frame() << ((i % 2) * 4);
            }
        }
    }
    pub(super) fn fixture_explosion(&mut self, i: usize) {
        let t = &self.fixtures[i];
        let V(x, y, z) = t.center;
        let duration = t.base.duration;
        let [a, b, kind] = t.base.plasma.map_or([0.; 3], |[a, b]| [a, b, 7.]);
        if t.base.shockwave && self.turret_waves.len() < 32 {
            self.turret_waves.push([x, y, z, 0.]);
        }
        *self.status.effects[32..]
            .iter_mut()
            .max_by(|a, b| a[3].total_cmp(&b[3]))
            .unwrap() = [x, y, z, -duration, duration, a, b, kind];
        self.turret_sound(t.id, t.base.voice, t.center);
    }
    pub(crate) fn hit_fixture(&mut self, i: usize, hit: Hit) {
        let turret = &mut self.fixtures[i];
        if turret.intact() && hit.amount > 0. {
            let old = turret.state.condition;
            if let Err(e) = turret.change(
                Change::TeamHit(hit, self.range.team(hit.owner)),
                self.time_ms,
            ) {
                self.callback_error = true;
                eprintln!("Fixture damage failed {e}");
            } else if !turret.intact() {
                turret.destroyed_from = Some(old);
            }
        }
    }
}

#[test]
#[ignore = "requires local installer"]
fn fixed_turret() {
    let (inv, settings) =
        crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    for map in ["titan", "dusttodust", "raindance", "archipelago"] {
        let terrain = inv.terrain(map).unwrap();
        let mut c = Combat::new(Default::default(), settings.clone());
        let live = terrain.ctf.unwrap();
        live.install_turrets(&mut c);
        let world = crate::collision::World::empty();
        for i in 0..c.fixtures.len() {
            let t = &c.fixtures[i];
            let sensor = t.sensor();
            let at = t.center;
            let start = at + t.axes[0] * (t.half.0 + 4.);
            let hit = c.sweep(&world, start, at - start, None, None).unwrap();
            assert_eq!(hit.fixture, Some(i));
            let energy = t.state.energy;
            let bullet = Hit {
                owner: (t.team == 1).then_some(0),
                slot: super::Weapon::Disc as usize,
                point: hit.point,
                amount: 0.5,
                momentum: V::default(),
            };
            if t.team == 2 {
                c.test_blast(
                    &world,
                    super::Weapon::Disc,
                    hit.point,
                    c.settings.tuning.disc,
                );
            } else {
                c.direct_hit(&world, &hit, bullet);
            }
            assert!(!c.callback_error);
            assert!(c.fixtures[i].state.energy < energy);
            assert_eq!(c.fixtures[i].state.damage, 0.);
            for _ in 0..40 {
                c.direct_hit(&world, &hit, bullet);
                if !c.fixtures[i].intact() {
                    break;
                }
            }
            let t = &mut c.fixtures[i];
            assert!(!t.intact() && !t.enabled());
            assert!(t.state.blast.is_some());
            c.tick(0.008, &world, at + UP * 100., &mut V::default(), UP);
            assert!(!c.callback_error);
            assert_eq!(c.turret_waves.is_empty(), sensor || map == "dusttodust");
            let effect = c.status.effects[32..]
                .iter()
                .find(|e| e[..3] == [at.0, at.1, at.2] && e[3] < 0.)
                .unwrap();
            assert_eq!(
                effect[7],
                if sensor || map == "dusttodust" {
                    0.
                } else {
                    7.
                }
            );
            let audio = c.vehicle_audio(at, V(1., 0., 0.)).0;
            assert!(audio.iter().any(|&v| v != 0
                && c.settings.sounds[v as usize - 1]
                    .path
                    .ends_with("explosion.xpl03.wav")));
            let t = &mut c.fixtures[i];
            assert!(t.state.blast.is_none());
            assert!(t.repair(0.01).unwrap() > 0.);
            assert!(t.intact() && !t.enabled());
            assert_eq!(t.repair(10.), Some(1.));
            assert!(t.enabled());
            c.turret_waves.clear();
        }
    }
}

pub(crate) const DEPLOYED: [&str; 4] = [
    "TurretDeployedOutdoor",
    "TurretDeployedFloorIndoor",
    "TurretDeployedWallIndoor",
    "TurretDeployedCeilingIndoor",
];
#[derive(Clone)]
pub(crate) struct Deployed {
    pub id: Option<u32>,
    pub model: usize,
    pub point: V,
    pub normal: V,
    pub team: u8,
    pub start: u32,
}

impl Deployed {
    pub fn rotation(&self) -> [f32; 4] {
        let V(a, b, c) = self.normal;
        let d = (2. + 2. * c).max(0.).sqrt();
        if d < 0.0001 {
            [0., 1., 0., 0.]
        } else {
            [b / d, -a / d, 0., d * 0.5]
        }
    }
    pub fn intact(&self, c: &Combat) -> bool {
        self.id
            .is_none_or(|id| c.fixtures.iter().any(|t| t.id == id && t.intact()))
    }
}
