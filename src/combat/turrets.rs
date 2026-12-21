//! Fixed mission turrets. Keep the damage state and image capacitor together.
use super::{Combat, Hit, UP, V};
use crate::settings::{
    sensor::Hull,
    static_damage::{Change, Condition, State},
};

pub(crate) struct Turret {
    pub id: u32,
    pub team: u32,
    pub state: State,
    pub disabled: bool,
    pub destroyed_from: Option<Condition>,
    pub center: V,
    pub half: V,
    axes: [V; 3],
    hull: Hull,
}
impl Turret {
    pub fn new(id: u32, team: u32, shape: &crate::Shape, hull: Hull, energy: f32) -> Self {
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
            id,
            team,
            disabled: false,
            destroyed_from: None,
            state: State {
                energy,
                ..Default::default()
            },
            center: V(x, y, z) + rotate(scale(hull.center)),
            half: scale(hull.half),
            axes: [rotate(V(1., 0., 0.)), rotate(V(0., 1., 0.)), rotate(UP)],
            hull,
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
            self.hull
                .rules
                .update(self.state, self.center, Some(self.team), change, time)?;
        self.disabled |= old != self.state.condition && self.state.condition == Condition::Disabled;
        Ok(())
    }
    pub fn repair(&mut self, amount: f32) -> Option<f32> {
        if self.state.damage <= 0. {
            return None;
        }
        self.change(Change::Repair(amount), 0)
            .map_err(|e| eprintln!("Turret repair failed {e}"))
            .ok()?;
        Some(1. - self.state.damage / self.hull.destroyed)
    }
}
impl Combat {
    pub(crate) fn hit_turret(&mut self, i: usize, hit: Hit) {
        let turret = &mut self.turrets[i];
        if turret.intact() && hit.amount > 0. {
            let old = turret.state.condition;
            if let Err(e) = turret.change(
                Change::TeamHit(hit, self.range.team(hit.owner)),
                self.time_ms,
            ) {
                self.callback_error = true;
                eprintln!("Turret damage failed {e}");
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
    for map in ["titan", "dangerouscrossing", "raindance"] {
        let terrain = inv.terrain(map).unwrap();
        let mut c = Combat::new(Default::default(), settings.clone());
        let live = terrain.ctf.unwrap();
        live.install_turrets(&mut c);
        let world = crate::collision::World::empty();
        for i in 0..c.turrets.len() {
            let t = &c.turrets[i];
            let at = t.center;
            let start = at + t.axes[0] * (t.half.0 + 4.);
            let hit = c.sweep(&world, start, at - start, None, None).unwrap();
            assert_eq!(hit.turret, Some(i));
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
            assert!(c.turrets[i].state.energy < energy);
            assert_eq!(c.turrets[i].state.damage, 0.);
            for _ in 0..40 {
                c.direct_hit(&world, &hit, bullet);
                if !c.turrets[i].intact() {
                    break;
                }
            }
            let t = &mut c.turrets[i];
            assert!(!t.intact() && !t.enabled());
            assert!(t.state.blast.take().is_some());
            assert!(t.repair(0.01).unwrap() > 0.);
            assert!(t.intact() && !t.enabled());
            assert_eq!(t.repair(10.), Some(1.));
            assert!(t.enabled());
        }
    }
}
