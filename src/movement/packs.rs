//! Native contact and physics for scripted pack throws and pickups.
use super::{Simulation, DT, UP, V};
use crate::combat::{Weapon, WeaponTable};
use crate::settings::{pack_transfer::Contact, Pack, SensorKind};

pub(crate) struct Drop<K = Pack> {
    pub(crate) serial: u32,
    immersed: Option<crate::LiquidType>,
    fields: crate::script::runtime::Fields,
    yaw: f32,
    pub(crate) kind: K,
    pub(crate) pos: V,
    velocity: V,
    pub(crate) ammo: WeaponTable<i32>,
    pub(crate) contents: crate::settings::pack_transfer::Contents,
    life: f32,
    fade: f32,
    pub(crate) sensors: u32,
    age: f32,
    resting: bool,
    timeout: bool,
}

enum Step {
    Moving,
    Contact,
    Expired,
}
impl<K: Copy> Drop<K> {
    #[cfg(test)]
    pub(crate) fn resting(kind: K, pos: V) -> Self {
        Self {
            serial: 1,
            kind,
            pos,
            immersed: None,
            fields: Default::default(),
            yaw: 0.,
            velocity: V::default(),
            ammo: Default::default(),
            contents: Default::default(),
            life: 60.,
            fade: 1.,
            sensors: 0,
            age: 1.,
            resting: true,
            timeout: false,
        }
    }
    pub(crate) fn frame(&self) -> (K, [f32; 4], f32) {
        (
            self.kind,
            [
                self.pos.0,
                self.pos.1,
                self.pos.2,
                ((self.life - self.age) / self.fade).clamp(0., 1.),
            ],
            self.yaw,
        )
    }
    fn step(
        &mut self,
        physics: &crate::settings::pack::Physics,
        gravity: f32,
        water: crate::combat::Water,
        world: &crate::collision::World,
        center: V,
        size: V,
    ) -> Step {
        self.advance(physics, gravity, water, world, Some((center, size)))
    }
    fn advance(
        &mut self,
        physics: &crate::settings::pack::Physics,
        gravity: f32,
        water: crate::combat::Water,
        world: &crate::collision::World,
        visitor: Option<(V, V)>,
    ) -> Step {
        let p = self;
        p.age += DT;
        if p.age >= p.life || p.pos.2 < -100. {
            return Step::Expired;
        }
        if !p.resting {
            p.velocity.2 -= gravity * DT;
            let delta = p.velocity * DT;
            if let Some((point, n)) = contact(world, p.pos, delta) {
                p.pos = point + n * 0.01;
                let normal = p.velocity.dot(n);
                let slide = p.velocity.planar(n);
                let speed = slide.length();
                let friction = (physics.friction * normal.abs() / speed.max(0.001)).min(1.);
                p.velocity = slide * (1. - friction) - n * (normal * physics.bounce);
                p.resting = n.2 > 0.6 && p.velocity.length() < 0.4;
            } else {
                p.pos = p.pos + delta
            }
        }
        match physics.liquid.deleted_on_crossing(
            water,
            p.pos,
            p.yaw,
            &mut p.immersed,
            &mut p.fields,
        ) {
            Ok(true) => return Step::Expired,
            Ok(false) => {}
            Err(e) => {
                eprintln!("Item liquid callback failed {e}");
                return Step::Moving;
            }
        }
        if visitor.is_some_and(|(center, size)| p.contact(world, center, size, physics.radius)) {
            Step::Contact
        } else {
            Step::Moving
        }
    }
    pub(crate) fn replay_step(
        &mut self,
        physics: &crate::settings::pack::Physics,
        gravity: f32,
        water: crate::combat::Water,
        world: &crate::collision::World,
    ) -> bool {
        !matches!(
            self.advance(physics, gravity, water, world, None),
            Step::Expired
        )
    }
    pub(crate) fn replay_pose(&mut self, point: V, velocity: V, yaw: f32, fixed: bool) {
        self.pos = point;
        self.velocity = velocity;
        self.resting = velocity == V::default();
        self.yaw = yaw;
        if fixed {
            self.life = f32::INFINITY;
            self.timeout = false;
        }
    }
    pub(crate) fn contact(
        &self,
        world: &crate::collision::World,
        center: V,
        size: V,
        radius: f32,
    ) -> bool {
        let p = self;
        let d = p.pos - center;
        !((p.timeout && p.age < 0.5)
            || d.0.hypot(d.1) > size.0 * 0.5 + radius
            || d.2.abs() > size.2 * 0.5 + radius
            || world.cast(center, d).is_some())
    }
}
// The throw position follows the bottom centre of the upright mesh. A
// centre ray alone slips through grating and off the edges of station pads.
fn contact(world: &crate::collision::World, pos: V, delta: V) -> Option<(V, V)> {
    let mut hit = world.cast_normal(pos, delta);
    if delta.2 < 0. {
        const R: f32 = 0.14;
        for offset in [V(R, 0., 0.), V(-R, 0., 0.), V(0., R, 0.), V(0., -R, 0.)] {
            let Some((point, normal)) = world.cast_normal(pos + offset, delta) else {
                continue;
            };
            if normal.2 > 0.6 && hit.is_none_or(|(p, _)| point.2 > p.2) {
                hit = Some((point - offset, normal));
            }
        }
    }
    hit
}

#[derive(Debug, PartialEq, Eq)]
pub enum DeployError {
    Unavailable,
    Limit,
    OutOfReach,
    Obstructed,
}

fn script_error(e: String) -> DeployError {
    eprintln!("Deployment callback failed: {e}");
    DeployError::Unavailable
}
impl Simulation {
    // A tap is also used by the windowless simulation. AppKit sends both edges.
    pub fn toggle_pack(&mut self) {
        if self.pack_key(true, 0., 0.).is_ok() {
            let _ = self.pack_key(false, 0., 0.);
        }
    }
    pub fn take_deployment_notice(&mut self) -> (String, Option<&[u8]>) {
        let notice = std::mem::take(&mut self.preview.notice);
        self.resolve_notice(notice)
    }
    pub fn take_hud_notice(&mut self) -> (String, Option<&[u8]>) {
        if !self.preview.notice.line.is_empty() || self.preview.notice.sound.is_some() {
            return self.take_deployment_notice();
        }
        if let Some(notice) = self.stations.visit.notice.take() {
            return self.resolve_notice(notice);
        }
        if self.combat.pack_notice != Default::default() {
            let notice = std::mem::take(&mut self.combat.pack_notice);
            return self.resolve_notice(notice);
        }
        if let Some(notice) = self.hunters.as_mut().and_then(|mode| mode.take_notice()) {
            return self.resolve_notice(notice);
        }
        let notice = std::mem::take(&mut self.pickup_notice);
        self.resolve_notice(notice)
    }
    fn resolve_notice(
        &mut self,
        notice: crate::settings::equipment::Notice,
    ) -> (String, Option<&[u8]>) {
        if let Some(chat) = self.chat.as_mut() {
            for (line, color) in notice.rows() {
                if let Err(e) = chat.push(line, color) {
                    eprintln!("chat message: {e}");
                    self.combat.callback_error = true;
                }
            }
        }
        (
            notice.line,
            notice
                .sound
                .and_then(|path| self.combat.settings.equipment.as_ref()?.message_clip(&path)),
        )
    }
    pub fn pack_key(&mut self, down: bool, yaw: f32, pitch: f32) -> Result<(), DeployError> {
        let pack = self.worn_pack();
        if self.combat.status.health <= 0. {
            self.cancel_deployment();
            return Ok(());
        }
        // A new key press cancels a stale hold after focus or menu changes.
        if down {
            self.cancel_deployment();
        }
        let deployable = pack
            .is_some_and(|p| p.sensor().is_some() || p.turret().is_some() || p == Pack::Inventory);
        let trigger = if deployable {
            self.preview.trigger
        } else if pack == Some(Pack::Repair) {
            self.repair_trigger()
        } else {
            self.combat.pack_trigger()
        };
        let scripts = self
            .combat
            .settings
            .pack_use
            .as_ref()
            .ok_or(DeployError::Unavailable)?;
        let (effect, command) = scripts
            .input_with_charge(
                down,
                pack,
                trigger,
                self.stations.occupied(),
                self.deploy_requested,
                self.combat.charge.as_ref().and_then(|c| c.armed()),
            )
            .map_err(script_error)?;
        self.deploy_requested = effect.deploy;
        if let Some(command) = command {
            let (s, c) = yaw.sin_cos();
            let (z, h) = pitch.sin_cos();
            self.throw_sound |= self
                .combat
                .charge_command(command, self.pos, V(s * h, c * h, z), self.velocity)
                .map_err(script_error)?;
        }
        if let Some(value) = effect.trigger {
            if deployable {
                self.pending_deploy = pack.filter(|_| value);
                if value && !effect.deploy {
                    self.check_deployment(yaw, pitch, true)?;
                }
            } else if pack == Some(Pack::Repair) {
                self.set_repair_trigger(value);
            } else {
                self.combat.advance_pack(0., Some(value));
            }
        }
        if !down || self.deploy_requested {
            let pending = self.pending_deploy.take();
            let mut preview = std::mem::take(&mut self.preview);
            if self.deploy_requested && pending.is_some() && pending == pack {
                let result = if pack.and_then(Pack::turret).is_some() {
                    self.place_turret(yaw, pitch, &mut preview)
                } else if pack == Some(Pack::Inventory) {
                    self.place_station(yaw, pitch, &mut preview)
                } else {
                    self.place_sensor(yaw, pitch, &mut preview)
                };
                self.preview.notice = preview.notice;
                return result;
            }
        }
        Ok(())
    }
    pub fn cancel_deployment(&mut self) {
        self.pending_deploy = None;
        self.preview = Default::default();
    }
    pub fn deployment_indicator(&self) -> [f32; 6] {
        if let (Some([r, g, b]), Some(scripts)) =
            (self.preview.color, &self.combat.settings.equipment)
        {
            let hud = &scripts.indicator;
            [
                r / 255.,
                g / 255.,
                b / 255.,
                hud.opacity,
                hud.extent[0],
                hud.extent[1],
            ]
        } else {
            [0.; 6]
        }
    }
    fn check_deployment(
        &mut self,
        yaw: f32,
        pitch: f32,
        activate: bool,
    ) -> Result<(), DeployError> {
        let Some(pack) = self.pending_deploy else {
            return Ok(());
        };
        let c = &self.combat;
        let scripts = c
            .settings
            .equipment
            .as_ref()
            .ok_or(DeployError::Unavailable)?;
        let scene = crate::settings::equipment::Scene {
            combat: c,
            world: &self.world,
            stations: &self.stations.placed,
            pos: self.pos,
            yaw,
            pitch,
            deploy: false,
        };
        if let Err(e) = scripts.check(pack.sensor(), scene, &mut self.preview, activate) {
            self.cancel_deployment();
            return Err(script_error(e));
        }
        Ok(())
    }
    pub(super) fn advance_deployment(&mut self, yaw: f32, pitch: f32) {
        if self.pending_deploy.is_none() {
            return;
        }
        if self.pending_deploy != self.worn_pack() || self.stations.occupied() {
            self.cancel_deployment();
            return;
        }
        let mut elapsed = (DT * 1000.).round() as u32;
        while self.preview.due(&mut elapsed) {
            if self.check_deployment(yaw, pitch, false).is_err() {
                break;
            }
        }
    }
    pub fn pack_text(&self) -> u32 {
        let n = self.sensor_charges();
        if self.worn_pack().and_then(Pack::sensor).is_some() {
            if let Some(scripts) = &self.combat.settings.equipment {
                return scripts.display(n).unwrap_or_default();
            }
        }
        n
    }
    pub fn sensor_charges(&self) -> u32 {
        if self.worn_pack() == Some(Pack::Inventory) {
            1
        } else {
            self.combat.sensor_charges
        }
    }

    // Once a network has been deployed, losing the last sensor must not
    // silently restore the practice gunners’ built-in motion detection.
    pub fn deployed_network(&self) -> bool {
        self.combat.deployed_network
    }

    pub fn sensor_ping(&self) -> bool {
        let c = &self.combat;
        if c.status.health <= 0. {
            return false;
        }
        let center = self.pos + UP * (c.settings.damage.profiles[c.player_profile].size.2 * 0.5);
        let speed = self.velocity.length();
        let cloaked = c.concealed();
        let jammed = c.jamming;
        (c.range.motion_sensors
            && c.sensor_contact(&self.world, center, speed, cloaked, jammed)
                .ping)
            || (c.range.objectives()
                && self.ctf.as_ref().is_some_and(|live| {
                    live.pulse_contact(
                        &self.stations,
                        &self.world,
                        crate::script::ctf::PulseContact {
                            team: c.range.team(None),
                            point: center,
                            speed,
                            cloaked,
                            jammed,
                        },
                    )
                    .ping
                }))
    }

    pub fn set_sensor_animation(&mut self, packs: &crate::shape::armour::Packs) {
        self.sensor_clips = Some(packs.clips.clone());
    }
    pub fn sensors(&self, kind: SensorKind) -> impl ExactSizeIterator<Item = [f32; 12]> + '_ {
        let clip = self
            .sensor_clips
            .as_ref()
            .map(|clips| &clips[kind as usize]);
        self.combat.sensors[kind as usize].iter().map(move |s| {
            let (p, n) = (s.point, s.normal);
            let [a, b, t, light] = clip.map_or([0.; 4], |c| c.sample(s.age));
            let opacity = s
                .events
                .remaining()
                .map_or(1., |ms| ms as f32 / s.fade_ms as f32);
            let flash = ((s.recent - 1.88) / 0.12).clamp(0., 1.);
            [
                p.0,
                p.1,
                p.2,
                opacity,
                n.0,
                n.1,
                n.2,
                flash,
                a,
                b,
                t,
                if s.enabled() { light } else { -1. },
            ]
        })
    }

    pub fn sensor_status(&self, yaw: f32, pitch: f32) -> [f32; 3] {
        let c = &self.combat;
        if c.sensors.iter().all(Vec::is_empty) {
            return [0.; 3];
        }
        let (s, co) = yaw.sin_cos();
        let (z, h) = pitch.sin_cos();
        let aimed = c
            .sweep(
                &self.world,
                self.pos + UP * c.eye_height(),
                V(s * h, co * h, z) * 180.,
                None,
                None,
            )
            .and_then(|hit| hit.sensor);
        let current = aimed.map(|(k, i)| (k, &c.sensors[k][i])).or_else(|| {
            c.sensors
                .iter()
                .enumerate()
                .flat_map(|(k, group)| group.iter().map(move |sensor| (k, sensor)))
                .filter(|(_, s)| s.recent > 0.)
                .max_by(|(_, a), (_, b)| a.recent.total_cmp(&b.recent))
        });
        current.map_or([0.; 3], |(k, s)| {
            [
                (k + 1) as f32,
                s.fraction(),
                if s.enabled() { 1. } else { 0. },
            ]
        })
    }

    pub fn sensor_contacts(&self) -> usize {
        let c = &self.combat;
        let deployed = !c.range.motion_sensors && c.sensors.iter().any(|group| !group.is_empty());
        let fixed = self.ctf.as_ref().filter(|_| c.range.objectives());
        if !deployed && fixed.is_none() {
            return 0;
        }
        let team = c.range.team(None);
        c.range
            .live_boxes()
            .filter(|&(i, point, _)| {
                if c.range.team(Some(i)) == team {
                    return false;
                }
                let Some((_, eye, v)) = c.range.shooter(i) else {
                    return false;
                };
                let speed = v.length();
                (deployed
                    && c.sensor_contact(&self.world, eye, speed, false, false)
                        .detected)
                    || fixed.is_some_and(|live| {
                        live.pulse_contact(
                            &self.stations,
                            &self.world,
                            crate::script::ctf::PulseContact {
                                team: c.range.team(Some(i)),
                                point,
                                speed,
                                cloaked: false,
                                jammed: false,
                            },
                        )
                        .detected
                    })
            })
            .count()
    }

    pub fn field_active(&self) -> bool {
        self.stations.visit.field_index.is_some()
    }
    pub(super) fn prepare_turret_rounds(
        &self,
        recording: &mut crate::network::recording::Recording,
    ) {
        use crate::settings::shield::{LANDSPIKE, SPIDER};
        for shot in &mut recording.turret_shots {
            let slot = if shot.model == 0 { LANDSPIKE } else { SPIDER };
            let Some(spec) = self
                .combat
                .settings
                .turret_images
                .iter()
                .find(|b| b.slot == slot)
            else {
                continue;
            };
            let bolt = spec.bolt;
            shot.speed = bolt.dry;
            shot.voice = spec.graph.fire_sound();
            let path = shot.direction * (shot.speed * bolt.life);
            let mut end = self
                .world
                .cast(shot.start, path)
                .unwrap_or(shot.start + path);
            if bolt.wet < 0. && path.2 < 0. {
                if let Some(surface) = self.combat.water.crossing(shot.start, end - shot.start) {
                    end = surface;
                }
            }
            shot.life = (end - shot.start).length() / shot.speed;
            if let Some(nodes) = self.ctf.as_ref().and_then(|live| {
                live.recorded_turret_pose(shot.model, shot.rotation, shot.direction)
            }) {
                shot.pose = nodes;
            }
        }
    }
    pub fn recorded_turret_tracers(
        &self,
        r: &crate::network::recording::Recording,
        tick: f32,
        out: &mut [[f32; 8]],
    ) {
        out.fill([0.; 8]);
        let seconds = crate::network::MOVE_MS as f32 / 1000.;
        let end = r.turret_shots.partition_point(|s| s.tick <= tick as usize);
        let life = self
            .combat
            .settings
            .turret_images
            .iter()
            .map(|b| b.bolt.life)
            .fold(0., f32::max);
        let mut dst = out.iter_mut();
        for shot in r.turret_shots[..end].iter().rev() {
            let age = (tick - shot.tick as f32) * seconds;
            if age > life {
                break;
            }
            if age > shot.life {
                continue;
            }
            let Some(slot) = dst.next() else {
                break;
            };
            let mut segment = crate::combat::TracerSegment::default();
            let (style, length) = self.combat.settings.deployed_bolt_style(shot.model == 0);
            segment.advance(
                shot.start,
                shot.start + shot.direction * (shot.speed * age),
                length,
            );
            *slot = segment.0;
            slot[7] = style;
        }
    }
    pub fn recorded_messages<'a>(
        &'a self,
        recording: &'a crate::network::recording::Recording,
        after: usize,
        tick: usize,
    ) -> impl Iterator<Item = &'a [u8]> {
        let sounds = &recording.message_sounds;
        let start = sounds.partition_point(|(t, _)| *t <= after);
        sounds[start..]
            .iter()
            .take_while(move |(t, _)| *t <= tick)
            .filter_map(|(_, path)| self.combat.settings.equipment.as_ref()?.message_clip(path))
    }

    pub fn recorded_deployment_audio(
        &self,
        recording: &crate::network::recording::Recording,
        after: usize,
        tick: usize,
        eye: [f32; 3],
        yaw: f32,
    ) -> [crate::network::recording::Report; 5] {
        let mut best = [crate::network::recording::Report::default(); 5];
        if after >= tick {
            return best;
        }
        let settings = &self.combat.settings;
        if let Some(field) = settings.station.as_ref().and_then(|s| s.field.as_ref()) {
            let (sin, cos) = yaw.sin_cos();
            for frame in recording.field_frames(tick) {
                let [x, y, z] = frame.point;
                let delta = V(x - eye[0], y - eye[1], z - eye[2]);
                let cues = [
                    (Some(frame.start), &field.deploy_sound),
                    (frame.sound, &field.sound),
                ];
                for (report, (time, sound)) in best.iter_mut().zip(cues) {
                    if time.is_none_or(|at| at <= after) {
                        continue;
                    }
                    let gain = sound.gain(delta.length());
                    if gain > report.gain {
                        *report = crate::network::recording::Report {
                            event: 1,
                            gain,
                            pan: crate::combat::stereo_pan(delta, V(cos, -sin, 0.)),
                        };
                    }
                }
            }
        }
        if let Some(sound) = &settings.turret_deploy {
            let (sin, cos) = yaw.sin_cos();
            for (start, _, [x, y, z], _) in recording.deployed_turrets(tick) {
                if start <= after {
                    continue;
                }
                let delta = V(x - eye[0], y - eye[1], z - eye[2]);
                let gain = sound.gain(delta.length());
                if gain > best[2].gain {
                    best[2] = crate::network::recording::Report {
                        event: 1,
                        gain,
                        pan: crate::combat::stereo_pan(delta, V(cos, -sin, 0.)),
                    };
                }
            }
        }
        let (sin, cos) = yaw.sin_cos();
        let first = recording.turret_shots.partition_point(|s| s.tick <= after);
        for shot in recording.turret_shots[first..]
            .iter()
            .take_while(|s| s.tick <= tick)
        {
            let Some(sound) = settings.sounds.get(shot.voice.wrapping_sub(1) as usize) else {
                continue;
            };
            let report = &mut best[3 + usize::from(shot.model != 0)];
            let delta = shot.start - V(eye[0], eye[1], eye[2]);
            let gain = sound.gain(delta.length());
            if gain > report.gain {
                *report = crate::network::recording::Report {
                    event: shot.voice,
                    gain,
                    pan: crate::combat::stereo_pan(delta, V(cos, -sin, 0.)),
                };
            }
        }
        best
    }
    pub fn deployable_turrets(
        &self,
        replay: Option<(&crate::network::recording::Recording, f32)>,
        out: &mut [[[f32; 12]; 64]; 4],
        poses: &mut [[[f32; 8]; 128]; 4],
    ) -> [u32; 4] {
        let mut next = [0; 4];
        let mut counts = [0u32; 4];
        let Some(clips) = &self.sensor_clips else {
            return counts;
        };
        let mut push = |model: usize,
                        [x, y, z]: [f32; 3],
                        [i, j, k, w]: [f32; 4],
                        age: u64,
                        nodes: Option<&[[f32; 8]]>| {
            if let Some(slot) = out[model].get_mut(counts[model] as usize) {
                let clip = &clips[7 + model];
                let [a, b, t, _] = clip.sample(age);
                let mut pose = 0.;
                if let Some(nodes) = nodes.filter(|n| !n.is_empty() && clip.opened(age)) {
                    let start = next[model];
                    let end = start + nodes.len();
                    if let Some(dst) = poses[model].get_mut(start..end) {
                        dst.copy_from_slice(nodes);
                        pose = (start + 1) as f32;
                        next[model] = end;
                    }
                }
                *slot = [x, y, z, 1., i, j, k, w, a, b, t, pose];
                counts[model] += 1;
            }
        };
        if let Some((r, tick)) = replay {
            let end = r.turret_shots.partition_point(|s| s.tick <= tick as usize);
            for (start, model, p, q) in r.deployed_turrets(tick as usize) {
                let pose = r.turret_shots[..end]
                    .iter()
                    .rev()
                    .take_while(|s| s.tick >= start)
                    .find(|s| s.model == model && s.base == p)
                    .map(|s| s.pose.as_slice());
                push(
                    model,
                    p,
                    q,
                    ((tick - start as f32) * crate::network::MOVE_MS as f32) as u64,
                    pose,
                );
            }
        } else {
            for t in &self.combat.deployed_turrets {
                let V(x, y, z) = t.point;
                if !t.intact(&self.combat) {
                    continue;
                }
                let q = t.rotation();
                push(
                    t.model,
                    [x, y, z],
                    q,
                    self.combat.time_ms.wrapping_sub(t.start).into(),
                    t.id.and_then(|id| self.ctf.as_ref()?.turret_pose(id)),
                );
            }
        }
        counts
    }

    pub fn recorded_stations(
        &self,
        recording: &crate::network::recording::Recording,
        tick: f32,
        out: &mut [[f32; 12]],
    ) -> u32 {
        let Some(clips) = &self.sensor_clips else {
            return 0;
        };
        let mut count = 0;
        for (slot, frame) in out.iter_mut().zip(recording.field_frames(tick as usize)) {
            let [x, y, z] = frame.point;
            let [s, c] = frame.axis;
            let elapsed = |start: usize| (tick - start as f32) * crate::network::MOVE_MS as f32;
            let service = frame.sweep.map(|start| elapsed(start) / 1000.);
            let [a, b, t, l] = clips[2].field_sample(elapsed(frame.start) as u64, service);
            *slot = [x, y, z, 1., s, c, 0., 0., a, b, t, l];
            count += 1;
        }
        count
    }
    pub fn field_stations(&self) -> impl ExactSizeIterator<Item = [f32; 12]> + '_ {
        self.stations.placed.iter().enumerate().map(|(i, p)| {
            let V(x, y, z) = p.center;
            let V(s, c, _) = p.forward;
            let active = self.stations.field_playback(i);
            let [a, b, t, l] = self
                .sensor_clips
                .as_ref()
                .map_or([0.; 4], |clips| clips[2].field_sample(p.age_ms, active));
            [x, y, z, 1., s, c, 0., 0., a, b, t, l]
        })
    }

    pub fn deploy_station(&mut self, yaw: f32, pitch: f32) -> Result<(), DeployError> {
        self.place_station(yaw, pitch, &mut Default::default())
    }
    fn place_station(
        &mut self,
        yaw: f32,
        pitch: f32,
        preview: &mut crate::settings::equipment::Preview,
    ) -> Result<(), DeployError> {
        let c = &mut self.combat;
        let Some(f) = c.settings.station.as_ref().and_then(|s| s.field.as_ref()) else {
            return Err(DeployError::Unavailable);
        };
        if c.worn_pack != Some(Pack::Inventory)
            || c.status.health <= 0.
            || self.stations.occupied()
            || !f.allowed[c.player_profile]
        {
            return Err(DeployError::Unavailable);
        }
        if self.stations.placed.len() >= 32 {
            return Err(DeployError::Limit);
        }
        let scripts = c
            .settings
            .equipment
            .as_ref()
            .ok_or(DeployError::Unavailable)?;
        let deployed = scripts
            .check(
                None,
                crate::settings::equipment::Scene {
                    deploy: true,
                    combat: c,
                    world: &self.world,
                    pos: self.pos,
                    stations: &self.stations.placed,
                    yaw,
                    pitch,
                },
                preview,
                false,
            )
            .map_err(script_error)?
            .ok_or(DeployError::Unavailable)??;
        self.stations.placed.push(crate::station::Placed {
            team: deployed.team,
            center: deployed.point,
            forward: deployed.axis,
            trigger: None,
            age_ms: 0,
        });
        if deployed.removed {
            c.worn_pack = None;
            c.refresh_pack_icon();
        }
        Ok(())
    }

    fn place_turret(
        &mut self,
        yaw: f32,
        pitch: f32,
        preview: &mut crate::settings::equipment::Preview,
    ) -> Result<(), DeployError> {
        let c = &mut self.combat;
        if c.status.health <= 0.
            || self.stations.occupied()
            || c.worn_pack.and_then(Pack::turret).is_none()
        {
            return Err(DeployError::Unavailable);
        }
        let d = c
            .settings
            .equipment
            .as_ref()
            .ok_or(DeployError::Unavailable)?
            .check(
                None,
                crate::settings::equipment::Scene {
                    deploy: true,
                    combat: c,
                    world: &self.world,
                    pos: self.pos,
                    stations: &self.stations.placed,
                    yaw,
                    pitch,
                },
                preview,
                false,
            )
            .map_err(script_error)?
            .ok_or(DeployError::Unavailable)??;
        let mut turret = crate::combat::turrets::Deployed {
            id: None,
            model: d.turret.ok_or(DeployError::Unavailable)?,
            point: d.point,
            normal: d.axis,
            team: d.team,
            start: c.time_ms,
        };
        if let Some(live) = &mut self.ctf {
            live.add_turret(c, &mut turret).map_err(script_error)?;
        }
        c.deployed_turrets.push(turret);
        c.worn_pack = None;
        c.refresh_pack_icon();
        Ok(())
    }
    pub fn deploy_sensor(&mut self, yaw: f32, pitch: f32) -> Result<(), DeployError> {
        self.place_sensor(yaw, pitch, &mut Default::default())
    }
    fn place_sensor(
        &mut self,
        yaw: f32,
        pitch: f32,
        preview: &mut crate::settings::equipment::Preview,
    ) -> Result<(), DeployError> {
        let c = &mut self.combat;
        let kind = c
            .worn_pack
            .and_then(Pack::sensor)
            .ok_or(DeployError::Unavailable)? as usize;
        let Some(config) = c.settings.sensor_packs[kind].as_ref() else {
            return Err(DeployError::Unavailable);
        };
        if !config.allowed[c.player_profile]
            || c.sensor_charges == 0
            || c.status.health <= 0.
            || self.stations.occupied()
        {
            return Err(DeployError::Unavailable);
        }
        if c.sensors[kind].len() >= 32 {
            return Err(DeployError::Limit);
        }
        let (remaining, removed, point, normal, team) = match &c.settings.equipment {
            Some(scripts) => {
                let deployed = scripts
                    .check(
                        c.worn_pack.and_then(Pack::sensor),
                        crate::settings::equipment::Scene {
                            deploy: true,
                            combat: c,
                            world: &self.world,
                            pos: self.pos,
                            stations: &self.stations.placed,
                            yaw,
                            pitch,
                        },
                        preview,
                        false,
                    )
                    .map_err(script_error)?
                    .ok_or(DeployError::Unavailable)??;
                (
                    deployed.charges,
                    deployed.removed,
                    deployed.point,
                    deployed.axis,
                    deployed.team,
                )
            }
            #[cfg(test)]
            None => {
                // Synthetic motion pack fixture has no installer or script table.
                if c.sensors[kind].len() >= config.limit {
                    return Err(DeployError::Limit);
                }
                let (s, co) = yaw.sin_cos();
                let (z, h) = pitch.sin_cos();
                let (p, n) = self
                    .world
                    .cast_normal(
                        self.pos + UP * c.eye_height(),
                        V(s * h, co * h, z) * config.reach,
                    )
                    .ok_or(DeployError::OutOfReach)?;
                if (p - self.pos).length() < config.clearance
                    || c.sensors[kind]
                        .iter()
                        .any(|item| (item.point - p).length() < config.clearance)
                {
                    return Err(DeployError::Obstructed);
                }
                (
                    c.sensor_charges - 1,
                    c.sensor_charges == 1,
                    p,
                    n,
                    c.range.team(None),
                )
            }
            #[cfg(not(test))]
            None => return Err(DeployError::Unavailable),
        };
        let mut sensor = crate::combat::sensors::Sensor::new(point, normal, config.hull.clone());
        sensor.team = team;
        c.sensors[kind].push(sensor);
        c.deployed_network = true;
        c.sensor_charges = remaining;
        if removed {
            c.worn_pack = None;
            c.refresh_pack_icon();
        }
        Ok(())
    }

    pub fn wearing_ammo_pack(&self) -> bool {
        self.worn_pack() == Some(Pack::Ammo)
    }

    pub fn pack_icon(&self) -> u32 {
        self.combat.pack_icon
    }
    pub fn worn_pack(&self) -> Option<Pack> {
        self.combat.worn_pack
    }

    pub fn take_throw_sound(&mut self) -> bool {
        std::mem::take(&mut self.throw_sound)
    }
    pub fn picked_up_pack(&self) -> bool {
        self.picked_up_pack
    }

    pub fn throw_pack(&mut self, yaw: f32, pitch: f32) -> bool {
        let c = &mut self.combat;
        let Some(t) = c.settings.toss.as_ref() else {
            return false;
        };
        let Some(kind) = c.worn_pack else {
            return false;
        };
        let mass = t.physics[kind as usize].mass;
        if c.status.health <= 0. || self.stations.occupied() || self.dropped.len() >= 16 {
            return false;
        }
        let kit = if c.field_order {
            &c.settings.field_orders[c.player_profile][c.active_loadout]
        } else {
            &c.settings.loadouts[c.active_loadout]
        };
        let (sin, cos) = yaw.sin_cos();
        let (up, flat) = pitch.sin_cos();
        let aim = V(sin * flat, cos * flat, up);
        let input = crate::settings::pack_transfer::ThrowInput {
            seed: self.pack_seed,
            feet: self.pos,
            size: c.settings.damage.profiles[c.player_profile].size,
            aim,
            velocity: self.velocity,
            sensors: c.sensor_charges,
        };
        let mut drop = match t
            .scripts
            .throw_stock(kind, input, kit, &mut c.ammo, &c.stock)
        {
            Ok(drop) => drop,
            Err(e) => {
                eprintln!("pack throw failed: {e}");
                return false;
            }
        };
        c.sync_stock(std::mem::take(&mut drop.stock));
        c.sensor_charges = drop.remaining_sensors;
        self.throw_sound |= drop.play_sound;
        self.pack_seed = drop.seed;
        self.drop_serial = (self.drop_serial + 1) % 800_000;
        self.dropped
            .push(Drop::thrown(self.drop_serial, kind, mass, drop));
        c.unmount_energy_pack();
        c.worn_pack = None;
        c.status.ammo = c.ammo[c.status.weapon as usize];
        c.sync_hud_ammo();
        self.cancel_deployment();
        self.stow_repair();
        self.combat.refresh_pack_icon();
        true
    }

    pub fn dropped_packs(&self) -> impl Iterator<Item = (Pack, [f32; 4], f32)> + '_ {
        self.dropped.iter().map(Drop::frame)
    }
    pub fn dropped_weapons(&self) -> impl Iterator<Item = (Weapon, [f32; 4], f32)> + '_ {
        self.loose.iter().map(Drop::frame)
    }
    pub(super) fn step_loose_weapons(&mut self) {
        self.collect_weapons(true);
    }
    pub(super) fn collect_weapons(&mut self, advance: bool) {
        let c = &mut self.combat;
        for (kind, item) in c.grenades.loose.drain(..) {
            if self.loose.len() >= 16 {
                self.loose.remove(0);
            }
            self.throw_sound |= item.sound;
            self.drop_serial = (self.drop_serial + 1) % 800_000;
            self.loose.push(Drop {
                serial: self.drop_serial,
                kind,
                yaw: item.yaw,
                pos: item.position,
                velocity: item.velocity,
                timeout: item.timeout,
                life: item.life,
                fade: item.fade,
                age: 0.,
                resting: false,
                immersed: None,
                fields: Default::default(),
                sensors: 0,
                ammo: Default::default(),
                contents: Default::default(),
            });
        }
        if self.loose.is_empty() {
            return;
        }
        let Some(rules) = c.settings.toss.as_ref().and_then(|t| t.weapons.clone()) else {
            return;
        };
        let size = c.settings.damage.profiles[c.player_profile].size;
        let center = self.pos + UP * (size.2 * 0.5);
        self.loose.retain_mut(|p| {
            let physics = &rules.physics[p.kind as usize];
            let step = if advance {
                p.step(
                    physics,
                    c.settings.tuning.gravity,
                    c.water,
                    &self.world,
                    center,
                    size,
                )
            } else if p.contact(&self.world, center, size, physics.radius) {
                Step::Contact
            } else {
                Step::Moving
            };
            match step {
                Step::Expired => return false,
                Step::Moving => return true,
                Step::Contact => {}
            }
            if c.status.health <= 0. {
                return true;
            }
            let contact = Contact {
                feet: self.pos,
                profile: c.player_profile,
                occupied: !c.unarmed,
                mounted: self.stations.occupied() || self.cockpit.mounted.is_some(),
                ..Default::default()
            };
            let pickup = match rules.pickup(p.kind, &c.weapons, contact) {
                Ok(None) => return true,
                Ok(Some(v)) => v,
                Err(e) => {
                    eprintln!("Weapon pickup failed {e}");
                    return true;
                }
            };
            if let Some(script) = &c.settings.equipment {
                match script.client_notice(&pickup.messages) {
                    Ok(notice) => self.pickup_notice = notice,
                    Err(e) => {
                        eprintln!("Weapon pickup notification failed {e}");
                        return true;
                    }
                }
            }
            c.weapons = pickup.order;
            if pickup.equip {
                c.select(p.kind);
            }
            c.exchange_weapon_hud(None);
            self.picked_up_pack |= pickup.sound;
            false
        });
    }
    pub(super) fn step_packs(&mut self) {
        self.collect_packs(true);
    }
    pub(super) fn collect_packs(&mut self, advance: bool) {
        if self.dropped.is_empty() {
            return;
        }
        let c = &mut self.combat;
        let t = c.settings.toss.as_ref().unwrap();
        let kit = if c.field_order {
            &c.settings.field_orders[c.player_profile][c.active_loadout]
        } else {
            &c.settings.loadouts[c.active_loadout]
        };
        let size = c.settings.damage.profiles[c.player_profile].size;
        let center = self.pos + UP * (size.2 * 0.5);
        let occupied = !c.active_repair && !kit.pack_file.is_empty() && kit.pack.is_none();
        let mut picked_pack = None;
        self.dropped.retain_mut(|p| {
            let physics = &t.physics[p.kind as usize];
            let step = if advance {
                p.step(
                    physics,
                    c.settings.tuning.gravity,
                    c.water,
                    &self.world,
                    center,
                    size,
                )
            } else if p.contact(&self.world, center, size, physics.radius) {
                Step::Contact
            } else {
                Step::Moving
            };
            match step {
                Step::Expired => return false,
                Step::Moving => return true,
                Step::Contact => {}
            }
            if c.status.health <= 0. {
                return true;
            }
            let contact = Contact {
                charge: c.charge.as_ref().and_then(|s| s.armed()).is_some(),
                occupied: occupied || c.worn_pack.is_some(),
                mounted: self.stations.occupied() || self.cockpit.mounted.is_some(),
                feet: self.pos,
                profile: c.player_profile,
                sensors: p.sensors,
                fixed: false,
            };
            let mut ammo = c.ammo;
            let pickup = match t.scripts.pickup_stock(
                p.kind,
                contact,
                kit,
                &mut ammo,
                p.ammo,
                (&c.stock, &p.contents),
            ) {
                Ok(Some(n)) => n,
                Ok(None) => return true,
                Err(e) => {
                    eprintln!("Pack pickup failed: {e}");
                    return true;
                }
            };
            if let Some(scripts) = &c.settings.equipment {
                match scripts.client_notice(&pickup.messages) {
                    Ok(notice) => self.pickup_notice = notice,
                    Err(e) => {
                        eprintln!("Pack pickup notification failed: {e}");
                        return true;
                    }
                }
            }
            picked_pack = Some(pickup.stock);
            c.ammo = ammo;
            c.status.ammo = c.ammo[c.status.weapon as usize];
            c.worn_pack = Some(p.kind);
            c.sensor_charges = pickup.sensors;
            self.picked_up_pack |= pickup.play_sound;
            false
        });
        if let Some(stock) = picked_pack {
            c.sync_stock(stock);
            c.sync_hud_ammo();
            c.mount_energy_pack();
        }
    }
}

#[cfg(test)]
impl Simulation {
    pub(crate) fn check_pack_liquid(s: &crate::settings::Settings, edited: bool) {
        use crate::{collision::World, settings::item_liquid::test_pool, LiquidType::*};
        for pack in [Pack::Energy, Pack::Ammo] {
            let index = s
                .loadouts
                .iter()
                .position(|kit| kit.pack == Some(pack))
                .unwrap();
            for kind in [RiverWater, OceanWater, Lava, HotLava, CrustyLava, QuickSand] {
                let mut world = World::empty();
                world.insert(V(-100., -100., 0.), V(100., -100., 0.), V(0., 100., 0.));
                let mut sim = Simulation::from_world(world, s.clone());
                sim.combat.queued_loadout = index;
                sim.combat.queued_repair = false;
                sim.combat.resupply();
                assert_eq!(sim.worn_pack(), Some(pack));
                sim.combat.water = test_pool(kind);
                assert!(sim.throw_pack(0., -std::f32::consts::FRAC_PI_2));
                let invincible = edited && pack == Pack::Energy;
                let delete = !invincible
                    && (matches!(kind, Lava | HotLava | CrustyLava)
                        || (edited && kind == RiverWater));
                sim.step_packs();
                assert_eq!(sim.dropped.is_empty(), delete, "{kind:?}");
                for _ in 0..80 {
                    sim.step_packs();
                }
                assert_eq!(sim.worn_pack(), (!delete).then_some(pack));
                assert!(sim.dropped.is_empty());
            }
        }
    }
}

impl Drop {
    pub(crate) fn thrown(
        serial: u32,
        kind: Pack,
        mass: f32,
        drop: crate::settings::pack_transfer::Thrown,
    ) -> Self {
        Self {
            serial,
            immersed: None,
            fields: Default::default(),
            yaw: drop.yaw,
            kind,
            pos: drop.position,
            velocity: drop.impulse * (1. / mass),
            sensors: drop.sensors,
            ammo: drop.ammo,
            contents: drop.contents,
            life: drop.life,
            fade: drop.fade,
            timeout: drop.timeout,
            age: 0.,
            resting: false,
        }
    }
}
impl Simulation {
    pub(super) fn drop_bot_pack(&mut self, slot: usize, kind: Pack) -> Result<(), String> {
        let c = &self.combat;
        let Some(t) = c.settings.toss.as_ref() else {
            return Ok(());
        };
        if self.dropped.len() >= 16 {
            return Ok(());
        }
        let actor = c.range.roster().nth(slot).ok_or("missing pack carrier")?;
        let input = crate::settings::pack_transfer::ThrowInput {
            seed: self.pack_seed,
            feet: actor.center - UP * actor.half.2,
            size: actor.half * 2.,
            aim: c.range.facing(slot),
            velocity: actor.velocity,
            sensors: 0,
        };
        let kit = &c.settings.field_orders[actor.armour][0];
        let drop = t.scripts.throw_stock(
            kind,
            input,
            kit,
            &mut [0; Weapon::ALL.len()],
            &Default::default(),
        )?;
        self.pack_seed = drop.seed;
        self.drop_serial = (self.drop_serial + 1) % 800_000;
        self.dropped.push(Drop::thrown(
            self.drop_serial,
            kind,
            t.physics[kind as usize].mass,
            drop,
        ));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        collision::World,
        combat::Weapon,
        settings::{
            pack::{Physics, Toss},
            Loadout,
        },
    };
    fn equipped() -> Simulation {
        let mut settings = crate::settings::baseline();
        settings.toss = Some(Toss {
            weapons: None,
            scripts: crate::settings::pack_transfer::Transfer::fixture().into(),
            sound: String::new(),
            pickup_sound: String::new(),
            physics: std::array::from_fn(|_| Physics {
                liquid: crate::settings::item_liquid::Rules::fixture().into(),
                mass: 1.,
                bounce: 0.2,
                friction: 0.6,
                radius: 0.5,
            }),
        });
        settings.loadouts = std::sync::Arc::new(vec![Loadout {
            name: String::new(),
            class: String::new(),
            omitted: String::new(),
            pack_name: String::new(),
            pack_file: String::new(),
            armour: settings.tuning.armour,
            profile: 0,
            weapons: vec![Weapon::Disc, Weapon::Chain, Weapon::Grenade],
            pack: Some(Pack::Ammo),
            allows_repair: true,
            allows_cloak: false,
            allows_jammer: true,
            packed_limit: [30, 250, 25, 0, 0, 0, 0, 0, 0, 0, 0],
            base_ammo: [15, 100, 10, 0, 0, 0, 0, 0, 0, 0, 0],
            ammo: [30, 250, 25, 0, 0, 0, 0, 0, 0, 0, 0],
        }]);
        let mut world = World::empty();
        world.insert(V(-100., -100., 0.), V(100., -100., 0.), V(0., 100., 0.));
        let mut sim = Simulation::from_world(world, settings);
        sim.combat.resupply();
        sim
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn loose_weapon_contact_respects_timeout_and_updates_hud() {
        let (_, s) = crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let mut sim = Simulation::from_world(World::empty(), s);
        sim.combat.weapons = vec![Weapon::Chain, Weapon::Targeter];
        let mut launch = sim
            .combat
            .settings
            .toss
            .as_ref()
            .unwrap()
            .weapons
            .as_ref()
            .unwrap()
            .launch(
                Weapon::Disc,
                crate::settings::pack_transfer::ThrowInput {
                    feet: sim.pos,
                    size: V(1., 1., 2.),
                    aim: V(0., 1., 0.),
                    ..Default::default()
                },
            )
            .unwrap();
        launch.velocity = V::default();
        sim.combat.grenades.loose.push((Weapon::Disc, launch));
        sim.step_loose_weapons();
        assert_eq!(sim.dropped_weapons().count(), 1);
        assert!(sim.throw_sound);
        sim.loose[0].resting = true;
        sim.loose[0].age = 0.51;
        sim.step_loose_weapons();
        assert!(sim.loose.is_empty());
        assert_eq!(
            sim.combat.weapons,
            [Weapon::Chain, Weapon::Disc, Weapon::Targeter]
        );
        assert!(sim.picked_up_pack);
        assert!(!sim.take_hud_notice().0.is_empty());
        sim.combat.weapons.clear();
        sim.combat.unarmed = true;
        sim.sync_weapon_hud();
        assert_eq!(sim.reticle(), None);
        let launch = sim
            .combat
            .settings
            .toss
            .as_ref()
            .unwrap()
            .weapons
            .as_ref()
            .unwrap()
            .launch(
                Weapon::Disc,
                crate::settings::pack_transfer::ThrowInput {
                    feet: sim.pos,
                    size: V(1., 1., 2.),
                    aim: V(0., 1., 0.),
                    ..Default::default()
                },
            )
            .unwrap();
        sim.combat.grenades.loose.push((Weapon::Disc, launch));
        sim.step_loose_weapons();
        sim.loose[0].resting = true;
        sim.loose[0].age = 0.51;
        sim.step_loose_weapons();
        sim.sync_weapon_hud();
        assert!(sim.loose.is_empty());
        assert!(!sim.unarmed());
        assert_eq!(sim.combat.weapons, [Weapon::Disc]);
        assert_eq!(sim.combat.status.weapon, Weapon::Disc);
        assert!(sim.reticle().is_some());
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn deployable_turret_scripts() {
        let (inv, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let ctf = inv.terrain("beggarsrun").unwrap().ctf;
        for (pack, terrain, model, pitch) in [
            (Pack::Landspike, true, 0, -0.65),
            (Pack::SpiderClamp, false, 1, -0.65),
            (Pack::SpiderClamp, false, 2, 0.),
            (Pack::SpiderClamp, false, 3, 0.8),
        ] {
            let mut world = World::empty();
            let (a, b, c) = (V(-120., -120., 0.), V(120., -120., 0.), V(0., 120., 0.));
            match model {
                0 => world.insert_terrain(a, b, c),
                1 => world.insert(a, b, c),
                2 => world.insert(V(-110., 3., -110.), V(110., 3., -110.), V(0., 3., 110.)),
                _ => world.insert(a + UP * 4., c + UP * 4., b + UP * 4.),
            }
            let mut sim = Simulation::from_world(world, settings.clone());
            sim.ctf = ctf.clone();
            sim.combat.worn_pack = Some(if terrain {
                Pack::SpiderClamp
            } else {
                Pack::Landspike
            });
            assert_eq!(
                sim.place_turret(0., pitch, &mut Default::default()),
                Err(DeployError::Obstructed)
            );
            assert!(sim.combat.deployed_turrets.is_empty());
            let shop = settings.purchases.as_ref().unwrap();
            let name = if terrain {
                "Landspike Turret"
            } else {
                "Spider Clamp Turret"
            };
            let client = shop
                .validate_line(
                    0,
                    &format!("Armor\tAssault\tWeapon\tSpinfusor\tPack\t{name}\t"),
                    None,
                    1,
                )
                .unwrap();
            let receipt = shop.run(&client, false, 1, 1., false, None).unwrap();
            assert_eq!(receipt.pack, Some(pack));
            sim.combat.worn_pack = receipt.pack;
            sim.pack_key(true, 0., pitch).unwrap();
            sim.pack_key(false, 0., pitch).unwrap();
            assert_eq!(sim.combat.deployed_turrets[0].model, model);
            assert_eq!(sim.worn_pack(), None);
            sim.combat.worn_pack = Some(pack);
            assert_eq!(
                sim.place_turret(0., pitch, &mut Default::default()),
                Err(DeployError::Obstructed)
            );
            assert_eq!(sim.worn_pack(), Some(pack));
            // The second footprint is clear but still inside the team's
            // scripted spacing radius. Further along the same wall is valid.
            sim.pos.0 += 8.;
            assert_eq!(
                sim.place_turret(0., pitch, &mut Default::default()),
                Err(DeployError::Obstructed)
            );
            sim.pos.0 = 39.;
            sim.place_turret(0., pitch, &mut Default::default())
                .unwrap();
            assert_eq!(sim.combat.deployed_turrets.len(), 2);
        }
    }
    #[test]
    #[ignore = "requires local installer"]
    fn field_station_deployment_and_armour_preserving_service() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let field = settings.station.as_ref().unwrap().field.as_ref().unwrap();
        assert_eq!((field.limit, field.slope), (5, 30.));
        assert_eq!(field.allowed, [false, true, true]);
        let deployer = settings
            .loadouts()
            .iter()
            .position(|k| k.pack == Some(Pack::Inventory) && k.profile == 1)
            .unwrap();
        let heavy = settings
            .loadouts()
            .iter()
            .position(|k| k.profile == 2 && k.ammo[3] > 0 && k.pack != Some(Pack::Inventory))
            .unwrap();
        let mut world = World::empty();
        world.insert(V(-100., -100., 0.), V(100., -100., 0.), V(0., 100., 0.));
        let mut sim = Simulation::from_world(world, settings);
        sim.combat.range.side = crate::movement::CtfTeam::Two;
        assert!(sim.queue_loadout(deployer));
        sim.combat.resupply();
        sim.pack_key(true, 0., 0.).unwrap();
        assert_eq!(sim.take_deployment_notice(), Default::default());
        assert_eq!(sim.pack_key(false, 0., 0.), Err(DeployError::OutOfReach));
        let (line, sound) = sim.take_deployment_notice();
        assert_eq!(line, "Item must be placed within reach.");
        assert_eq!(sound.unwrap().len(), 32556);
        assert_eq!(sim.take_deployment_notice(), Default::default());
        assert_eq!(sim.deploy_station(0., -1.56), Err(DeployError::Obstructed));
        assert_eq!(sim.worn_pack(), Some(Pack::Inventory));
        let yaw = std::f32::consts::FRAC_PI_2;
        sim.pack_key(true, 0., 0.).unwrap();
        assert!(sim.stations.placed.is_empty());
        assert_eq!(sim.deployment_indicator(), [1., 0., 0., 0.5, 75., 75.]);
        sim.cancel_deployment();
        sim.pack_key(false, yaw, -0.55).unwrap();
        assert_eq!(sim.take_deployment_notice(), Default::default());
        assert!(sim.stations.placed.is_empty());
        assert_eq!(sim.preview.remaining(), None);
        sim.pack_key(true, 0., 0.).unwrap();
        sim.pack_key(false, yaw, -0.55).unwrap();
        assert_eq!(sim.take_deployment_notice(), Default::default());
        assert_eq!(sim.worn_pack(), None);
        sim.combat.resupply();
        assert_eq!(sim.deploy_station(0., -0.55), Err(DeployError::Obstructed));
        assert_eq!(sim.worn_pack(), Some(Pack::Inventory));
        sim.combat.supply(true);
        assert_eq!(sim.worn_pack(), Some(Pack::Inventory));
        sim.pack_key(true, 0., 0.).unwrap();
        assert!(sim.preview.remaining().is_some());
        assert!(sim.throw_pack(-yaw, 0.));
        assert!(sim.preview.remaining().is_none());
        assert_eq!(sim.preview.color, None);
        assert_eq!(sim.stations.placed[0].team, 2);
        let center = sim.stations.placed[0].center;
        sim.pos = center - V(1., 0., 0.);
        sim.set_station_outage(255);
        sim.combat.ammo = [0; 11];
        sim.combat.status.health = 0.9;
        let tick = |s: &mut Simulation, n| {
            for _ in 0..n {
                s.step(Default::default());
            }
        };
        tick(&mut sim, 170);
        assert!(!sim.stations.occupied());
        tick(&mut sim, 16);
        assert!(sim.field_active());
        assert_eq!(sim.combat.ammo, sim.combat.settings.loadouts[deployer].ammo);
        assert_eq!(sim.worn_pack(), None);
        assert!(sim.combat.status.health > 0.9);
        assert!((sim.pos.0 - center.0 + 1.).abs() < 0.01);
        tick(&mut sim, 210);
        assert_eq!(sim.station_status().0, 4);
        assert!(sim.queue_loadout(heavy));
        tick(&mut sim, 10);
        assert_eq!(sim.combat.active_loadout, deployer);
        sim.pos = V::default();
        tick(&mut sim, 2);
        assert!(!sim.field_active());
        sim.combat.range.side = crate::movement::CtfTeam::One;
        sim.pos = center - V(1., 0., 0.);
        tick(&mut sim, 10);
        assert!(!sim.field_active());
        assert_eq!(sim.combat.active_loadout, deployer);
        sim.pos = V::default();
        tick(&mut sim, 2);
        sim.combat.range.side = crate::movement::CtfTeam::Two;
        sim.pos = center - V(1., 0., 0.);
        tick(&mut sim, 10);
        assert_eq!(sim.combat.active_loadout, heavy);
        assert_eq!(sim.combat.player_profile, 1);
        assert!(!sim.combat.carries(crate::combat::Weapon::Mortar));
        assert!(!sim.weapon_list().any(|(slot, _)| slot == 7));
        sim.combat.resupply();
        assert_eq!(sim.combat.player_profile, 2);
        assert!(sim.combat.carries(crate::combat::Weapon::Mortar));
        assert!(sim.weapon_list().any(|(slot, _)| slot == 7));
        sim.clear_targets();
        assert_eq!(sim.field_stations().len(), 0);
        assert!(!sim.stations.occupied());
    }
    #[test]
    #[ignore = "requires the local base game installer"]
    fn disabled_sensor_recovers_with_repair_and_destroyed_sensor_expires() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        for (kind, pack, delay) in [
            (SensorKind::Motion, Pack::Motion, 500),
            (SensorKind::Pulse, Pack::Pulse, 300),
        ] {
            let mut world = World::empty();
            world.insert(V(-100., -100., 0.), V(100., -100., 0.), V(0., 100., 0.));
            let mut sim = Simulation::from_world(world, settings.clone());
            let k = kind as usize;
            let index = settings
                .loadouts()
                .iter()
                .position(|kit| kit.pack == Some(pack))
                .unwrap();
            assert!(sim.queue_loadout(index));
            sim.combat.resupply();
            sim.deploy_sensor(0., -0.5).unwrap();
            let s = &mut sim.combat.sensors[k][0];
            assert_eq!(s.hull.delete_ms, delay);
            assert_eq!(
                s.hull.rules.scales(),
                [
                    1.15, 1., 1.2, 2., 1.25, 1., 1., 0., 1., 2., 1., 2., 4., 2., 1., 1., 2., 2.,
                    0., 1., 1.
                ]
            );
            let aim = s.point + UP * (s.hull.center.2 - super::super::EYE);
            let aim = aim * (1. / aim.length());
            let contact = |sim: &Simulation| {
                sim.combat
                    .sensor_contact(&sim.world, UP, 3., false, false)
                    .detected
            };
            assert!(contact(&sim));
            let disc = sim.combat.settings.tuning.disc.damage;
            let hit = crate::combat::Hit {
                slot: Weapon::Disc as usize,
                amount: disc,
                point: V::default(),
                momentum: V::default(),
                owner: None,
            };
            sim.combat.sensors[k][0].hit(hit, 0);
            assert!(!contact(&sim));
            assert!(sim.queue_loadout(0));
            sim.combat.resupply();
            sim.equip_repair();
            let mut beam = false;
            for _ in 0..900 {
                sim.repair_step(true, aim);
                beam |= sim.repair_frame().unwrap().target == 9 + k as i32;
                if contact(&sim) {
                    break;
                }
            }
            assert!(beam && contact(&sim));
            let s = &mut sim.combat.sensors[k][0];
            assert!(s.fraction() < 1.);
            s.hit(hit, 0);
            assert!(!s.intact());
            assert!(s.repair(1.).is_none());
            for i in 1..=delay.div_ceil(8) {
                sim.combat
                    .tick(0.008, &sim.world, UP, &mut V::default(), UP);
                assert_eq!(sim.combat.sensors[k].len(), 1);
                assert_eq!(
                    sim.combat.sensors[k][0].events.remaining(),
                    Some(delay - (i - 1) * 8)
                );
                assert!(!contact(&sim));
            }
            sim.combat
                .tick(0.008, &sim.world, UP, &mut V::default(), UP);
            assert!(sim.combat.sensors[k].is_empty());
            assert_eq!(
                sim.combat
                    .status
                    .effects
                    .iter()
                    .filter(|e| e[7] == 7.)
                    .count(),
                1
            );
        }
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn early_warning_and_motion_packs_share_contacts_but_not_placement_rules() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let pulse = settings
            .loadouts()
            .iter()
            .position(|kit| kit.name == "EARLY WARNING")
            .unwrap();
        assert_eq!(settings.loadouts()[pulse].pack, Some(Pack::Pulse));
        let motion = settings
            .loadouts()
            .iter()
            .position(|kit| kit.pack == Some(Pack::Motion))
            .unwrap();
        let cfg = settings.sensor_packs[SensorKind::Pulse as usize]
            .as_ref()
            .unwrap();
        assert_eq!((cfg.charges, cfg.limit, cfg.slope), (2, 15, 40.));
        assert!(cfg.detector.detects(150., 0., false, false));
        assert!(!cfg.detector.detects(150.01, 0., false, false));
        assert!(!cfg.detector.detects(20., 3., true, false));
        assert!(!cfg.detector.detects(20., 3., false, true));

        let mut world = World::empty();
        world.insert(V(-100., -100., 0.), V(100., -100., 0.), V(0., 100., 0.));
        world.insert(V(-5., -3., 0.), V(5., -3., 0.), V(0., -3., 6.));
        let mut sim = Simulation::from_world(world, settings);
        assert!(sim.queue_loadout(pulse));
        sim.combat.resupply();
        let back = std::f32::consts::PI;
        assert_eq!(sim.deploy_sensor(back, 0.), Err(DeployError::Obstructed));
        assert_eq!(sim.sensor_charges(), 2);
        assert_eq!(sim.backpack_panel().count, 2);
        sim.pack_key(true, back, 0.).unwrap();
        assert_eq!(sim.preview.color, Some([255., 0., 0.]));
        assert_eq!(sim.preview.remaining(), Some(25));
        for _ in 0..3 {
            sim.step(crate::movement::Input {
                pitch: -0.7,
                ..Default::default()
            });
        }
        assert_eq!(sim.preview.color, Some([255., 0., 0.]));
        sim.step(crate::movement::Input {
            pitch: -0.7,
            ..Default::default()
        });
        assert_eq!(sim.preview.color, Some([0., 255., 0.]));
        assert_eq!(sim.preview.remaining(), Some(18));
        assert_eq!(sim.sensor_charges(), 2);
        sim.pack_key(false, 0., -0.7).unwrap();
        assert_eq!(sim.preview.color, None);
        assert_eq!(sim.sensor_charges(), 1);
        assert_eq!(sim.backpack_panel().count, 1);
        sim.pack_key(false, 0., -0.7).unwrap();
        assert_eq!(sim.preview.color, None);
        assert_eq!(sim.sensor_charges(), 1);
        sim.deploy_sensor(1., -0.7).unwrap();
        assert_eq!(sim.worn_pack(), None);
        assert!(sim.place_target(0., -0.15, 0));
        assert_eq!(sim.sensor_contacts(), 1);
        assert!(sim.queue_loadout(motion));
        sim.combat.resupply();
        assert_eq!(sim.deploy_sensor(0., -0.7), Err(DeployError::Obstructed));
        sim.deploy_sensor(back, 0.).unwrap();
        sim.cycle_target_motion();
        sim.advance(0.1, Default::default());
        assert_eq!(sim.sensor_contacts(), 1);
        assert!(!sim.sensor_ping());
        sim.toggle_motion_sensors();
        assert!(sim.sensor_ping());
        assert_eq!(sim.sensor_contacts(), 0);
        let contact = |speed, cloaked, jammed| {
            sim.combat
                .sensor_contact(&sim.world, UP, speed, cloaked, jammed)
        };
        let both = contact(3., false, false);
        assert!(both.detected && both.ping);
        let motion_only = contact(3., true, false);
        assert!(motion_only.detected && !motion_only.ping);
        assert!(!contact(0., true, false).detected);
        assert!(!contact(3., false, true).detected);
        sim.clear_targets();
        assert!(!sim.sensor_ping());
        assert_eq!(sim.sensors(SensorKind::Pulse).len(), 0);
    }

    #[test]
    fn motion_pack_preserves_charges_and_checks_surface_and_limit() {
        let mut sim = equipped();
        sim.combat.settings.sensor_packs[SensorKind::Motion as usize] =
            Some(crate::settings::pack::SensorPack {
                power_delay_ms: 0,
                detector: crate::settings::pack::Sensor::fixture(),
                hull: crate::settings::sensor::Hull {
                    destroyed: 0.6,
                    center: V::default(),
                    half: V::default(),
                    delete_ms: 0,
                    rules: crate::settings::static_damage::Rules::fixture(false),
                },
                shape: String::new(),
                sound: String::new(),
                charges: 2,
                limit: 2,
                reach: 5.,
                clearance: 0.5,
                slope: 360.,
                allowed: [true; 3],
            });
        std::sync::Arc::make_mut(&mut sim.combat.settings.loadouts)[0].pack = Some(Pack::Motion);
        sim.combat.resupply();
        assert_eq!(sim.deploy_sensor(0., 0.), Err(DeployError::OutOfReach));
        assert_eq!(sim.deploy_sensor(0., -1.56), Err(DeployError::Obstructed));
        assert_eq!(sim.sensor_charges(), 2);
        sim.deploy_sensor(0., -0.7).unwrap();
        assert_eq!(sim.deploy_sensor(0., -0.7), Err(DeployError::Obstructed));
        assert!(sim.throw_pack(0., -1.56));
        assert_eq!(sim.sensor_charges(), 0);
        for _ in 0..100 {
            sim.step_packs();
        }
        assert_eq!(sim.worn_pack(), Some(Pack::Motion));
        assert_eq!(sim.sensor_charges(), 1);
        sim.world
            .insert(V(-5., 3., 0.), V(5., 3., 0.), V(0., 3., 6.));
        sim.deploy_sensor(0., 0.).unwrap();
        assert_eq!(sim.worn_pack(), None);
        let wall = sim.sensors(SensorKind::Motion).nth(1).unwrap();
        assert!((wall[1] - 3.).abs() < 0.001 && wall[5] < -0.99);
        sim.combat.resupply();
        assert_eq!(sim.deploy_sensor(1., -0.7), Err(DeployError::Limit));
        assert_eq!(sim.sensor_charges(), 2);
        sim.clear_targets();
        assert_eq!(sim.sensors(SensorKind::Motion).len(), 0);
    }

    #[test]
    fn restricted_armour_leaves_a_cloak_pack_in_the_world() {
        let mut sim = equipped();
        sim.combat.worn_pack = Some(Pack::Cloak);
        sim.combat.cloak = Some(200);
        assert!(sim.throw_pack(0., -1.55));
        assert_eq!(sim.cloak_status(), (false, false));
        for _ in 0..90 {
            sim.step_packs();
        }
        assert_eq!(sim.dropped.len(), 1);
        assert_eq!(sim.worn_pack(), None);
        sim.combat.player_profile = 1;
        sim.step_packs();
        assert_eq!(sim.worn_pack(), Some(Pack::Cloak));
        assert_eq!(sim.cloak_status(), (false, false));
    }

    #[test]
    fn pack_footprint_catches_a_ledge_but_clears_open_space() {
        let mut world = World::empty();
        world.insert(V(-2., 0., 0.), V(2., 0., 0.), V(0., 2., 0.));
        let start = V(0., -0.05, 1.);
        let fall = V(0., 0., -2.);
        assert!(world.cast(start, fall).is_none());
        let (point, normal) = contact(&world, start, fall).unwrap();
        assert!((point - V(0., start.1, 0.)).length() < 0.0001);
        assert_eq!(normal, UP);
        assert!(contact(&world, V(0., -0.5, 1.), fall).is_none());
    }

    #[test]
    fn pickup_requires_a_free_slot_and_does_not_change_the_station_order() {
        let mut sim = equipped();
        let kits = std::sync::Arc::make_mut(&mut sim.combat.settings.loadouts);
        let mut energy = kits[0].clone();
        energy.pack = Some(Pack::Energy);
        energy.ammo = energy.base_ammo;
        kits.push(energy);
        let down = -std::f32::consts::FRAC_PI_2;
        assert!(sim.throw_pack(0., down));
        assert!(sim.queue_loadout(1));
        sim.combat.resupply();
        for _ in 0..80 {
            sim.step_packs();
        }
        assert_eq!(sim.worn_pack(), Some(Pack::Energy));
        assert_eq!(sim.dropped.len(), 1);
        assert!(sim.throw_pack(0., down));
        sim.step_packs();
        assert_eq!(sim.worn_pack(), Some(Pack::Ammo));
        assert_eq!(sim.combat.ammo, [30, 250, 25, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(sim.loadout_indices(), (1, 1));
        for _ in 0..80 {
            sim.step_packs();
        }
        assert!(sim.throw_pack(0., 0.));
        sim.step_packs();
        assert_eq!(sim.worn_pack(), Some(Pack::Energy));
        assert_eq!(sim.combat.ammo, [15, 100, 10, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert!(sim.throw_pack(0., 0.));
        sim.combat.resupply();
        assert_eq!(sim.worn_pack(), Some(Pack::Energy));
        assert_eq!(sim.combat.ammo, [15, 100, 10, 0, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn pickup_only_returns_surplus_and_never_refills_exhausted_types() {
        let mut sim = equipped();
        sim.combat.ammo = [14, 117, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert!(sim.throw_pack(0., -std::f32::consts::FRAC_PI_2));
        assert_eq!(sim.combat.ammo, [14, 100, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        sim.combat.ammo[1] -= 3;
        for _ in 0..80 {
            sim.step_packs();
        }
        assert!(sim.wearing_ammo_pack());
        assert_eq!(sim.combat.ammo, [14, 114, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        sim.combat.ammo = [0; 11];
        assert!(sim.throw_pack(0., -std::f32::consts::FRAC_PI_2));
        for _ in 0..80 {
            sim.step_packs();
        }
        assert!(sim.wearing_ammo_pack());
        assert_eq!(sim.combat.ammo, [0; 11]);
    }

    #[test]
    fn throw_inherits_motion_lands_fades_and_expires() {
        let mut sim = equipped();
        sim.velocity = V(1., 2., 3.);
        assert!(sim.throw_pack(0., 0.));
        assert_eq!(sim.dropped[0].velocity, V(1., 22., 11.));
        for _ in 0..310 {
            sim.step_packs();
        }
        let (_, [_, y, z, alpha], _) = sim.dropped_packs().next().unwrap();
        assert!(y > 20. && z.abs() < 0.05 && (0.50..0.55).contains(&alpha));
        for _ in 0..70 {
            sim.step_packs();
        }
        assert!(sim.dropped.is_empty());
        assert!(!sim.wearing_ammo_pack());
        sim.combat.resupply();
        assert!(sim.wearing_ammo_pack());
        assert_eq!(sim.combat.ammo, [30, 250, 25, 0, 0, 0, 0, 0, 0, 0, 0]);
    }
}
