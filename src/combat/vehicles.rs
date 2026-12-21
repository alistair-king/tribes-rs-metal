//! Mission vehicles. Use the authored rotation and DTS bounds
//! for projectile contacts, independently of the render mesh.
mod bolts;
mod flight;
use super::{vehicle::Vehicle, Combat, UP, V};
use crate::{
    settings::static_damage::{Change, Condition, Rules, State},
    shape::rotate,
    Terrain,
};
pub(super) use bolts::Bolt;
pub(crate) use flight::Controls;
use std::sync::Arc;

/// A registered shot in vehicle-local space at the mounted weapon muzzle.
#[derive(Debug)]
pub struct VehicleShot {
    pub time_ms: u32,
    pub slot: u32,
    pub energy: f32,
    pub offset: [f32; 3],
    pub direction: [f32; 3],
}
pub struct PilotTrace {
    pub shots: Vec<VehicleShot>,
    pub seat: [f32; 3],
    pub eye: [f32; 3],
    pub exit: [f32; 3],
    pub remount_ms: u32,
}
impl crate::settings::Settings {
    /// Exercise the same trigger, recharge and timer path as a mounted vehicle.
    pub fn vehicle_fire_trace(
        &self,
        terrain: &Terrain,
        index: usize,
    ) -> Result<PilotTrace, String> {
        let mut combat = Combat::new(Default::default(), self.clone());
        combat.load_vehicles(terrain)?;
        let body = combat
            .tracking
            .vehicles
            .get(index)
            .ok_or("missing mission vehicle")?;
        if self.vehicles[&body.model].lifecycle.guns.is_none() {
            return Err("no linked pilot guns".into());
        }
        let pilot = self.vehicles[&body.model]
            .lifecycle
            .pilot
            .as_ref()
            .ok_or("missing pilot scripts")?;
        let [x, y, z] = terrain.vehicles[index]
            .transform
            .mounted(&pilot.seat)
            .map_err(|e| e.to_string())?
            .position;
        let entry = pilot.enter(
            &body.instance,
            &terrain.vehicles[index].transform,
            crate::settings::vehicle::pilot::Contact {
                feet: V(x, y, z),
                ..Default::default()
            },
        )?;
        if !entry.control {
            return Err(format!("pilot not in control {:?}", entry.message));
        }
        let mut trace = Vec::new();
        for time in (8..=2000).step_by(8) {
            combat.time_ms = time;
            combat.tracking.vehicles[index].trigger = time <= 1200;
            combat.step_vehicles(8)?;
            trace.append(&mut combat.tracking.vehicles[index].shots);
        }
        let body = &combat.tracking.vehicles[index];
        let mut exit = pilot.exit(
            &body.instance,
            &terrain.vehicles[index].transform,
            &entry,
            &crate::collision::World::empty(),
            self.tuning.armour.mass,
            false,
        )?;
        let remount_ms = exit.remount.ok_or("missing pilot release schedule")?;
        if !pilot.reenable(&mut exit)? {
            return Err("failed pilot release".into());
        }
        let xyz = |V(x, y, z)| [x, y, z];
        Ok(PilotTrace {
            shots: trace,
            seat: xyz(entry.seat),
            eye: xyz(entry.eye),
            exit: xyz(exit.position.ok_or("missing exit position")?),
            remount_ms,
        })
    }
}

pub(super) struct Body {
    motion: flight::Motion,
    trigger: bool,
    shots: Vec<VehicleShot>,
    smoke: crate::trail::Smoke,
    explosion_sound: bool,
    pub center: V,
    pub model: String,
    pub origin: V,
    pub removal: Option<super::radius::vehicle::Removal>,
    pub state: Vehicle,
    pub half: V,
    pub class: super::vehicle::Class,
    deployment: Option<crate::settings::mission::deploy::Scene>,
    pub equipment: Option<crate::settings::mission::deploy::Equipment>,
    pub instance: crate::settings::vehicle::Instance,
    pub previous: Condition,
    damage: State,
    rules: Arc<Rules>,
    rotation: [f32; 4],
}

fn rotated(q: [f32; 4], V(x, y, z): V) -> V {
    let [x, y, z] = rotate(q, [x, y, z]);
    V(x, y, z)
}
impl Body {
    pub fn hit(&mut self, hit: super::Hit, time: u32) -> Result<(), String> {
        if self.damage.condition != Condition::Destroyed && hit.amount > 0. {
            self.previous = self.damage.condition;
            self.damage =
                self.rules
                    .update(self.damage, self.center, None, Change::Hit(hit), time)?;
            self.state
                .set_destroyed(self.damage.condition == Condition::Destroyed);
        }
        Ok(())
    }
    pub fn local(&self, v: V) -> V {
        let [x, y, z, w] = self.rotation;
        rotated([-x, -y, -z, w], v)
    }
    pub fn deleted(&self) -> bool {
        self.removal.as_ref().is_some_and(|r| r.deleted(None))
    }
    pub fn intersect(&self, origin: V, delta: V) -> Option<(f32, V)> {
        if self.deleted() {
            return None;
        }
        crate::targets::intersect(
            V::default(),
            self.half,
            self.local(origin - self.center),
            self.local(delta),
        )
        .map(|(t, n)| (t, rotated(self.rotation, n)))
    }
}
impl Combat {
    pub(crate) fn take_mission_vehicles(&mut self, previous: &mut Combat) {
        self.tracking.vehicles = std::mem::take(&mut previous.tracking.vehicles);
        self.tracking.vehicle_fields = std::mem::take(&mut previous.tracking.vehicle_fields);
    }
    pub(crate) fn load_vehicles(&mut self, t: &Terrain) -> Result<(), String> {
        let mut fields = crate::settings::vehicle::mission_fields();
        if let Some(ctf) = &t.ctf {
            ctf.seed_vehicle_totals(&mut fields);
        }
        self.tracking.vehicles = t
            .vehicles
            .iter()
            .enumerate()
            .map(|(i, spawn)| {
                let s = &spawn.transform;
                let model = self
                    .settings
                    .vehicles
                    .get(&s.file)
                    .filter(|m| m.class == spawn.class)
                    .ok_or_else(|| format!("unknown vehicle {}", s.file))?;
                let instance = model.lifecycle.spawn(spawn, i as u32, &mut fields)?;
                let [x, y, z] = s.position;
                Ok(Body {
                    motion: Default::default(),
                    trigger: false,
                    shots: Vec::new(),
                    smoke: Default::default(),
                    explosion_sound: false,
                    model: s.file.clone(),
                    origin: V(x, y, z),
                    removal: None,
                    center: V(x, y, z) + rotated(s.rotation, model.center),
                    // Provisional dry spawn, matching the script's water exit.
                    state: Vehicle::new(model.class, 1.)?,
                    half: model.half,
                    class: model.class,
                    previous: Condition::Enabled,
                    damage: State {
                        energy: instance.energy,
                        ..Default::default()
                    },
                    deployment: None,
                    equipment: None,
                    instance,
                    rules: model.rules.clone(),
                    rotation: s.rotation,
                })
            })
            .collect::<Result<_, String>>()?;
        if !t.vehicles.is_empty() {
            let start = self
                .settings
                .mission
                .as_ref()
                .ok_or("missing mission start script")?;
            let ready = start.run(&mut fields, t.vehicles.len())?;
            for command in ready.deployments {
                let i = command.index;
                self.tracking.vehicles[i].deployment = Some(start.prepare(t, command)?);
            }
        }
        self.tracking.vehicle_fields = fields;
        Ok(())
    }
    pub(crate) fn vehicle_audio(&mut self, eye: V, right: V) -> ([u32; 4], [[f32; 2]; 4]) {
        let mut voices = [0; 4];
        let mut mix = [[0.; 2]; 4];
        let mut play = |voice: u32, pos: V| {
            let d = pos - eye;
            let gain = self.settings.sounds[voice as usize - 1].gain(d.length());
            if let Some(k) = voices.iter().position(|v| *v == voice || *v == 0) {
                if gain > mix[k][0] {
                    voices[k] = voice;
                    mix[k] = [gain, super::stereo_pan(d, right)];
                }
            }
        };
        for (_, (voice, at)) in std::mem::take(&mut self.turret_sounds) {
            play(voice, at);
        }
        for b in &mut self.bolts {
            if std::mem::take(&mut b.impact) {
                play(b.spec.impact, b.position);
            }
        }
        for body in &mut self.tracking.vehicles {
            if let Some(guns) = &self.settings.vehicles[&body.model].lifecycle.guns {
                guns.drain_sounds(&mut body.instance, |voice, offset| {
                    play(voice, body.origin + rotated(body.rotation, offset))
                });
            }
            if let Some((voice, at)) = body.motion.crash.take() {
                play(voice, at);
            }
            if std::mem::take(&mut body.explosion_sound) {
                play(self.settings.vehicles[&body.model].voice, body.origin);
            }
            if let (Some(config), Some(e)) = (&self.settings.mission, &mut body.equipment) {
                for (pos, name) in e.audio.drain(..) {
                    if body.damage.condition != Condition::Destroyed {
                        if let Some(&voice) = config.voices.get(&name) {
                            play(voice, pos);
                        }
                    }
                }
            }
        }
        (voices, mix)
    }
    pub(crate) fn mobile_station_field(
        &self,
        index: usize,
        key: &str,
    ) -> Option<&crate::script::runtime::Val> {
        let id = self
            .tracking
            .vehicles
            .get(index)?
            .equipment
            .as_ref()?
            .station?;
        self.tracking.vehicle_fields.get(id, key)
    }
    pub(crate) fn mobile_station(&self, feet: V, radius: f32) -> Option<(usize, V, bool)> {
        self.tracking
            .vehicles
            .iter()
            .enumerate()
            .find_map(|(i, v)| {
                let equipment = v.equipment.as_ref()?;
                let trigger = equipment.trigger.as_ref()?;
                (v.damage.condition == Condition::Enabled && trigger.overlaps(feet, radius))
                    .then_some((i, trigger.origin, equipment.ready))
            })
    }
    pub(crate) fn pilot_nearby(&self, feet: V) -> Option<usize> {
        self.tracking.vehicles.iter().position(|body| {
            if body.deleted()
                || body.damage.condition == Condition::Destroyed
                || self.settings.vehicles[&body.model]
                    .lifecycle
                    .pilot
                    .is_none()
            {
                return false;
            }
            let V(x, y, z) = body.local(feet + UP * 1.15 - body.center);
            x.abs() <= body.half.0 + 0.6
                && y.abs() <= body.half.1 + 0.6
                && z.abs() <= body.half.2 + 1.15
        })
    }
    pub(crate) fn pilot_bindings(
        &self,
        index: usize,
    ) -> Option<(
        &crate::settings::vehicle::pilot::Pilot,
        &crate::settings::vehicle::Instance,
    )> {
        let body = self.tracking.vehicles.get(index)?;
        Some((
            self.settings.vehicles[&body.model]
                .lifecycle
                .pilot
                .as_ref()?,
            &body.instance,
        ))
    }
    pub(crate) fn pilot_fire(&mut self, index: usize, down: bool) -> bool {
        let Some(body) = self.tracking.vehicles.get_mut(index) else {
            return false;
        };
        let alive = !body.deleted() && body.damage.condition != Condition::Destroyed;
        body.trigger = alive && down;
        alive
    }
    pub(crate) fn pilot_release(
        &mut self,
        index: usize,
        exit: &crate::settings::vehicle::pilot::Entry,
    ) {
        if let Some(body) = self.tracking.vehicles.get_mut(index) {
            body.trigger = false;
            body.instance.release(exit);
        }
    }
    pub(crate) fn mounted_guns(
        &self,
        i: usize,
        shape: &crate::Shape,
    ) -> std::io::Result<Vec<crate::Shape>> {
        let Some(v) = self.tracking.vehicles.get(i) else {
            return Ok(vec![]);
        };
        let Some(guns) = &self.settings.vehicles[&v.model].lifecycle.guns else {
            return Ok(vec![]);
        };
        guns.shapes(&v.instance, shape)
    }
    pub(crate) fn mounted_shapes(
        &self,
        i: usize,
    ) -> Option<&crate::settings::mission::deploy::Equipment> {
        self.tracking.vehicles.get(i)?.equipment.as_ref()
    }
    pub(crate) fn vehicle_motion(&self, index: usize, id: Option<u32>) -> (u32, bool, V) {
        let v = &self.tracking.vehicles[index];
        let (ms, mut hidden) = v.equipment.as_ref().map_or((0, false), |e| {
            e.motion(id.unwrap_or_else(|| v.instance.object()))
        });
        let mut offset = V::default();
        if let Some(r) = &v.removal {
            hidden |= r.deleted(id);
            if id.is_none_or(|i| !r.detached.contains(&i)) {
                offset = r.offset;
            }
        }
        (ms, hidden, offset + v.motion.offset)
    }
    pub(crate) fn attachments(&self) -> impl Iterator<Item = &crate::Shape> {
        self.tracking
            .vehicles
            .iter()
            .filter_map(|v| v.equipment.as_ref())
            .flat_map(|e| e.shapes.iter())
    }
    pub(crate) fn deploy_vehicles(
        &mut self,
        world: &crate::collision::World,
        elapsed: u32,
    ) -> Result<(), String> {
        for body in &mut self.tracking.vehicles {
            let Some(scene) = body.deployment.as_mut() else {
                continue;
            };
            if let Some(equipment) = body.equipment.as_mut() {
                if body.damage.condition != Condition::Destroyed {
                    equipment.advance(
                        self.settings
                            .mission
                            .as_ref()
                            .ok_or("missing mission scripts")?,
                        scene,
                        &mut self.tracking.vehicle_fields,
                        world,
                        elapsed,
                    )?;
                }
                continue;
            }
            let remainder = elapsed.saturating_sub(scene.command.delay);
            scene.command.delay = scene.command.delay.saturating_sub(elapsed);
            if scene.command.delay != 0 {
                continue;
            }

            if body.damage.condition == Condition::Destroyed {
                continue;
            }
            let start = self
                .settings
                .mission
                .as_ref()
                .ok_or("missing mission start script")?;
            let mut equipment = start.deploy(
                scene,
                &mut self.tracking.vehicle_fields,
                body.damage.damage,
                world,
            )?;
            equipment.advance(
                start,
                scene,
                &mut self.tracking.vehicle_fields,
                world,
                remainder,
            )?;
            body.instance.sensor.clone_from(&equipment.sensor);
            body.equipment = Some(equipment);
        }
        Ok(())
    }
    pub(crate) fn hit_vehicle(&mut self, index: usize, hit: super::Hit) {
        if let Err(e) = self.tracking.vehicles[index].hit(hit, self.time_ms) {
            self.callback_error = true;
            eprintln!("Vehicle damage callback failed {e}");
        }
    }
    pub(crate) fn vehicle_smoke(&mut self) -> [&[[f32; 12]]; 2] {
        let frames = &mut self.tracking.vehicle_smoke;
        for part in frames.iter_mut() {
            part.clear();
        }
        for body in &mut self.tracking.vehicles {
            if body.removal.is_none() {
                continue;
            }
            for p in body
                .smoke
                .burst_frame(&self.settings.vehicles[&body.model].smoke)
            {
                let wet = self.water.submerged(V(p[0], p[1], p[2]));
                frames[wet as usize].push(*p);
            }
        }
        [frames[0].as_slice(), frames[1].as_slice()]
    }
    pub(super) fn step_removals(
        &mut self,
        world: &crate::collision::World,
        eye: V,
        velocity: &mut V,
        elapsed: u32,
    ) -> Result<(), String> {
        for i in 0..self.tracking.vehicles.len() {
            let body = &mut self.tracking.vehicles[i];
            if body.damage.condition != Condition::Destroyed {
                continue;
            }
            if let Some(r) = &mut body.removal {
                body.smoke.age(elapsed as f32 / 1000.);
                let before = r.offset;
                r.advance(
                    elapsed,
                    &self.settings.vehicles[&body.model].destruction,
                    body.origin,
                )?;
                body.center = body.center + (r.offset - before);
                if let Some(e) = body.equipment.as_mut() {
                    e.remove(r);
                }
                if r.deleted(None) && !body.instance.removed {
                    let id = body.instance.object();
                    let fields = &mut self.tracking.vehicle_fields;
                    for name in ["station", "turret", "shield", "beacon"] {
                        if let Some(crate::script::runtime::Val::Object(child)) =
                            fields.get(id, name).cloned()
                        {
                            if r.deleted(Some(child)) {
                                fields.take_object(child);
                                fields.put(id, name, crate::script::runtime::Val::Empty);
                            }
                        }
                    }
                    self.settings.vehicles[&body.model]
                        .lifecycle
                        .remove(&mut body.instance, fields)?;
                }
            } else {
                let removal = self.destroyed_vehicle(i, world, eye, velocity)?;
                let body = &mut self.tracking.vehicles[i];
                body.removal = Some(removal);
                let fx = &self.settings.vehicles[&body.model];
                body.smoke.burst(&fx.smoke, body.origin, UP);
                body.explosion_sound = true;
                let V(x, y, z) = body.origin;
                // Bias billboard depth to the near side of the hull while the wreck is visible.
                let front = body
                    .intersect(eye, body.origin - eye)
                    .map_or(0., |(t, _)| (body.origin - eye).length() * (1. - t));
                let slot = self.status.effects[32..]
                    .iter_mut()
                    .max_by(|a, b| a[3].total_cmp(&b[3]))
                    .unwrap();
                *slot = [
                    x,
                    y,
                    z,
                    -fx.duration,
                    fx.duration,
                    0.,
                    front,
                    super::Weapon::Disc as u32 as f32,
                ];
            }
        }
        Ok(())
    }
    pub(super) fn step_vehicles(&mut self, elapsed: u32) -> Result<(), String> {
        for body in &mut self.tracking.vehicles {
            if body.damage.condition == Condition::Destroyed {
                continue;
            }
            body.instance.advance(elapsed);
            body.damage.energy = (body.damage.energy
                + body.instance.rate * (elapsed as f32 * 0.001) / crate::movement::ENERGY_INTERVAL)
                .clamp(0., body.instance.maximum);
            if let Some(guns) = &self.settings.vehicles[&body.model].lifecycle.guns {
                body.instance.energy = body.damage.energy;
                let fired = guns.advance(
                    &mut body.instance,
                    &mut self.tracking.vehicle_fields,
                    elapsed,
                    body.trigger,
                )?;
                body.damage.energy = body.instance.energy;
                body.shots.clear();
                for (slot, shot) in fired {
                    let V(x, y, z) = shot.origin;
                    let V(dx, dy, dz) = shot.direction;
                    body.shots.push(VehicleShot {
                        time_ms: self.time_ms,
                        slot,
                        energy: shot.energy,
                        offset: [x, y, z],
                        direction: [dx, dy, dz],
                    });
                }
            }
            let V(x, y, z) = body.local(UP);
            let height = body.half.dot(V(x.abs(), y.abs(), z.abs()));
            let coverage = self.water.coverage(body.center, height);
            let hits = body
                .state
                .step(&self.settings, self.water.kind, coverage, elapsed)?;
            for hit in hits {
                let slot = self
                    .settings
                    .damage
                    .armour
                    .kinds
                    .iter()
                    .position(|k| *k == hit.kind)
                    .ok_or("unknown vehicle liquid damage type")?;
                let [x, y, z] = hit.point;
                body.hit(
                    super::Hit {
                        slot,
                        point: V(x, y, z),
                        owner: None,
                        amount: hit.amount,
                        momentum: V::default(),
                    },
                    self.time_ms,
                )?;
            }
        }
        Ok(())
    }
}

impl super::seeker::Tracking {
    pub(crate) fn mobile_sound(&mut self, index: usize, origin: V, name: String) {
        if let Some(e) = self
            .vehicles
            .get_mut(index)
            .and_then(|v| v.equipment.as_mut())
        {
            e.audio.push((origin, name));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        collision::World,
        combat::{vehicle::Class, Water, Weapon},
        fire::{Lock, Target},
        Inventory, INSTALLER,
    };
    #[test]
    fn rotated_hull_respects_local_dimensions_and_world_normal() {
        let mut body = Body {
            motion: Default::default(),
            trigger: false,
            shots: Vec::new(),
            smoke: Default::default(),
            explosion_sound: false,
            model: String::new(),
            origin: V::default(),
            removal: None,
            center: V(0., 10., 1.),
            half: V(3., 1., 0.5),
            rotation: crate::shape::mission_rotation("1 0 0 90").unwrap(),
            state: Vehicle::new(Class::Flying, 1.).unwrap(),
            class: Class::Flying,
            rules: Rules::fixture(false),
            deployment: None,
            equipment: None,
            instance: Default::default(),
            previous: Condition::Enabled,
            damage: State::default(),
        };
        let (t, n) = body.intersect(UP, V(0., 20., 0.)).unwrap();
        assert!((t - 0.475).abs() < 1e-5);
        assert!((n - V(0., -1., 0.)).length() < 1e-5);
        assert!(body.intersect(UP * 2.1, V(0., 20., 0.)).is_none());
        let mut wall = World::empty();
        wall.insert(V(-20., 15., -20.), V(20., 15., -20.), V(0., 15., 20.));
        body.motion.velocity = V(2., 10., 0.);
        let local = body.local(body.center);
        assert_eq!(
            body.translate(&wall, body.motion.velocity, local),
            Some(V(0., 10., 0.))
        );
        assert!(body.center.1 < 14.5 && body.center.1 > 14.49);
        assert_eq!(body.motion.velocity, V(2., 0., 0.));
    }
    #[test]
    #[ignore = "requires local installer"]
    fn training_vehicles_keep_authored_coordinates_and_ground() {
        let (inv, settings) = Inventory::load_game(std::path::Path::new(INSTALLER)).unwrap();
        for (map, layers, model) in [
            ("training1", 4, "mobilebasevehicle"),
            ("training3", 5, "scoutflyer"),
        ] {
            let t = inv.terrain(map).unwrap();
            assert_eq!(t.materials.names.len(), layers);
            assert_eq!(
                inv.tiles(&t.materials).unwrap().len(),
                (layers + 1) * 256 * 256 * 4
            );
            assert!(t.materials.weights.iter().any(|v| v[layers - 1] > 0));
            let sky = inv.sky(map).unwrap();
            let mesh = inv.interiors(&t.instances).unwrap();
            let world = World::new(&t, &mesh, &settings.ground);
            let mut c = Combat::new(Water::default(), settings.clone());
            c.load_vehicles(&t).unwrap();
            assert_eq!(c.tracking.vehicles.len(), 1);
            let v = &c.tracking.vehicles[0];
            assert_eq!(v.model, model);
            let V(x, y, z) = v.origin;
            assert!(x.abs() > 1024.);
            assert_eq!([x, y, z], t.vehicles[0].transform.position);
            let ground = world
                .cast_masked(
                    v.origin + UP * 100.,
                    UP * (-500.),
                    0,
                    crate::collision::TERRAIN,
                )
                .unwrap()
                .0;
            let base = V(
                (x + 1024.).rem_euclid(2048.) - 1024.,
                (y + 1024.).rem_euclid(2048.) - 1024.,
                z + 100.,
            );
            let original = world
                .cast_masked(base, UP * (-500.), 0, crate::collision::TERRAIN)
                .unwrap()
                .0;
            assert!((original.2 - ground.2).abs() < 0.002);
            if model == "scoutflyer" {
                use crate::settings::vehicle::pilot::Contact;
                let pilot = settings.vehicles[model].lifecycle.pilot.as_ref().unwrap();
                let shape = &t.vehicles[0].transform;
                let [x, y, z] = shape.mounted(&pilot.seat).unwrap().position;
                let seat = V(x, y, z);
                let enter = |profile, large, in_station, occupied, feet| {
                    pilot
                        .enter(
                            &v.instance,
                            shape,
                            Contact {
                                feet,
                                profile,
                                large,
                                in_station,
                                occupied,
                                unarmed: false,
                                first: Some(Weapon::Chain),
                                weapon: Weapon::Chain,
                                pack_on: false,
                            },
                        )
                        .unwrap()
                };
                for (first, expected) in [
                    (None, None),
                    (Some(Weapon::Disc), Some(Weapon::Disc)),
                    (Some(Weapon::Targeter), None),
                ] {
                    let empty = pilot
                        .enter(
                            &v.instance,
                            shape,
                            Contact {
                                feet: seat,
                                unarmed: true,
                                first,
                                ..Default::default()
                            },
                        )
                        .unwrap();
                    assert!(empty.control);
                    let exit = pilot
                        .exit(
                            &v.instance,
                            shape,
                            &empty,
                            &world,
                            settings.tuning.armour.mass,
                            false,
                        )
                        .unwrap();
                    assert!(exit.released);
                    assert_eq!(exit.restored, expected);
                }
                for profile in [0, 1] {
                    let entry = enter(profile, false, false, false, seat);
                    assert!(entry.control);
                    assert_eq!((entry.node, entry.active), (Some(0), Some(2)));
                    assert_eq!(entry.pose.to_ascii_lowercase(), "sitting");
                    assert_eq!(entry.sound.as_deref(), Some("mountvehiclesound"));
                    assert!((entry.eye - seat).length() < 5.);
                    let mass = settings.tuning.armour.mass;
                    let mut exit = pilot
                        .exit(&v.instance, shape, &entry, &world, mass, false)
                        .unwrap();
                    assert!(exit.released && !exit.control);
                    assert_eq!(exit.restored, Some(Weapon::Chain));
                    assert_eq!(exit.sound.as_deref(), Some("unmountvehiclesound"));
                    assert_eq!(exit.remount, Some(4000));
                    assert!(((exit.position.unwrap() - seat).length() - 3.).abs() < 0.005);
                    assert!((exit.impulse.length() / mass - 3.).abs() < 0.005);
                    assert!(exit.triggers.values().all(|t| !*t));
                    assert!(pilot.reenable(&mut exit).unwrap());
                    assert!(entry
                        .commands
                        .iter()
                        .flatten()
                        .any(|v| v.text().is_ok_and(|s| s.eq_ignore_ascii_case("pilot"))));
                }
                for (profile, large) in [(2, false), (0, true)] {
                    let denied = enter(profile, large, false, false, seat);
                    assert!(!denied.control && denied.node.is_none());
                    assert!(denied.message.is_some());
                    assert_eq!(denied.reset, Some(2000));
                }
                for (station, occupied, feet) in [
                    (true, false, seat),
                    (false, true, seat),
                    (false, false, seat + UP * 5.),
                ] {
                    let denied = enter(0, false, station, occupied, feet);
                    assert!(denied.node.is_none() && !denied.control);
                }
                let shots = settings.vehicle_fire_trace(&t, 0).unwrap().shots;
                assert_eq!(shots.len(), 9);
                assert_eq!(shots[0].time_ms, 64);
                for (i, shot) in shots.iter().enumerate() {
                    assert_eq!(shot.slot, 2 + (i as u32 % 2));
                    let side = if i % 2 == 0 { -1.93 } else { 1.93 };
                    assert!((shot.offset[0] - side).abs() < 0.001);
                    assert!((shot.offset[1] - 2.15027).abs() < 0.001);
                    assert!((shot.direction[1] - 1.).abs() < 0.001);
                    assert!(shot.time_ms <= 1200);
                }
                for pair in shots.windows(2) {
                    assert_eq!(pair[1].time_ms - pair[0].time_ms, 136);
                    assert!(pair[1].energy < pair[0].energy);
                }
                let mounts = &v.instance.mounted_images;
                assert_eq!(mounts[&0], "scoutchaingunparam");
                assert_eq!(mounts[&2], "scoutchaingunimage");
                assert_eq!(mounts[&3], "scoutchaingunpairimage");
                // Aim a registered round down through the source hull at a practice player.
                assert!(c
                    .range
                    .place(&world, &settings.damage, v.origin, UP * -1., 0));
                let V(dx, dy, dz) = v.local(UP * -1.);
                let mut round = shots.into_iter().next().unwrap();
                round.offset = [0.; 3];
                round.direction = [dx, dy, dz];
                c.tracking.vehicles[0].shots.push(round);
                c.step_bolts(&world, 0.032, V::default(), &mut V::default());
                let expected =
                    settings.shrike.damage * settings.damage.profiles[0].shrike.unwrap_or(1.);
                assert!(
                    (c.range.frame().last_damage - expected).abs() < 1e-5,
                    "{:?} vs {expected}",
                    c.range.frame().last_damage
                );
                assert_eq!(
                    c.vehicle_audio(ground, V(1., 0., 0.)).0[0],
                    settings.shrike.impact
                );
                assert_eq!(c.vehicle_audio(ground, V(1., 0., 0.)).0, [0; 4]);
                c.step_bolts(&world, 0.04, V::default(), &mut V::default());
                assert!(c.bolts.is_empty());
                let vehicle = &settings.vehicles[model];
                let impact = |speed| {
                    vehicle
                        .rules
                        .update(
                            State::default(),
                            ground,
                            None,
                            Change::Impact {
                                origin: ground,
                                delta: UP * speed,
                            },
                            0,
                        )
                        .unwrap()
                };
                assert_eq!(impact(10.).damage, 0.);
                assert!(impact(11.).damage > 0.);
                assert_eq!(impact(100.).condition, Condition::Destroyed);
                // Fly a fresh hull into a plane just below its bottom corners.
                for (speed, expected) in [(16., 1), (30., 0)] {
                    let mut crash = Combat::new(Water::default(), settings.clone());
                    crash.load_vehicles(&t).unwrap();
                    let b = &mut crash.tracking.vehicles[0];
                    let V(nx, ny, nz) = b.local(UP);
                    let bottom =
                        b.center - UP * (b.half.dot(V(nx.abs(), ny.abs(), nz.abs())) + 0.05);
                    let mut plane = World::empty();
                    plane.insert(
                        bottom + V(-50., -50., 0.),
                        bottom + V(50., -50., 0.),
                        bottom + V(0., 50., 0.),
                    );
                    b.motion.velocity = UP * (-speed);
                    b.damage.energy = 0.;
                    crash
                        .flight_step(
                            &plane,
                            Some((
                                0,
                                Controls {
                                    forward: 1.,
                                    ..Default::default()
                                },
                            )),
                            0.008,
                        )
                        .unwrap();
                    let b = &crash.tracking.vehicles[0];
                    assert!(b.damage.damage > 0.);
                    let listener = b.origin;
                    assert_eq!(
                        crash.vehicle_audio(listener, UP).0[0],
                        pilot.crash[expected].1
                    );
                    assert_eq!(crash.vehicle_audio(listener, UP).0, [0; 4]);
                }
                assert!(!c.bolt_hits[0]
                    .burst_frame(settings.shrike_burst.as_ref().unwrap())
                    .is_empty());
            }
            let mut sim = crate::movement::Simulation::new(&t, &mesh, settings.clone());
            sim.set_mission_water(&sky);
            assert!(sim.place(t.start_eye), "{map}");
            let mut moved = false;
            for _ in 0..20 {
                let state = sim.advance(
                    0.016,
                    crate::movement::Input {
                        forward: 1.,
                        ..Default::default()
                    },
                );
                moved |= (state.eye[1] - t.start_eye[1]).abs() > 0.05;
                assert!(state.eye[0].abs() > 1024.);
            }
            assert!(moved, "{map}");
        }
    }
    #[test]
    #[ignore = "requires local installer"]
    fn alcatraz_mission_vehicle_lock() {
        let (inv, s) = Inventory::load_game(std::path::Path::new(INSTALLER)).unwrap();
        assert_eq!(s.vehicles.len(), 6);
        let t = inv.terrain("alcatraz").unwrap();
        let sky = inv.sky("alcatraz").unwrap();
        let mut mesh = inv.interiors(&t.instances).unwrap();
        let world = World::new(&t, &mesh, &s.ground);
        let mut sim = crate::movement::Simulation::new(&t, &mesh, s.clone());
        sim.set_mission_water(&sky);
        let count = mesh.vertices.len();
        sim.append_vehicle_scene(&inv, &mut mesh, &t).unwrap();
        let mut first = [[0.; 8]; 120];
        let joints = sim.deployment_pose(&mut first);
        assert!(joints > 3);
        assert!(first[..joints].iter().any(|j| j[7] < 0.));
        assert!(mesh.vertices[count..]
            .iter()
            .all(|v| v[7] < (joints + 2) as f32));
        assert!(mesh.vertices.len() > count);
        let mut water = Water::from_environment(sky.settings);
        water.kind = sky.liquid_type;
        water.bottom = sky.liquid_bottom;
        let mut c = Combat::new(water, s);
        c.load_vehicles(&t).unwrap();
        assert_eq!(c.tracking.vehicles.len(), 2);
        assert_eq!(
            c.tracking.vehicle_fields.global_value("$NumVehiclesDeploy"),
            Some(&crate::script::runtime::Val::Num(0.))
        );
        let command = &c.tracking.vehicles[1].deployment.as_ref().unwrap().command;
        assert_eq!(command.delay, 0);
        assert_eq!(command.args[1].number().unwrap(), 1.);
        c.deploy_vehicles(&world, 0).unwrap();
        let mpb = &c.tracking.vehicles[1].instance;
        assert!(mpb.immobilized && !mpb.mountable && mpb.powered);
        let equipment = c.tracking.vehicles[1].equipment.as_ref().unwrap();
        assert!(equipment.frozen);

        assert_eq!(equipment.shapes.len(), 2);
        assert!(equipment.trigger.is_some());
        assert!(!equipment.ready);
        assert_eq!(mpb.name, "Jericho");
        assert_eq!(mpb.sensor, "mpbdeployedsensor");
        assert_eq!(mpb.rate, 1.);
        assert_eq!(mpb.sequence(1), None);
        let pad = equipment.trigger.as_ref().unwrap().origin;
        let voices = c.settings.mission.as_ref().unwrap().voices.clone();
        let right = V(1., 0., 0.);
        let (initial, mix) = c.vehicle_audio(pad - right * 8., right);
        assert!(initial.contains(&voices["mobilebasedeploysound"]));
        assert!(initial.contains(&voices["mobilebaseturretdeploysound"]));
        assert!(mix[0][0] > 0. && mix[0][1] > 0.);
        assert_eq!(c.vehicle_audio(pad, right).0, [0; 4]);
        assert!(sim.place([pad.0, pad.1, pad.2 + 5.]));
        assert_eq!(sim.vehicle_attachments().count(), 2);
        assert!(sim.queue_loadout(1));
        for _ in 0..770 {
            sim.advance(0.008, Default::default());
        }
        let mut moving = [[0.; 8]; 120];
        assert_eq!(sim.deployment_pose(&mut moving), joints);
        assert!(moving[..joints].iter().any(|j| j[7] < 0.));
        assert_ne!(moving, first);
        sim.advance(0.008, Default::default());
        sim.deployment_pose(&mut moving);
        assert!(moving[..joints].iter().all(|j| j[7] > 0.));
        for _ in 771..900 {
            sim.advance(0.008, Default::default());
        }
        assert_ne!(sim.loadout_indices().0, 1);
        for _ in 0..300 {
            sim.advance(0.008, Default::default());
        }
        assert_eq!(sim.loadout_indices().0, 1);
        let mut opened = [[0.; 8]; 120];
        sim.deployment_pose(&mut opened);
        assert!(opened.iter().flatten().all(|v| v.is_finite()));
        assert!(first
            .iter()
            .zip(moving)
            .zip(opened)
            .any(|((a, b), c)| a[7] < 0. && b != c));
        let mut stations = crate::station::Stations::new(&t, &mesh, c.settings.station.as_ref());
        assert_eq!(
            stations.tick(pad, V::default(), &mut c, 0.008),
            crate::station::Service::Free
        );
        c.deploy_vehicles(&world, 6166).unwrap();
        assert_eq!(c.vehicle_audio(pad, right).0, [0; 4]);
        c.deploy_vehicles(&world, 1).unwrap();
        assert_eq!(
            c.vehicle_audio(pad, right).0,
            [voices["mobilebasestationdeploysound"], 0, 0, 0]
        );
        c.deploy_vehicles(&world, 1166).unwrap();
        assert!(!c.tracking.vehicles[1].equipment.as_ref().unwrap().ready);
        c.deploy_vehicles(&world, 1).unwrap();
        assert!(c.tracking.vehicles[1].equipment.as_ref().unwrap().ready);
        let mut user = Combat::new(water, c.settings.clone());
        std::mem::swap(&mut user.tracking, &mut c.tracking);
        user.queued_loadout = 1;
        let crate::station::Service::EnterField(standing) =
            stations.tick(pad, V::default(), &mut user, 0.008)
        else {
            panic!("no station entry")
        };
        assert!(!stations.visit.activated);
        assert_eq!(
            user.vehicle_audio(pad, right).0,
            [voices["mobilebaseinventoryactivatesound"], 0, 0, 0]
        );
        assert_eq!(user.vehicle_audio(pad, right).0, [0; 4]);
        assert!((standing.2 - pad.2 - 0.8).abs() < 0.001);
        for _ in 0..12 {
            stations.tick(standing, V::default(), &mut user, 0.008);
        }
        assert!(user.station_cloaked);
        for _ in 0..210 {
            stations.tick(standing, V::default(), &mut user, 0.008);
        }
        assert!(!user.station_cloaked);
        assert!(user.carries(Weapon::Rifle));
        stations.tick(standing + UP * 5., V::default(), &mut user, 0.008);
        assert!(!stations.occupied());
        std::mem::swap(&mut user.tracking, &mut c.tracking);
        c.select(Weapon::Missile);
        let [x, y, z] = t.start_eye;
        let eye = V(x, y, z);
        let center = c.tracking.vehicles[1].center;
        let delta = center - eye;
        let aim = delta * (1. / delta.length());
        let target = Target::Vehicle(1);
        assert_eq!(
            c.sweep(&world, eye, delta, None, None)
                .unwrap()
                .seek_target(),
            Some(target)
        );
        assert!(c
            .ray_cast(&world, eye, delta, crate::collision::PLAYER_MASK)
            .is_none());
        for _ in 0..150 {
            c.tick(0.008, &world, eye, &mut V::default(), aim);
        }
        // The Havoc bounds dip into the authored river. The MPB stays dry.
        assert_eq!(c.tracking.vehicles[0].state.heat(), 0.);
        assert_eq!(c.tracking.vehicles[1].state.heat(), 1.);
        assert_eq!(c.tracking.locked, Some(Lock::Object(target)));
        let initial = c.tracking.vehicles[1].damage.energy;
        c.input(true);
        c.tick(0.008, &world, eye, &mut V::default(), aim);
        c.input(false);
        assert_eq!(c.tracking.guidance[0], Some(Lock::Object(target)));
        for _ in 0..220 {
            c.tick(0.008, &world, eye, &mut V::default(), aim);
            if c.shots[0].is_none() {
                break;
            }
        }
        assert!(c.shots[0].is_none());
        println!(
            "Initial {initial}, impact {:?}",
            c.tracking.vehicles[1].damage
        );
        assert!((c.tracking.vehicles[1].damage.energy - 400.).abs() < 0.001);
        assert_eq!(c.tracking.vehicles[1].damage.damage, 0.);
        c.water.z = center.2 + 1.;
        c.tick(0.008, &world, eye, &mut V::default(), aim);
        assert_eq!(c.tracking.vehicles[1].state.heat(), 0.);
        assert_eq!(c.tracking.locked, None);
        c.water = water;
        for _ in 0..100 {
            c.tick(0.008, &world, eye, &mut V::default(), aim);
        }
        assert_eq!(c.tracking.locked, Some(Lock::Object(target)));
        let before = c.tracking.vehicles[1].damage.energy;
        c.step_vehicles(32).unwrap();
        assert!((c.tracking.vehicles[1].damage.energy - before - 1.).abs() < 0.001);
        c.step_vehicles(6000).unwrap();
        assert_eq!(c.tracking.vehicles[1].instance.sequence(1), Some("ambient"));
        assert_eq!(
            c.tracking.vehicles[0].instance.sequence(2),
            Some("activate")
        );
        let hit = super::super::Hit {
            slot: Weapon::Missile as usize,
            owner: None,
            amount: 20.,
            point: center,
            momentum: V::default(),
        };
        for (name, model) in c.settings.vehicles.iter() {
            let result = model
                .rules
                .update(State::default(), center, None, Change::Hit(hit), 0)
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(result.condition, Condition::Destroyed, "{name}");
        }
        let prior = c.tracking.vehicles[1].damage.energy;
        c.water.kind = crate::LiquidType::Lava;
        c.water.z = center.2 + 1.;
        c.step_vehicles(8).unwrap();
        assert!(c.tracking.vehicles[1].damage.energy < prior);
        c.water = water;
        let health = c.status.health;
        let near = c.tracking.vehicles[1].origin + UP;
        c.hit_vehicle(1, hit);
        c.tick(0.008, &world, near, &mut V::default(), aim);
        assert_eq!(c.tracking.locked, None);
        assert_eq!(
            c.tracking.vehicles[1].damage.condition,
            Condition::Destroyed
        );
        assert!(!c.callback_error);
        let fx = &c.settings.vehicles["mobilebasevehicle"];
        let point = c.tracking.vehicles[1].origin;
        assert!(c.status.effects[32..]
            .iter()
            .any(|e| e[..3] == [point.0, point.1, point.2] && e[3] < 0. && e[4] == fx.duration));
        assert!(c.settings.sounds[fx.voice as usize - 1]
            .path
            .ends_with("/vehicle_explosion.wav"));
        let removal = c.tracking.vehicles[1].removal.as_ref().unwrap();
        assert!(removal.frozen);
        assert_eq!(removal.avoid, Some(500));
        assert!((health - c.status.health - 0.5).abs() < 0.001);
        assert_eq!(removal.disabled.len(), 2);
        assert_eq!(removal.detached.len(), 2);
        let station = removal.detached[0];
        let (audio, mix) = c.vehicle_audio(near, right);
        assert!(audio.contains(&c.settings.vehicles["mobilebasevehicle"].voice));
        assert!(mix[0][0] > 0.);
        assert_eq!(c.vehicle_audio(near, right).0, [0; 4]);
        let remaining = c.status.health;
        let advance = |c: &mut Combat, ms| {
            c.step_removals(&world, near, &mut V::default(), ms)
                .unwrap()
        };
        advance(&mut c, 499);
        assert_eq!(c.vehicle_smoke().iter().map(|v| v.len()).sum::<usize>(), 70);
        assert_eq!(c.tracking.vehicles[1].center, center);
        advance(&mut c, 1);
        assert!((c.tracking.vehicles[1].center.2 - center.2 - 2000.).abs() < 0.01);
        assert_eq!(c.status.health, remaining);
        assert_eq!(c.vehicle_motion(1, Some(station)).2, V::default());
        let (_, _, shift) = c.vehicle_motion(1, None);
        assert!(shift.2 > 1999.);
        // A purchased vehicle can already occupy a team slot at removal.
        use crate::script::runtime::Val;
        let id = c.tracking.vehicles[0].instance.object();
        let total = "$VehicleTotalCount[2,HAPCFlyer]";
        let slot = "$VehicleInField[2,HAPCFlyer,1]";
        c.tracking.vehicle_fields.put(id, "team", Val::Num(2.));
        c.tracking.vehicle_fields.global(total, Val::Num(2.));
        c.tracking.vehicle_fields.global(slot, Val::Object(id));
        c.hit_vehicle(0, hit);
        advance(&mut c, 0);
        advance(&mut c, 499);
        assert!(!c.tracking.vehicles[0]
            .removal
            .as_ref()
            .unwrap()
            .deleted(None));
        advance(&mut c, 1);
        assert!(c.tracking.vehicles[0]
            .removal
            .as_ref()
            .unwrap()
            .deleted(None));
        assert!(c.vehicle_motion(0, None).1);
        assert!(c.tracking.vehicles[0].instance.removed);
        assert_eq!(
            c.tracking.vehicle_fields.global_value(total),
            Some(&Val::Num(1.))
        );
        assert_eq!(
            c.tracking.vehicle_fields.global_value(slot),
            Some(&Val::Num(0.))
        );
        assert!(c.tracking.vehicles[0].instance.sensor.is_empty());
        assert!(c.tracking.vehicles[0]
            .intersect(c.tracking.vehicles[0].center, UP)
            .is_none());
        advance(&mut c, 1000);
        assert!(c.vehicle_motion(1, Some(station)).1);
        assert!(c.vehicle_motion(1, None).1);
        assert!(c.tracking.vehicles[1].instance.removed);
        assert!(c.tracking.vehicles[1].instance.sensor.is_empty());
        advance(&mut c, 110);
        assert_eq!(
            c.tracking.vehicle_fields.global_value(total),
            Some(&Val::Num(1.))
        );
        assert!(c.vehicle_smoke().iter().all(|v| v.is_empty()));
        assert!(c.tracking.vehicles[1]
            .removal
            .as_ref()
            .unwrap()
            .deleted(None));
    }
}
