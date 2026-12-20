//! Transfer local control only after the vehicle contact script selects a seat.
use super::{Input, Simulation, DT, V};
use crate::settings::vehicle::pilot::{Contact, Entry};

pub(super) struct Ride {
    pub(super) index: usize,
    entry: Entry,
}
#[derive(Default)]
pub(super) struct Cockpit {
    pub bodies: Vec<crate::Shape>,
    look: [f32; 2],
    pub(super) mounted: Option<Ride>,
    cooldown: Option<Ride>,
    warning: Option<Ride>,
}
impl Simulation {
    pub fn pilot_look(&mut self, delta: [f32; 2]) {
        if self.cockpit.mounted.is_some() && delta.iter().all(|a| a.is_finite()) {
            for (pending, d) in self.cockpit.look.iter_mut().zip(delta) {
                *pending += d;
            }
        }
    }
    pub fn pilot_right(&self) -> [f32; 3] {
        self.cockpit.mounted.as_ref().map_or([1., 0., 0.], |r| {
            crate::shape::rotate(self.cockpit.bodies[r.index].rotation, [1., 0., 0.])
        })
    }
    pub fn pilot_status(&self) -> Option<(f32, f32)> {
        self.combat
            .flight_status(self.cockpit.mounted.as_ref()?.index)
    }
    pub fn pilot_view(&self) -> Option<[f32; 2]> {
        let V(x, y, z) = self.cockpit.mounted.as_ref()?.entry.forward;
        Some([x.atan2(y), z.atan2(x.hypot(y))])
    }
    pub(super) fn pilot_eye(&self) -> Option<V> {
        self.cockpit.mounted.as_ref().map(|r| r.entry.eye)
    }
    pub(super) fn clear_pilot(&mut self) {
        if let Some(ride) = self.cockpit.mounted.take() {
            self.combat.pilot_fire(ride.index, false);
        }
        self.combat.pilot_seat = None;
        self.cockpit.look = [0.; 2];
        self.cockpit.cooldown = None;
        self.cockpit.warning = None;
    }
    fn leave_seat(&mut self, forced: bool) -> Result<(), String> {
        let ride = self.cockpit.mounted.as_ref().ok_or("no pilot")?;
        let index = ride.index;
        let (pilot, instance) = self.combat.pilot_bindings(index).ok_or("missing pilot")?;
        let mass = self.combat.settings.tuning.armour.mass;
        let entry = pilot.exit(
            instance,
            &self.cockpit.bodies[index],
            &ride.entry,
            &self.world,
            mass,
            forced,
        )?;
        self.pos = entry.position.ok_or("missing dismount point")?;
        self.last = self.pos;
        self.velocity = entry.impulse * (1. / mass);
        self.pickup_notice.sound = pilot.sound(&entry);
        self.combat.pilot_seat = None;
        self.combat.pilot_release(index, &entry);
        self.cockpit.mounted = None;
        self.wait_for_release = true;
        self.pending_jump = false;
        if let Some(weapon) = entry.restored {
            self.combat.select(weapon);
        }
        self.cockpit.cooldown = Some(Ride { index, entry });
        Ok(())
    }
    pub(super) fn eject_pilot(&mut self) -> Result<(), String> {
        let Some(ride) = &self.cockpit.mounted else {
            return Ok(());
        };
        let Some(event) = self.combat.take_ejection(ride.index) else {
            return Ok(());
        };
        self.leave_seat(event.forced)?;
        self.velocity =
            self.velocity + event.impulse * (1. / self.combat.settings.tuning.armour.mass);
        if let Some(hit) = event.damage {
            self.combat.crash_damage(hit);
        }
        Ok(())
    }
    pub(super) fn pilot_step(&mut self, input: Input) -> Result<bool, String> {
        let ms = (DT * 1000.).round() as u32;
        if let Some(ride) = &mut self.cockpit.cooldown {
            let delay = ride
                .entry
                .remount
                .as_mut()
                .ok_or("missing remount schedule")?;
            *delay = delay.saturating_sub(ms);
            if *delay == 0 {
                let (pilot, _) = self
                    .combat
                    .pilot_bindings(ride.index)
                    .ok_or("missing vehicle")?;
                if pilot.reenable(&mut ride.entry)? {
                    self.cockpit.cooldown = None;
                }
            }
        }
        if let Some(ride) = &mut self.cockpit.warning {
            let delay = ride.entry.reset.as_mut().ok_or("missing message reset")?;
            *delay = delay.saturating_sub(ms);
            if *delay == 0 {
                let (pilot, _) = self
                    .combat
                    .pilot_bindings(ride.index)
                    .ok_or("missing vehicle")?;
                if pilot.reset_notice(&mut ride.entry)? {
                    self.cockpit.warning = None;
                }
            }
        }
        let look = std::mem::take(&mut self.cockpit.look);
        let controls = self
            .cockpit
            .mounted
            .as_ref()
            .filter(|_| !self.pending_jump)
            .map(|ride| {
                (
                    ride.index,
                    crate::combat::vehicles::Controls {
                        forward: input.forward,
                        right: input.right,
                        jet: input.jet,
                        look,
                    },
                )
            });
        self.combat.flight_step(&self.world, controls, DT)?;
        for (i, shape) in self.cockpit.bodies.iter_mut().enumerate() {
            if let Some((V(x, y, z), rotation)) = self.combat.flight_pose(i) {
                shape.rotation = rotation;
                shape.position = [x, y, z];
            }
        }
        if let Some(ride) = &mut self.cockpit.mounted {
            if self.combat.flight_pose(ride.index).is_some() {
                let (pilot, _) = self
                    .combat
                    .pilot_bindings(ride.index)
                    .ok_or("missing pilot")?;
                let shape = &self.cockpit.bodies[ride.index];
                let point = |node: &crate::Shape| -> Result<V, String> {
                    let [x, y, z] = shape.mounted(node).map_err(|e| e.to_string())?.position;
                    Ok(V(x, y, z))
                };
                let [x, y, z] = crate::shape::rotate(shape.rotation, [0., 1., 0.]);
                ride.entry.forward = V(x, y, z);
                ride.entry.eye = point(&pilot.eye)?;
                ride.entry.seat = point(&pilot.seat)?;
                self.pos = ride.entry.seat;
            }
            let alive = self
                .combat
                .pilot_fire(ride.index, input.fire && !self.pending_jump);
            // Leave the node occupied until onDestroyed has searched the scene.
            if !alive {
                return Ok(true);
            }
            let forced = self.combat.status.health <= 0.;
            if self.pending_jump || forced {
                self.leave_seat(forced)?;
                return Ok(false);
            }
            self.velocity = V::default();
            return Ok(true);
        }
        if self.cockpit.cooldown.is_some()
            || self.combat.status.health <= 0.
            || self.combat.remote.index.is_some()
        {
            return Ok(false);
        }
        let Some(index) = self.combat.pilot_nearby(self.pos) else {
            return Ok(false);
        };
        let (pilot, instance) = self.combat.pilot_bindings(index).ok_or("missing pilot")?;
        let entry = pilot.enter(
            instance,
            &self.cockpit.bodies[index],
            Contact {
                feet: self.pos,
                profile: self.combat.player_profile,
                weapon: self.combat.status.weapon,
                unarmed: self.combat.unarmed,
                first: self.combat.weapons.first().copied(),
                pack_on: self.combat.pack_trigger(),
                large: self.worn_pack().is_some_and(|k| {
                    self.combat
                        .settings
                        .toss
                        .as_ref()
                        .is_some_and(|t| t.scripts.large(k))
                }),
                in_station: self.stations.occupied(),
                occupied: false,
            },
        )?;
        if !entry.control {
            if self.cockpit.warning.is_none() {
                if let (Some(msg), Some(equipment)) =
                    (&entry.message, &self.combat.settings.equipment)
                {
                    self.pickup_notice = equipment.client_notice(std::slice::from_ref(msg))?;
                }
                if entry.reset.is_some() {
                    self.cockpit.warning = Some(Ride { index, entry });
                }
            }
            return Ok(false);
        }
        self.pickup_notice.sound = pilot.sound(&entry);
        self.cancel_deployment();
        self.stow_repair();
        self.combat.release_trigger();
        self.combat.stop_elf();
        self.combat.stop_targeter();
        if entry.stop_pack {
            self.combat.advance_pack(0., Some(false));
        }
        self.last = entry.seat;
        self.pos = entry.seat;
        self.velocity = V::default();
        self.pending_jump = false;
        self.jetting = false;
        self.support = None;
        self.combat.pilot_seat = Some((index, entry.node.ok_or("missing seat node")?));
        self.cockpit.mounted = Some(Ride { index, entry });
        Ok(true)
    }
}

#[test]
#[ignore = "requires local installer"]
fn live_shrike_contact_fire_exit_and_delayed_remount() {
    let (inv, settings) =
        crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    let terrain = inv.terrain("training3").unwrap();
    let mut mesh = inv.interiors(&terrain.instances).unwrap();
    let mut sim = Simulation::new(&terrain, &mesh, settings);
    sim.append_vehicle_scene(&inv, &mut mesh, &terrain).unwrap();
    let (pilot, _) = sim.combat.pilot_bindings(0).unwrap();
    let pose = &terrain.vehicles[0].transform;
    let [x, y, z] = pose.mounted(&pilot.seat).unwrap().position;
    let eye = pose.mounted(&pilot.eye).unwrap().position;
    assert!(sim.place([x, y, z + 5.]));
    let mut state = sim.advance(0.016, Input::default());
    assert!(sim.pilot_view().is_none());
    for _ in 0..150 {
        state = sim.advance(
            0.016,
            Input {
                jet: true,
                ..Default::default()
            },
        );
        if sim.pilot_view().is_some() {
            break;
        }
    }
    assert!(
        sim.pilot_view().is_some(),
        "feet {:?}, seat {:?}, armour {}",
        sim.pos,
        [x, y, z],
        sim.combat.player_profile
    );
    assert_eq!(state.eye, eye);
    assert!(sim.take_hud_notice().1.is_some());
    let ammo = state.combat.ammo;
    let initial = sim.combat.pilot_bindings(0).unwrap().1.energy;
    for _ in 0..15 {
        let state = sim.advance(
            0.016,
            Input {
                fire: true,
                ..Default::default()
            },
        );
        assert_eq!(state.combat.ammo, ammo);
    }
    assert!(sim.combat.pilot_bindings(0).unwrap().1.energy < initial);
    let yaw = sim.pilot_view().unwrap()[0];
    let (loops, idle) = sim.flight_audio(eye, yaw);
    assert!(loops[0] != loops[1] && idle[0][0] > 0. && idle[1][0] == 0.);
    assert_eq!(sim.flight_audio([0.; 3], yaw).1, [[0.; 2]; 2]);
    let (voices, mix) = sim.vehicle_audio(eye, yaw);
    assert!(voices[0] > 0 && voices[1] > 0);
    assert!(mix[0][1] * mix[1][1] < 0.);
    assert_eq!(sim.vehicle_audio(eye, yaw).0, [0; 4]);
    let segments = sim.tracers();
    let head = segments[35];
    let listener = [head[0], head[1], head[2]];
    let (voice, flight) = sim.bolt_audio(listener, yaw);
    assert_eq!(sim.bolt_audio(eye, yaw).1, [0.; 2]);
    assert!(sim.combat.settings.sounds[voice as usize - 1].looping && flight[0] > 0.);
    assert_eq!(
        segments.iter().filter(|s| s[7] == 6. && s[3] > 0.).count(),
        2
    );
    state = sim.advance(
        0.008,
        Input {
            jump: true,
            ..Default::default()
        },
    );
    assert!(sim.pilot_view().is_none());
    assert!(state.velocity[2] > 0.);
    assert!(sim.take_hud_notice().1.is_some());
    for _ in 0..499 {
        sim.pos = V(x, y, z);
        sim.advance(0.008, Input::default());
        assert!(sim.pilot_view().is_none());
    }
    assert_eq!(sim.bolt_audio(listener, yaw).1, [0.; 2]);
    sim.pos = V(x, y, z);
    sim.advance(0.008, Input::default());
    assert!(sim.pilot_view().is_some());
    let initial = sim.combat.pilot_bindings(0).unwrap().1.energy;
    for _ in 0..50 {
        state = sim.advance(
            0.008,
            Input {
                jet: true,
                ..Default::default()
            },
        );
    }
    assert!(state.eye[2] > eye[2] + 2., "{:?} vs {eye:?}", state.eye);
    assert!(sim.combat.pilot_bindings(0).unwrap().1.energy < initial);
    assert!(sim.flight_audio(state.eye, yaw).1[1][0] > 0.);
    let start = state.eye;
    for _ in 0..80 {
        state = sim.advance(
            0.008,
            Input {
                forward: 1.,
                jet: true,
                fire: true,
                ..Default::default()
            },
        );
    }
    let advance = (state.eye[0] - start[0]) * yaw.sin() + (state.eye[1] - start[1]) * yaw.cos();
    assert!(advance > 3., "{advance}");
    let (speed, fraction) = sim.pilot_status().unwrap();
    assert!(speed > 10. && (0.0..1.).contains(&fraction));
    let (pilot, _) = sim.combat.pilot_bindings(0).unwrap();
    let moved = &sim.cockpit.bodies[0];
    assert_eq!(state.eye, moved.mounted(&pilot.eye).unwrap().position);

    let shift = sim.combat.vehicle_motion(0, None).2;
    assert!((shift.2 - (state.eye[2] - eye[2])).abs() < 0.001);
    assert_eq!(pilot.flight.angle, std::f32::consts::PI);
    let original_yaw = sim.pilot_view().unwrap()[0];
    sim.pilot_look([1.6, 0.9]);
    for _ in 0..75 {
        state = sim.advance(
            0.008,
            Input {
                fire: true,
                forward: 1.,
                ..Default::default()
            },
        );
    }
    assert_eq!(sim.flight_audio(state.eye, yaw).1[1][0], 0.);
    let [heading, pitch] = sim.pilot_view().unwrap();
    assert!(
        (heading - original_yaw).sin() > 0.05 && pitch > 0.01,
        "{original_yaw} {heading} {pitch}"
    );
    let right = sim.pilot_right();
    assert!(right[2] < -0.001, "{right:?}");
    let (pilot, _) = sim.combat.pilot_bindings(0).unwrap();
    let moved = &sim.cockpit.bodies[0];
    assert_eq!(state.eye, moved.mounted(&pilot.eye).unwrap().position);
    let [x, y, z] = moved.mounted(&pilot.seat).unwrap().position;
    let mut poses = [[0.; 8]; 120];
    assert_eq!(sim.deployment_pose(&mut poses), 1);
    let [a, b, c, d, dx, dy, dz, hidden] = poses[0];
    assert!(hidden < 0.);
    let rotated = crate::shape::rotate([a, b, c, d], eye);
    for i in 0..3 {
        assert!((rotated[i] + [dx, dy, dz][i] - state.eye[i]).abs() < 0.002);
    }
    sim.reset();
    sim.deployment_pose(&mut poses);
    assert!(poses[0][7] > 0.);
    assert!(sim.pilot_view().is_none());
    sim.combat.player_profile = 2;
    sim.pos = V(x, y, z);
    sim.advance(0.008, Input::default());
    assert!(sim.pilot_view().is_none());
    let (line, sound) = sim.take_hud_notice();
    assert!(line.contains("pilot"), "{line}");
    assert!(sound.is_some());
    sim.advance(0.008, Input::default());
    assert_eq!(sim.take_hud_notice(), Default::default());
}

#[test]
#[ignore = "requires local installer"]
fn occupied_shrike_destruction_ejects_and_applies_only_crash_damage() {
    let (inv, settings) =
        crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    let terrain = inv.terrain("training3").unwrap();
    let mesh = inv.interiors(&terrain.instances).unwrap();
    let mut sim = Simulation::new(&terrain, &mesh, settings);
    let (pilot, _) = sim.combat.pilot_bindings(0).unwrap();
    let [x, y, z] = terrain.vehicles[0]
        .transform
        .mounted(&pilot.seat)
        .unwrap()
        .position;
    sim.pos = V(x, y, z);
    sim.advance(0.008, Input::default());
    assert!(sim.pilot_view().is_some());
    let before = sim.combat.status.health;
    sim.combat.hit_vehicle(
        0,
        crate::combat::Hit {
            slot: crate::settings::shield::GROUND,
            point: sim.pos,
            amount: 100.,
            momentum: V::default(),
            owner: None,
        },
    );
    let result = sim.advance(0.008, Input::default());
    assert!(!sim.combat.callback_error);
    assert!(sim.pilot_view().is_none());
    assert!(sim.cockpit.cooldown.is_some());
    assert!(result.velocity[2] > 3., "{:?}", result.velocity);
    assert!(
        (before - result.combat.health - 0.4).abs() < 0.001,
        "{before} {:?}",
        result.combat.health
    );
    assert!(sim.combat.pilot_seat.is_none());
    assert_eq!(
        sim.advance(0.008, Input::default()).combat.health,
        result.combat.health
    );
}
