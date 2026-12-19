//! Offline walk-on service for fixed and deployed inventory stations.
use crate::{
    collision::{UP, V},
    script::Definitions,
    Inventory, Terrain,
};

#[derive(Debug, Clone)]
pub(crate) struct Config {
    pub field: Option<crate::settings::field::Field>,
    pub file: String,
    pub sound: String,
    pub effect: Option<crate::settings::StationFx>,
    start: f32,
    half: [f32; 2],
    bottom: f32,
    top: f32,
    max_speed: f32,
    lift: f32,
    lock: f32,
    ready: f32,
    repair: f32,
}

// Narrow specialization of the stock callback expressions. Fail if the
// relevant expression changes shape rather than guessing at a new script.
pub(crate) fn after<'a>(
    defs: &'a Definitions,
    name: &str,
    prefix: &[&str],
) -> Result<&'a str, String> {
    let body = defs
        .functions
        .get(name)
        .ok_or_else(|| format!("missing {name}"))?;
    let mut matches = body
        .windows(prefix.len() + 1)
        .filter(|w| w.iter().zip(prefix).all(|(a, b)| a.eq_ignore_ascii_case(b)));
    match (matches.next(), matches.next()) {
        (Some(w), None) => Ok(&w[prefix.len()]),
        _ => Err(format!("unsupported {name} expression {prefix:?}")),
    }
}

impl Config {
    pub fn read(
        defs: &Definitions,
        inv: &Inventory,
        file: &str,
        repair: bool,
    ) -> Result<Self, String> {
        let file = file.to_ascii_lowercase();
        let shape = inv
            .asset(&format!("shapes/{file}"))
            .map_err(|e| e.to_string())?;
        let ready =
            crate::shape::station_duration(shape, b"Activate").map_err(|e| e.to_string())?;
        let bounds =
            after(defs, "stationinventory::onadd", &["polyhedron", "="])?.trim_matches('"');
        let [x, y, z, w, a, b, c, h, d, e, f, height] =
            crate::interior::vector(bounds).map_err(|e| e.to_string())?;
        if [a, b, c, d, e, f] != [0.; 6]
            || w <= 0.
            || h >= 0.
            || height <= 0.
            || 2. * x != -w
            || 2. * y != -h
        {
            return Err("unsupported station trigger".into());
        }
        let number = |name, prefix: &[&str]| {
            after(defs, name, prefix)?
                .parse::<f32>()
                .ok()
                .filter(|x| x.is_finite() && *x > 0.)
                .ok_or_else(|| format!("invalid {name} parameter"))
        };
        let delay = number(
            "stationinventory::stationready",
            &["%obj", ".", "schedule", "("],
        )? / 1000.;
        let fx = after(
            defs,
            "stationinventory::beginpersonalinveffect",
            &["dataBlock", "="],
        )?;
        let effect = crate::settings::StationFx::read(defs, fx)?;
        let pos = "stationinventory::setplayersposition";
        let lock = number(pos, &["%colObj", ".", "schedule", "("])? / 1000.;
        if lock < ready {
            return Err("station releases before service".into());
        }
        let sound = after(
            defs,
            "stationinventory::getsound",
            &["if", "(", "%forward", ")", "return"],
        )?
        .trim_matches('"');
        let sound =
            crate::settings::StateSound::read(defs, sound, 0, crate::combat::Weapon::Disc)?.path;
        Ok(Self {
            field: Some(crate::settings::field::Field::read(defs, inv)?),
            file,
            sound,
            effect: Some(effect),
            start: ready + delay,
            half: [-x, y],
            bottom: z,
            top: z + height,
            ready,
            lock,
            lift: number(pos, &["getWord", "(", "%pos", ",", "2", ")", "+"])?,
            max_speed: number(pos, &["VectorLen", "(", "%vel", ")", "<"])?,
            repair: if repair {
                number(
                    "station::onendsequence",
                    &["setRepairRate", "(", "%oldRate", "+"],
                )?
            } else {
                0.
            },
        })
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum Service {
    Free,
    Enter { origin: V, lift: f32 },
    EnterField,
    Hold,
}

struct Pad {
    center: V,
    rotation: [f32; 4],
    right: V,
    sources: u8,
}
pub(crate) struct Placed {
    pub center: V,
    pub forward: V,
    pub age_ms: u64,
}
#[derive(Default)]
pub(crate) struct Stations {
    track: Option<crate::shape::station::Track>,
    render: Vec<[f32; 8]>,
    pads: Vec<Pad>,
    current: Option<usize>,
    pub field_index: Option<usize>,
    pub placed: Vec<Placed>,
    pub elapsed: f32,
    pub outage: u8,
    pub status: u32,
    pub activated: bool,
}
impl Stations {
    pub fn new(t: &Terrain, mesh: &crate::Mesh) -> Self {
        let pads = t
            .stations
            .iter()
            .zip(&t.station_sources)
            .map(|(s, &sources)| {
                let [x, y, z] = s.position;
                let [a, b, c] = crate::shape::rotate(s.rotation, [1., 0., 0.]);
                Pad {
                    center: V(x, y, z),
                    rotation: s.rotation,
                    right: V(a, b, c),
                    sources,
                }
            })
            .collect();
        Self {
            track: mesh.station_track.clone(),
            pads,
            ..Default::default()
        }
    }
    pub fn occupied(&self) -> bool {
        self.current.is_some() || self.field_index.is_some()
    }
    pub fn clear_placed(&mut self) {
        self.placed.clear();
        if self.field_index.is_some() {
            self.clear();
        }
    }
    pub fn clear(&mut self) {
        self.field_index = None;
        self.current = None;
        self.status = 0;
        self.activated = false;
    }
    pub fn tick(&mut self, pos: V, vel: V, combat: &mut crate::combat::Combat, dt: f32) -> Service {
        let Some(c) = combat.settings.station.as_ref() else {
            return Service::Free;
        };
        let base = self.pads.iter().position(|pad| {
            let p = pos - pad.center;
            p.dot(pad.right).abs() <= c.half[0]
                && p.dot(UP.cross(pad.right)).abs() <= c.half[1]
                && p.2 <= c.top
                && p.2 + crate::movement::EYE >= c.bottom
        });
        let (enter, speed, lock, ready, changed) = if let Some(index) = base {
            let pad = &self.pads[index];
            let disabled = self.outage
                | combat
                    .generators
                    .status(combat.settings.generator.as_ref())
                    .0 as u8;
            if pad.sources != 0 && pad.sources & !disabled == 0 {
                self.current = None;
                self.field_index = None;
                self.status = 1;
                return Service::Free;
            }
            let changed = self.current != base;
            self.field_index = None;
            self.current = base;
            (
                Service::Enter {
                    origin: pad.center,
                    lift: c.lift,
                },
                c.max_speed,
                c.lock,
                c.ready,
                changed,
            )
        } else {
            self.current = None;
            self.status = 0;
            let Some(f) = &c.field else {
                return Service::Free;
            };
            // Approximate trigger overlap with the player's horizontal box.
            let radius = combat.settings.damage.profiles[combat.player_profile]
                .size
                .0
                * 0.5;
            let index = self.placed.iter().position(|pad| {
                let d = pos - pad.center;
                let depth = d.dot(pad.forward);
                pad.age_ms as f32 >= f.opening * 1000.
                    && d.dot(pad.forward.cross(UP)).abs() <= f.half + radius
                    && depth >= f.front[0] - radius
                    && depth <= f.front[1] + radius
                    && d.2 <= f.vertical[1]
                    && d.2 + crate::movement::EYE >= f.vertical[0]
            });
            let changed = self.field_index != index;
            self.field_index = index;
            if index.is_none() {
                return Service::Free;
            }
            (Service::EnterField, f.speed, f.lock, f.ready, changed)
        };
        if changed {
            if vel.0.hypot(vel.1) >= speed {
                self.current = None;
                self.field_index = None;
                self.status = 0;
                return Service::Free;
            }
            self.elapsed = 0.;
            self.activated = true;
        }
        let before = self.elapsed;
        self.elapsed += dt;
        // setPlayersPosition calls setTransform once. Only setMoveState
        // persists for the scheduled lock.
        let service = if before == 0. {
            enter
        } else if before < lock {
            Service::Hold
        } else {
            Service::Free
        };
        self.status = 2;
        if self.elapsed >= ready {
            let repair = c.repair;
            if before < ready {
                combat.supply(self.field_index.is_some());
            }
            let hp = &mut combat.status.health;
            let max = combat.settings.tuning.armour.health;
            *hp = (*hp + repair * dt / crate::movement::ENERGY_INTERVAL).min(max);
            self.status = if *hp < max && repair > 0. { 3 } else { 4 };
        }
        service
    }
}

// One offline player can operate one station at a time. The first vector
// identifies its world origin and one-based instance. Each arm contributes
// a bind-relative quaternion and displacement in the mission's axes.
pub type Pose = [[f32; 4]; 5];
impl Stations {
    pub fn frame(&mut self, config: Option<&Config>) -> (Pose, &[[f32; 8]]) {
        use crate::shape::rotate;
        self.render.clear();
        let mut pose = Pose::default();
        let (Some(index), Some(track), Some(c)) = (self.current, &self.track, config) else {
            return (pose, &self.render);
        };
        let Some(fx) = &c.effect else {
            return (pose, &self.render);
        };
        let t = self.elapsed - c.start;
        if t < 0. || t >= track.duration.max(fx.delay + fx.life) {
            return (pose, &self.render);
        }
        let pad = &self.pads[index];
        let V(x, y, z) = pad.center;
        pose[0] = [x, y, z, (index + 1) as f32];
        let world = |p| {
            let [a, b, c] = rotate(pad.rotation, p);
            [x + a, y + b, z + c]
        };
        for side in 0..2 {
            let [a, b, c, w, i, j, k, alpha] = track.sample(t, side);
            let [a, b, c] = rotate(pad.rotation, [a, b, c]);
            let [i, j, k] = rotate(pad.rotation, [i, j, k]);
            pose[1 + side * 2] = [a, b, c, w];
            pose[2 + side * 2] = [i, j, k, alpha];
        }
        let glow = pose[4][3];
        if glow > 0. {
            for &[a, b, c, layer, u, v, group] in &track.overlay {
                let [x, y, z] = world([a, b, c]);
                self.render.push([
                    x,
                    y,
                    z,
                    layer,
                    u,
                    v,
                    glow * if group == 4. { 1. } else { 0.45 },
                    0.,
                ]);
            }
        }
        let age = t - fx.delay;
        if age <= 0. || age >= fx.life {
            return (pose, &self.render);
        }
        let fade = ((fx.life - age) / (fx.life - fx.fade)).min(1.);
        // Re-sample the authored joint history, so the trail length and
        // curvature do not depend on frame rate. Stop at the scripted arc.
        for side in 0..2 {
            let mut previous: Option<(f32, f32, [[f32; 8]; 2])> = None;
            let mut swept = 0.;
            for j in 0..=fx.segments {
                let back = j as f32 / fx.segments as f32 * fx.trail.min(age);
                let [a, b, qz, w, tx, ty, tz, _] = track.sample(t - back, side);
                let [px, py, pz] = rotate([a, b, qz, w], track.fx[side]);
                let mut angle = (py + ty).atan2(px + tx);
                let mut u = back / fx.trail;
                let mut stop = false;
                if let Some((old, old_u, _)) = previous {
                    let delta: f32 = angle - old;
                    let diff = delta.sin().atan2(delta.cos());
                    if swept + diff.abs() > fx.angle {
                        let fraction = (fx.angle - swept) / diff.abs();
                        angle = old + diff * fraction;
                        u = old_u + (u - old_u) * fraction;
                        stop = true;
                    }
                    swept += diff.abs();
                }
                let (sin, cos) = angle.sin_cos();
                let edge = [0., 1.].map(|v| {
                    let [x, y, z] = world([
                        cos * fx.radius[side],
                        sin * fx.radius[side],
                        (pz + tz - 0.5 * fx.height).max(c.lift) + v * fx.height,
                    ]);
                    [x, y, z, track.light_layer, u, v, 0.21 * fade * (1. - u), 0.]
                });
                if let Some((_, _, [lo, hi])) = previous {
                    self.render.extend([lo, edge[0], hi, hi, edge[0], edge[1]]);
                }
                previous = Some((angle, u, edge));
                if stop {
                    break;
                }
            }
        }
        (pose, &self.render)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::Combat;

    #[test]
    fn entry_speed_power_loss_and_repair_are_independent() {
        let mut settings = crate::settings::baseline();
        settings.station = Some(Config {
            field: None,
            effect: None,
            start: 0.,
            file: String::new(),
            sound: String::new(),
            half: [0.75; 2],
            bottom: 0.1,
            top: 2.4,
            max_speed: 22.,
            lift: 0.8,
            lock: 1.6,
            ready: 0.03,
            repair: 0.00625,
        });
        let mut combat = Combat::new(Default::default(), settings);
        combat.status.health = 0.4;
        let mut pads = Stations {
            pads: vec![Pad {
                center: V::default(),
                rotation: [0., 0., 0., 1.],
                right: V(1., 0., 0.),
                sources: 3,
            }],
            ..Default::default()
        };
        let mut p = V(0.5, 0., 0.);
        let mut v = V(22., 0., 0.);
        assert_eq!(pads.tick(p, v, &mut combat, 0.008), Service::Free);
        v.0 = 5.;
        pads.outage = 1;
        assert_eq!(
            pads.tick(p, v, &mut combat, 0.008),
            Service::Enter {
                origin: V::default(),
                lift: 0.8
            }
        );
        assert_eq!(pads.tick(p, v, &mut combat, 0.008), Service::Hold);
        pads.outage = 3;
        assert_eq!(pads.tick(p, v, &mut combat, 0.008), Service::Free);
        assert_eq!(pads.status, 1);
        assert_eq!(combat.status.health, 0.4);
        pads.outage = 0;
        for _ in 0..201 {
            pads.tick(p, v, &mut combat, 0.008);
        }
        assert_eq!(combat.status.health, combat.settings.tuning.armour.health);
        assert_eq!(pads.tick(p, v, &mut combat, 0.008), Service::Free);
        p.0 = 1.;
        assert_eq!(pads.tick(p, v, &mut combat, 0.008), Service::Free);
        assert_eq!(pads.status, 0);
    }
}
