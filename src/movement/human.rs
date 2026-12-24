//! Headless, two-connection movement and CTF objective harness. Each input
//! source submits moves, never positions. No socket, bot or prediction loop.
use super::*;
use crate::{
    combat::Combat,
    network::{Move, MOVE_MS},
};

#[derive(Default)]
struct Gear {
    repair: RepairTool,
    preview: crate::settings::equipment::Preview,
    pending: Option<crate::settings::Pack>,
    requested: bool,
    wait: bool,
    notice: crate::settings::equipment::Notice,
    picked: bool,
    sound: bool,
}
impl Gear {
    fn exchange(&mut self, s: &mut Simulation) {
        use std::mem::swap;
        swap(&mut self.repair, &mut s.repair);
        swap(&mut self.preview, &mut s.preview);
        swap(&mut self.pending, &mut s.pending_deploy);
        swap(&mut self.requested, &mut s.deploy_requested);
        swap(&mut self.wait, &mut s.wait_for_release);
        swap(&mut self.notice, &mut s.pickup_notice);
        swap(&mut self.picked, &mut s.picked_up_pack);
        swap(&mut self.sound, &mut s.throw_sound);
    }
}

pub struct HumanMatch {
    gear: Gear,
    scene: Simulation,
    other: Combat,
    visitor: crate::station::Visit,
    bodies: [Body; 2],
    animations: [Animation; 2],
    yaw: [f32; 2],
    spawned: [bool; 2],
    pitch: [f32; 2],
    jump: [bool; 2],
    hand_down: [[bool; 2]; 2],
    warnings: [(bool, bool); 2],
    feedback: [std::collections::VecDeque<crate::settings::equipment::Notice>; 2],
    observer: [ObserverInput; 2],
}

// Fixtures have stable mission teams, but damage callbacks record a client
// relative to the Combat that processed the hit. Restore the host perspective
// before script scoring, even when a previous tick did the damage.
fn exchange_bases(a: &mut Combat, b: &mut Combat) {
    for fixture in &mut a.fixtures {
        fixture.state.last_client = fixture.state.last_client.map(|x| x.other_perspective());
    }
    a.generators.reverse_players();
    a.exchange_beacons(b);
    std::mem::swap(&mut a.fixtures, &mut b.fixtures);
    std::mem::swap(&mut a.deployed_turrets, &mut b.deployed_turrets);
    std::mem::swap(&mut a.generators, &mut b.generators);
}

impl HumanMatch {
    /// Take an unstarted scene with collision and mission liquids installed.
    pub fn new(mut scene: Simulation, side: CtfTeam, name: &str) -> Result<Self, String> {
        if name.trim().is_empty()
            || name
                .chars()
                .any(|c| c.is_control() || matches!(c, '<' | '>'))
        {
            return Err("Invalid second player name".into());
        }
        if scene.direct_ctf || scene.combat.range.roster().len() != 0 {
            return Err("Use a fresh CTF scene".into());
        }
        scene.start_ctf_on(side, true)?;
        let first = scene.take_spawn_yaw().ok_or("missing team drop")?;
        let live = scene.ctf.as_mut().ok_or("missing mission")?;
        let (mut pos, second) = live.human_spawn(&scene.combat, side.opponent())?;
        pos = pos - UP * 0.001;
        let mut velocity = V::default();
        let support = scene.world.resolve(&mut pos, &mut velocity);
        let bodies = [
            Body {
                pos: scene.pos,
                support: scene.support,
                ..Default::default()
            },
            Body {
                pos,
                velocity,
                support,
                ..Default::default()
            },
        ];
        let c = &mut scene.combat;
        let mut other = Combat::new_life(c.water, c.settings.clone(), true);
        other.range.side = match side {
            CtfTeam::One => CtfTeam::Two,
            CtfTeam::Two => CtfTeam::One,
        };
        c.range.join_human(
            name.into(),
            c.settings.damage.profiles[other.player_profile],
            pos,
            second,
            side.opponent(),
        );
        live.tick(c, &scene.world, scene.pos, scene.velocity, false, 0)?;
        live.equip_peer(&mut other)?;
        other.initial_favourite()?;
        other.range.start_match();
        other.range.rigs = c.range.rigs.clone();
        other.range.join_human(
            "Local".into(),
            c.settings.damage.profiles[c.player_profile],
            scene.pos,
            first,
            side as u8,
        );
        Ok(Self {
            scene,
            other,
            visitor: Default::default(),
            gear: Default::default(),
            bodies,
            animations: Default::default(),
            yaw: [first, second],
            spawned: [true; 2],
            pitch: [0.; 2],
            jump: [false; 2],
            hand_down: Default::default(),
            warnings: Default::default(),
            feedback: Default::default(),
            observer: Default::default(),
        })
    }
    /// Control actions are delivered separately from the periodic moves.
    pub fn weapon_key(&mut self, player: usize, key: u32) -> Result<(), String> {
        let c = match player {
            0 => &mut self.scene.combat,
            1 => &mut self.other,
            _ => return Err("unknown player".into()),
        };
        if let Some(weapon) =
            self.scene
                .ctf
                .as_mut()
                .unwrap()
                .player_weapon_input(c, key, player == 1)?
        {
            self.with_player(player, |scene, _| {
                scene.stow_repair();
                scene.combat.select(weapon);
            });
        }
        Ok(())
    }
    pub fn beacon_key(&mut self, player: usize) -> Result<(), String> {
        let [yaw, pitch] = self.angles(player).ok_or("unknown player")?;
        self.with_player(player, |scene, _| scene.beacon_key(yaw, pitch))
            .unwrap()
    }
    pub fn pack_key(&mut self, player: usize, down: bool) -> Result<(), DeployError> {
        let [yaw, pitch] = self.angles(player).ok_or(DeployError::Unavailable)?;
        self.with_player(player, |scene, _| scene.pack_key(down, yaw, pitch))
            .unwrap()
    }
    pub fn throw_pack(&mut self, player: usize) -> bool {
        let Some([yaw, pitch]) = self.angles(player) else {
            return false;
        };
        self.with_player(player, |scene, _| scene.throw_pack(yaw, pitch))
            .unwrap()
    }
    pub fn request_respawn(&mut self, player: usize) -> Result<(), String> {
        let body = self.bodies.get(player).ok_or("unknown player")?;
        let actor = if player == 0 {
            &mut self.scene.combat
        } else {
            &mut self.other
        };
        self.scene
            .ctf
            .as_ref()
            .unwrap()
            .request_respawn(actor, body.pos)
    }
    pub fn use_repair_kit(&mut self, player: usize) -> Result<(), String> {
        match player {
            0 => self.scene.use_repair_kit(),
            1 => self.other.use_repair_kit(),
            _ => Err("unknown player".into()),
        }
    }
    /// Client throw-count commands are separate from periodic trigger bits.
    pub fn throw_command(&mut self, player: usize, command: &str) -> Result<(), String> {
        self.hand(player, crate::combat::hand::HandEvent::Command(command))
    }
    fn hand(
        &mut self,
        player: usize,
        event: crate::combat::hand::HandEvent<'_>,
    ) -> Result<(), String> {
        let body = self.bodies.get(player).ok_or("unknown player")?;
        let (s, c) = self.yaw[player].sin_cos();
        let (z, h) = self.pitch[player].sin_cos();
        let actor = if player == 0 {
            &mut self.scene.combat
        } else {
            &mut self.other
        };
        actor.hand_event(event, body.pos, V(s * h, c * h, z), body.velocity)
    }
    /// The throw command uses the last simulated view and velocity.
    pub fn throw_flag(&mut self, player: usize) -> Result<(), String> {
        let body = self.bodies.get(player).ok_or("unknown player")?;
        let (sin, cos) = self.yaw[player].sin_cos();
        let (up, flat) = self.pitch[player].sin_cos();
        let aim = V(sin * flat, cos * flat, up);
        let live = self.scene.ctf.as_mut().unwrap();
        if player == 0 {
            if self.scene.combat.status.health > 0. {
                live.throw(
                    body.pos,
                    body.velocity,
                    aim,
                    self.scene.combat.player_size(),
                )?;
            }
        } else if self.other.status.health > 0. {
            live.throw_peer(aim)?;
        }
        Ok(())
    }
    pub fn effects(&self, player: usize) -> Option<crate::network::PlayerEffects> {
        let actor = [&self.scene.combat, &self.other].get(player).copied()?;
        let (lock_warning, home_warning) = self.warnings[player];
        Some(crate::network::PlayerEffects {
            damage_flash: actor.damage_flash,
            whiteout: actor.grenades.whiteout,
            lock_warning,
            home_warning,
        })
    }
    pub fn objectives(&self, player: usize) -> Option<[crate::script::ctf::Objective; 4]> {
        let c = match player {
            0 => &self.scene.combat,
            1 => &self.other,
            _ => return None,
        };
        Some(
            self.scene
                .ctf
                .as_ref()?
                .objectives(c.range.team(None).into()),
        )
    }
    pub fn order_loadout(&mut self, player: usize, index: usize) -> bool {
        match player {
            0 => self.scene.order_loadout(index, false),
            1 => Simulation::select_order(&mut self.other, true, index, false),
            _ => false,
        }
    }
    /// Sample the opposing human on demand with the same pose used by Tab.
    /// No pose data is sent over the movement connection.
    pub fn peer_frame(&self, viewer: usize) -> Option<crate::TargetFrame> {
        let actors = [&self.scene.combat, &self.other];
        let observer = actors.get(viewer)?;
        let mut frame = observer.range.render(None);
        let i = 1 - viewer;
        let actor = actors[i];
        let profile = actor.player_profile;
        // Keep the body visible to the other player while the collision
        // roster excludes it. Both views use the same pending death clock.
        if let Some((seq, _, elapsed)) = actor.death_view() {
            if let Some(pose) = actor
                .range
                .rigs
                .as_ref()
                .and_then(|r| r[profile].death_pose(seq, elapsed))
            {
                let (sin, cos) = self.animations[i].facing.sin_cos();
                frame.fallen(self.bodies[i].pos, V(sin, cos, 0.), profile, pose);
            }
            return Some(frame);
        }
        if frame.count == 0 {
            return Some(frame);
        }
        let repair = if i == 0 {
            self.scene.repair.equipped()
        } else {
            self.gear.repair.equipped()
        };
        frame.weapons[0] = if repair {
            5
        } else {
            actor.status.weapon.model_slot() as u32 + 1
        };
        frame.packs[0] = actor.worn_pack.map_or(0, |p| p as u32 + 1);
        if actor.unarmed {
            frame.disarmed |= 1;
        }
        let anim = &self.animations[i];
        if let Some(rigs) = &actor.range.rigs {
            let rig = &rigs[profile];
            let pose = anim.pose(rig, self.pitch[i]);
            frame.poses[0] = pose;
            let weapon = actor.status.weapon;
            let elapsed = actor.settings.graphs[weapon as usize].cycle - actor.status.cooldown;
            let strength = weapon.muzzle_flash(elapsed);
            if !repair && !actor.unarmed && strength > 0. {
                let [x, y, z] = rig.player_tip(&pose, weapon.model_slot());
                let (sin, cos) = self.yaw[i].sin_cos();
                let V(x, y, z) = self.bodies[i].pos + V(cos * x + sin * y, cos * y - sin * x, z);
                frame.muzzles[0] = [x, y, z, strength, weapon as u32 as f32, 0., 0., 4.];
            }
            if let Some(jets) = &actor.settings.jets {
                frame.jets[0] = Exhaust {
                    feet: self.bodies[i].pos,
                    velocity: self.bodies[i].velocity,
                    facing: [self.yaw[i].cos(), -self.yaw[i].sin()],
                    jet_time: anim.jet_time,
                    jet_release: anim.jet_release,
                }
                .draw(&jets[profile], rig, &pose);
            }
        }
        Some(frame)
    }
    pub fn flag_transforms(&self) -> impl Iterator<Item = [f32; 8]> + '_ {
        let views = std::array::from_fn(|i| {
            let c = [&self.scene.combat, &self.other][i];
            let rig = &c.range.rigs.as_ref()?[c.player_profile];
            let mut view = ChaseView {
                pose: self.animations[i].pose(rig, self.pitch[i]),
                ..Default::default()
            };
            let V(x, y, z) = self.bodies[i].pos;
            view.body[..3].copy_from_slice(&[x, y, z]);
            view.body[9..11].copy_from_slice(&[self.yaw[i].cos(), -self.yaw[i].sin()]);
            Some((rig, view))
        });
        self.scene
            .ctf
            .as_ref()
            .unwrap()
            .human_flag_transforms(views)
    }
    pub fn loadouts(&self) -> [usize; 2] {
        [self.scene.combat.active_loadout, self.other.active_loadout]
    }
    pub fn weapons(&self) -> [crate::combat::Weapon; 2] {
        [self.scene.combat.status.weapon, self.other.status.weapon]
    }
    pub fn angles(&self, viewer: usize) -> Option<[f32; 2]> {
        Some([*self.yaw.get(viewer)?, self.pitch[viewer]])
    }
    pub fn take_spawn(&mut self, viewer: usize) -> Option<f32> {
        std::mem::take(self.spawned.get_mut(viewer)?).then(|| self.yaw[viewer])
    }
    pub fn voice_caption(
        &mut self,
        menu: &mut crate::script::ctf::voice::VoiceMenu,
    ) -> Result<(), String> {
        self.scene.voice_caption(menu)
    }
    pub fn chat_input(&self) -> (u8, u8, bool) {
        self.scene.chat.as_ref().map_or((0, 0, false), |chat| {
            let (global, open) = chat.chat_input();
            (global, chat.team_key(), open)
        })
    }
    pub fn message_key(&mut self, key: &str) -> Result<Option<(bool, String)>, String> {
        let Some(chat) = self.scene.chat.as_mut() else {
            return Ok(None);
        };
        Ok(chat.key(key)?.map(|text| (chat.team_message(), text)))
    }
    pub fn send_chat(&mut self, sender: usize, team: bool, text: String) -> Result<(), String> {
        self.scene
            .ctf
            .as_mut()
            .ok_or("missing CTF")?
            .send_chat(sender, team, text)
    }
    pub fn toggle_score(&mut self) -> Result<(), String> {
        self.scene.toggle_score()
    }

    /// Borrow the desktop render adapter for one human without ticking physics.
    /// All mission damage and client references return to host order afterwards.
    pub fn present<R>(
        &mut self,
        viewer: usize,
        elapsed: f64,
        draw: impl FnOnce(&mut Simulation, State) -> R,
    ) -> Option<R> {
        let flags = {
            let mut poses = self.flag_transforms();
            [poses.next()?, poses.next()?]
        };
        let yaw = *self.yaw.get(viewer)?;
        // Rendering may run less often than the move clock. Leave an
        // undelivered event in its client slot until the overlay consumes it.
        let pending = if viewer == 0 {
            &mut self.scene.pickup_notice
        } else {
            &mut self.gear.notice
        };
        if *pending == Default::default() {
            if let Some(notice) = self.feedback[viewer].pop_front() {
                *pending = notice;
            }
        }
        self.with_player(viewer, |scene, other| {
            scene.paired_flags = Some(flags);
            scene.sync_weapon_hud();
            scene.update_listener();
            let mut state = scene.present_state(
                elapsed.clamp(0., 0.1),
                scene.pos + UP * scene.combat.eye_height(),
                yaw,
            );
            // The Metal instance buffer reserves slots 0..32 for flight
            // and 32..40 for impacts. Keep tracer indices paired with shots.
            let tracers = scene.combat.tracers;
            for slots in [0..32, 32..40] {
                let mut free = slots.clone().filter(|&i| {
                    scene.combat.status.effects[i][3] == 0. && (i >= 32 || tracers[i].0[3] == 0.)
                });
                for i in slots {
                    let effect = other.status.effects[i];
                    if effect[3] == 0. && (i >= 32 || other.tracers[i].0[3] == 0.) {
                        continue;
                    }
                    let Some(j) = free.next() else { break };
                    state.combat.effects[j] = effect;
                    if i < 32 {
                        scene.combat.tracers[j] = other.tracers[i];
                    }
                }
            }
            let result = draw(scene, state);
            scene.combat.tracers = tracers;
            scene.paired_flags = None;
            scene.combat.status.events = 0;
            scene.picked_up_pack = false;
            result
        })
    }
    fn with_player<R>(
        &mut self,
        viewer: usize,
        action: impl FnOnce(&mut Simulation, &mut Combat) -> R,
    ) -> Option<R> {
        let body = self.bodies.get(viewer)?;
        let scene = &mut self.scene;
        if viewer == 1 {
            self.gear.exchange(scene);
            exchange_bases(&mut scene.combat, &mut self.other);
            std::mem::swap(&mut scene.combat, &mut self.other);
            scene.stations.exchange_visitor(&mut self.visitor);
        }
        std::mem::swap(&mut scene.animation, &mut self.animations[viewer]);
        scene.pos = body.pos;
        scene.velocity = body.velocity;
        scene.support = body.support;
        scene.jetting = body.jetting;
        let result = action(scene, &mut self.other);
        std::mem::swap(&mut scene.animation, &mut self.animations[viewer]);
        if viewer == 1 {
            self.gear.exchange(scene);
            scene.stations.exchange_visitor(&mut self.visitor);
            std::mem::swap(&mut scene.combat, &mut self.other);
            exchange_bases(&mut self.other, &mut scene.combat);
        }
        Some(result)
    }
    pub fn hand_items(&self) -> impl Iterator<Item = [f32; 8]> + '_ {
        self.scene
            .hand_grenades()
            .chain(self.other.grenades.instances(self.other.water))
    }
    pub fn positions(&self) -> [[f32; 3]; 2] {
        self.bodies.each_ref().map(|b| [b.pos.0, b.pos.1, b.pos.2])
    }
    pub fn captures(&self) -> [u32; 2] {
        self.scene.ctf.as_ref().unwrap().human_stat("flagCaps")
    }
    pub fn kills(&self) -> [u32; 2] {
        self.scene.ctf.as_ref().unwrap().human_stat("kills")
    }
    pub fn health(&self) -> [f32; 2] {
        [self.scene.combat.status.health, self.other.status.health]
    }
    /// Advance one input interval with four existing solver substeps.
    pub fn advance(&mut self, moves: [Move; 2]) -> Result<(), String> {
        let samples = moves.map(Move::expand);
        let mut inputs = std::array::from_fn::<_, 2, _>(|i| {
            let s = samples[i];
            self.yaw[i] += s.rotation[0];
            let limit = std::f32::consts::FRAC_PI_2;
            self.pitch[i] = (self.pitch[i] - s.rotation[1]).clamp(-limit, limit);
            let jump = s.triggers[2];

            Input {
                yaw: self.yaw[i],
                pitch: self.pitch[i],
                fire: s.triggers[0],
                forward: s.axes[1],
                right: s.axes[0],
                jump,
                jet: s.triggers[3],
                ..Default::default()
            }
        });
        for (i, sample) in samples.iter().enumerate() {
            for (slot, down) in sample.triggers[4..].iter().copied().enumerate() {
                if self.hand_down[i][slot] != down {
                    self.hand(
                        i,
                        crate::combat::hand::HandEvent::Trigger {
                            mine: slot == 1,
                            down,
                        },
                    )?;
                    self.hand_down[i][slot] = down;
                }
            }
        }
        let scene = &mut self.scene;
        let ms = (DT * 1000.).round() as u32;
        for (i, c) in [&mut scene.combat, &mut self.other].into_iter().enumerate() {
            self.observer[i].update(c, &mut inputs[i]);
            self.bodies[i].pending_jump = inputs[i].jump && !self.jump[i];
            self.jump[i] = inputs[i].jump;
        }
        for step in 0..MOVE_MS / ms {
            let scene = &mut self.scene;
            let live = scene.ctf.as_mut().unwrap();
            if let Some(field) = scene
                .combat
                .settings
                .station
                .as_ref()
                .and_then(|s| s.field.as_ref())
            {
                for station in &mut scene.stations.placed {
                    station.advance(field, u64::from(ms));
                }
            }
            let mut spawned = [false; 2];
            for (i, c) in [&mut scene.combat, &mut self.other].into_iter().enumerate() {
                if c.status.health > 0. || !c.advance_death(ms) {
                    continue;
                }
                let (pos, yaw) = live.respawn(c)?;
                let mut settings = c.settings.clone();
                settings.tuning.armour = scene.spawn_armour;
                let mut fresh = Combat::new_life(c.water, settings, true);
                fresh.take_mission_vehicles(c);
                fresh.retain_flight(c);
                fresh.range = std::mem::take(&mut c.range);
                fresh.fixtures = std::mem::take(&mut c.fixtures);
                fresh.deployed_turrets = std::mem::take(&mut c.deployed_turrets);
                fresh.generators = c.generators;
                fresh.queued_client = c.queued_client.take();
                fresh.queued_loadout = c.queued_loadout;
                fresh.queued_repair = c.queued_repair;
                *c = fresh;
                if i == 0 {
                    live.equip_local(c)?;
                }
                self.spawned[i] = true;
                self.yaw[i] = yaw;
                self.pitch[i] = 0.;
                inputs[i] = Input {
                    yaw,
                    ..Default::default()
                };
                self.bodies[i] = Body {
                    pos: pos - UP * 0.001,
                    ..Default::default()
                };
                let b = &mut self.bodies[i];
                b.support = scene.world.resolve(&mut b.pos, &mut b.velocity);
                self.animations[i] = Animation::default();
                spawned[i] = true;
            }
            let first = &mut scene.combat;
            let second = &mut self.other;
            let sync = |a: &mut Combat, b: &Combat, i: usize, bodies: &[Body; 2]| {
                let body = &bodies[i];
                a.range
                    .human_pose(body.pos, body.velocity, self.yaw[i], body.jetting, b)
            };
            sync(first, second, 1, &self.bodies);
            sync(second, first, 0, &self.bodies);
            if spawned[1] {
                let local = &self.bodies[0];
                live.tick(first, &scene.world, local.pos, local.velocity, false, 0)?;
                live.equip_peer(second)?;
            }
            first.generators.tick(first.settings.generator.as_ref(), DT);
            for i in 0..2 {
                let c = if i == 0 {
                    &mut *first
                } else {
                    exchange_bases(first, second);
                    &mut *second
                };
                let input = inputs[i];
                let body = &mut self.bodies[i];
                let (sin, cos) = input.yaw.sin_cos();
                let (up, flat) = input.pitch.sin_cos();
                let aim = V(sin * flat, cos * flat, up);
                let visit = if i == 0 {
                    &scene.stations.visit
                } else {
                    &self.visitor
                };
                c.in_station = visit.occupied();
                let (tool, wait) = if i == 0 {
                    (&scene.repair, &mut scene.wait_for_release)
                } else {
                    (&self.gear.repair, &mut self.gear.wait)
                };
                *wait &= input.fire;
                let fire = input.fire
                    && !*wait
                    && !tool.equipped()
                    && c.status.health > 0.
                    && !visit.unmounted();
                if step == 0 {
                    c.input(fire)
                } else {
                    c.hold(fire)
                }
                c.tick_actor(
                    DT,
                    &scene.world,
                    body.pos + UP * c.eye_height(),
                    &mut body.velocity,
                    aim,
                );
            }
            exchange_bases(second, first);
            scene.world.destroyed = first.generators.destroyed;
            // Both advances see the same starting poses. Apply incoming damage
            // through the victim's own callbacks, preserving simultaneous shots.
            let deliver = |shooter: &mut Combat, victim: &mut Combat, body: &mut Body| {
                for mut hit in shooter.range.incoming.drain(..) {
                    hit.owner = crate::combat::Hit::other_perspective(hit.owner);
                    victim.armour_hit(hit, None);
                }
                let impulse = std::mem::take(&mut shooter.range.impulse);
                body.velocity = body.velocity + impulse * (1. / victim.settings.tuning.armour.mass);
            };
            deliver(first, second, &mut self.bodies[1]);
            deliver(second, first, &mut self.bodies[0]);
            let service = |stations: &mut crate::station::Stations,
                           visit: &crate::station::Visit,
                           body: &Body,
                           c: &mut Combat| {
                if c.status.health <= 0. {
                    stations.clear();
                    Service::Free
                } else {
                    stations.tick_with_visitor(body.pos, body.velocity, c, DT, Some(visit))
                }
            };
            let local_service = service(&mut scene.stations, &self.visitor, &self.bodies[0], first);
            // Run the other visit against the same power grid and fixtures.
            scene.stations.exchange_visitor(&mut self.visitor);
            exchange_bases(first, second);
            let peer_service = service(&mut scene.stations, &self.visitor, &self.bodies[1], second);
            exchange_bases(second, first);
            scene.stations.exchange_visitor(&mut self.visitor);
            for (i, (c, service)) in [(&mut *first, local_service), (&mut *second, peer_service)]
                .into_iter()
                .enumerate()
            {
                let body = &mut self.bodies[i];
                let takeoff = body.pending_jump && body.support.is_some();
                let landing = body.support.is_none() && body.velocity.2 < -5.;
                if service != Service::Free {
                    body.velocity = V::default();
                    body.jetting = false;
                    body.pending_jump = false;
                    if service != Service::Hold {
                        c.advance_pack(0., Some(false));
                    }
                    match service {
                        Service::Enter { origin, lift } => {
                            self.animations[i] = Animation::default();
                            (body.pos, body.support) =
                                station_position(&scene.world, origin, lift, &mut body.velocity)
                        }
                        Service::EnterField(at) => body.pos = at,
                        _ => {}
                    }
                } else if c.status.health > 0. {
                    step_player(
                        body,
                        &scene.world,
                        c,
                        inputs[i],
                        (scene.liquid_density, scene.viscosity),
                        &mut GroundAudio::default(),
                    );
                }
                self.animations[i].advance(
                    c,
                    inputs[i],
                    AnimationState {
                        velocity: body.velocity,
                        supported: body.support.is_some(),
                        jetting: body.jetting,
                        station: if i == 0 {
                            scene.stations.occupied()
                        } else {
                            self.visitor.occupied()
                        },
                        repair: if i == 0 {
                            scene.repair.held
                        } else {
                            self.gear.repair.held
                        },
                        takeoff,
                        landing,
                    },
                );
            }
            sync(first, second, 1, &self.bodies);
            sync(second, first, 0, &self.bodies);
            scene.stations.charge_fixtures(first, DT);
            live.update_power(&scene.stations);
            live.update_stations(&scene.stations, first);
            let local = &self.bodies[0];
            let (feedback, result) = live.tick_clients(
                &scene.combat,
                &scene.world,
                local.pos,
                local.velocity,
                false,
                ms,
            );
            if let Err(error) = result {
                scene.combat.callback_failed("CTF update", &error);
            }
            for (queue, notice) in self.feedback.iter_mut().zip(feedback) {
                if let Some(notice) = notice {
                    // The opposite desktop can remain unpresented indefinitely.
                    if queue.len() >= 32 {
                        queue.pop_front();
                    }
                    queue.push_back(notice);
                }
            }
            match live.human_defenses(&mut scene.combat, &mut self.other, &scene.world, DT) {
                Ok(warnings) => self.warnings = warnings,
                Err(error) => scene.combat.callback_failed("CTF defenses", &error),
            }
            for (i, input) in inputs.iter().enumerate() {
                self.with_player(i, |scene, _| {
                    if scene.combat.status.health <= 0. || scene.stations.occupied() {
                        scene.cancel_deployment();
                        scene.stow_repair();
                    } else {
                        let (sin, cos) = input.yaw.sin_cos();
                        let (up, flat) = input.pitch.sin_cos();
                        scene.advance_deployment(input.yaw, input.pitch);
                        scene.repair_step(input.fire, V(sin * flat, cos * flat, up));
                    }
                    if std::mem::take(&mut scene.combat.grenades.drop_pack) {
                        scene.throw_pack(input.yaw, input.pitch);
                    }
                    scene.collect_weapons(i == 0);
                    scene.collect_packs(i == 0);
                });
            }
        }
        Ok(())
    }
}

#[test]
#[ignore = "local installer"]
fn shared_human_match() {
    use crate::network::{
        ClientFields, ControlUpdate, Inbox, MoveQueue, Sample, ServerView, VisibilityDelta,
    };
    let (inv, settings) =
        crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    let rigs = inv.armour(&settings).unwrap();
    use crate::script::controls::{Bindings, Controls};
    let mut source = String::new();
    crate::Inventory::visit_scripts(std::path::Path::new(crate::INSTALLER), |path, bytes| {
        if path == "scripts/controldefaults.cs" {
            source = bytes.iter().copied().map(char::from).collect();
        }
    })
    .unwrap();
    let bindings = Bindings::from_script(&source).unwrap();
    // Aim the same powered defense at team 1 in each client order.
    {
        let terrain = inv.terrain("beggarsrun").unwrap();
        let mut mesh = inv.interiors(&terrain.instances).unwrap();
        inv.append_shapes(&mut mesh, &terrain.fixtures).unwrap();
        inv.append_generators(&mut mesh, &terrain, &settings)
            .unwrap();
        inv.append_stations(&mut mesh, &terrain, &settings).unwrap();
        for side in [CtfTeam::One, CtfTeam::Two] {
            let scene = Simulation::new(&terrain, &mesh, settings.clone());
            let mut game = HumanMatch::new(scene, side, "Visitor").unwrap();
            let start = game.scene.ctf.as_ref().unwrap().test_plasma_muzzle() + V(0., 20., 3.);
            game.scene.world = World::empty();
            let victim = usize::from(side == CtfTeam::Two);
            let health = game.health();
            let idle = Sample::default().quantize().unwrap();
            for _ in 0..85 {
                game.bodies[victim] = Body {
                    pos: start,
                    ..Default::default()
                };
                game.advance([idle; 2]).unwrap();
                assert!(!game.scene.combat.callback_error && !game.other.callback_error);
                if game.health()[victim] < health[victim] {
                    break;
                }
            }
            assert!(
                game.health()[victim] < health[victim],
                "defense missed human {victim}"
            );
            assert_eq!(game.health()[1 - victim], health[1 - victim]);
            // A failing script is reported without ending the shared match.
            game.scene.ctf_live().inject_fault();
            game.advance([idle; 2]).unwrap();
            assert!(game.scene.combat.callback_error);
        }
    }
    for map in ["dangerouscrossing", "katabatic", "archipelago"] {
        let terrain = inv.terrain(map).unwrap();
        let mut mesh = inv.interiors(&terrain.instances).unwrap();
        inv.append_shapes(&mut mesh, &terrain.fixtures).unwrap();
        inv.append_generators(&mut mesh, &terrain, &settings)
            .unwrap();
        inv.append_stations(&mut mesh, &terrain, &settings).unwrap();
        for side in [CtfTeam::One, CtfTeam::Two] {
            let mut scene = Simulation::new(&terrain, &mesh, settings.clone());
            scene.set_target_armour(&rigs);
            let mut game = HumanMatch::new(scene, side, "Visitor").unwrap();
            let before = game.positions();
            let idle_pose = game.peer_frame(0).unwrap().poses[0];
            assert_ne!(idle_pose.count, 0);
            assert!(game.peer_frame(2).is_none());
            assert_ne!(before[0], before[1]);
            let mut queues = [MoveQueue::default(), MoveQueue::default()];
            let mut receivers = [Inbox::default(), Inbox::default()];
            let mut keys = [Controls::new(0.125), Controls::new(0.125)];
            let grenades = [
                game.scene.combat.stock.items["grenade"],
                game.other.stock.items["grenade"],
            ];
            let full = game.health();
            game.other.status.health -= 0.01;
            game.use_repair_kit(1).unwrap();
            assert_eq!(game.other.stock.items["repairkit"], 0);
            assert_eq!(game.scene.combat.stock.items["repairkit"], 1);
            assert!(game.use_repair_kit(2).is_err());
            for tick in 0..48 {
                let moves = std::array::from_fn(|i| {
                    let sample = Sample {
                        axes: if i == 0 { [1., 0., 0.] } else { [0., 1., 0.] },
                        ..Default::default()
                    };
                    let release = 40 + i * 4;
                    // The first release falls inside HandInventory::onUse's
                    // initial timeout. The spawn kit has no mines.
                    if matches!(tick, 3 | 8 | 20 | 25 | 35) || tick == release {
                        for command in keys[i]
                            .event(
                                &bindings,
                                if matches!(tick, 20 | 25) {
                                    "placeMine"
                                } else {
                                    "throwGrenade"
                                },
                                if matches!(tick, 3 | 20 | 35) { 1. } else { 0. },
                                90.,
                            )
                            .unwrap()
                        {
                            game.throw_command(i, &command).unwrap();
                        }
                    }
                    let (_, mut counters) = keys[i].sample().unwrap();
                    counters[3] = u32::from(tick >= 12 && i == 1);
                    queues[i].collect(sample, counters).unwrap();
                    let mut buf = [0; 32];
                    let camera = ClientFields {
                        first_person: i == 0,
                        control_value: 0,
                        fov: (tick == 0).then_some(90),
                    };
                    let end = queues[i].write_client(&mut buf, i, camera).unwrap();
                    assert_eq!(receivers[i].receive(&buf, i), Some((camera, end)));
                    receivers[i].take_move().unwrap()
                });
                game.advance(moves).unwrap();
                assert!(!game.scene.combat.callback_error && !game.other.callback_error);
                for i in 0..2 {
                    let actor = [&game.scene.combat, &game.other][i];
                    assert_eq!(
                        actor.stock.items["grenade"],
                        grenades[i] - u32::from(tick >= 40 + i * 4),
                        "{map} {side:?} tick {tick} player {i}"
                    );
                    let mut ack = [0; 24];
                    let effects = game.effects(i).unwrap();
                    let end = receivers[i].write_effects(&mut ack, i, effects).unwrap();
                    let view = ServerView {
                        control: ControlUpdate::Reference(game.positions()[i]),
                        ..Default::default()
                    };
                    let end = view.write(&mut ack, end).unwrap();
                    let delta = VisibilityDelta {
                        fov: Some(90),
                        ..Default::default()
                    };
                    let end = delta.write(&mut ack, end).unwrap();
                    assert!(queues[i]
                        .read_uncorrected(&ack[..(end - 1) / 8], i)
                        .is_none());
                    assert_eq!(
                        queues[i].read_uncorrected(&ack, i),
                        Some((effects, view, delta, end))
                    );
                }
            }
            assert!((game.health()[1] - full[1]).abs() < 0.00001);
            assert!(game.bodies[1].jetting && !game.bodies[0].jetting);
            let peer = game.peer_frame(0).unwrap();
            assert_ne!(peer.poses[0].bones, idle_pose.bones);
            assert_ne!(peer.jets[0], JetFrames::default());
            assert_eq!(game.peer_frame(1).unwrap().jets[0], JetFrames::default());
            for (pos, old) in game.positions().iter().zip(before) {
                assert!((pos[0] - old[0]).hypot(pos[1] - old[1]) > 0.1);
            }
            // Previous movement steps used a repair kit without a desktop
            // presentation pass. Consume outstanding feedback before stealing.
            for viewer in 0..2 {
                game.present(viewer, 0., |s, _| {
                    for _ in 0..8 {
                        if s.take_hud_notice() == Default::default() {
                            return;
                        }
                    }
                    panic!("pending client feedback did not drain");
                })
                .unwrap();
            }
            let homes = game
                .scene
                .ctf
                .as_ref()
                .unwrap()
                .models()
                .map(|(m, _)| m.position)
                .collect::<Vec<_>>();
            let idle = Sample::default().quantize().unwrap();
            for (sender, team, recipient) in [
                (0, false, [true, true]),
                (1, true, [false, true]),
                (1, false, [true, true]),
                (0, true, [true, false]),
            ] {
                game.send_chat(sender, team, "hello".into()).unwrap();
                game.advance([idle; 2]).unwrap();
                for (i, expected) in recipient.into_iter().enumerate() {
                    let got = game.present(i, 0., |s, _| s.take_hud_notice().0).unwrap();
                    assert_eq!(got.contains("hello"), expected, "{sender} {team} {i} {got}");
                }
            }
            for i in [1, 0] {
                let team = if i == 0 {
                    side as usize
                } else {
                    side.opponent() as usize
                };
                for flag in [2 - team, team - 1] {
                    let [x, y, z] = homes[flag];
                    game.bodies[i] = Body {
                        pos: V(x, y, z),
                        ..Default::default()
                    };
                    game.advance([idle; 2]).unwrap();
                    for viewer in 0..2 {
                        let (line, clip) = game
                            .present(viewer, 0., |s, _| {
                                let requested = s.pickup_notice.sound.clone();
                                let (line, clip) = s.take_hud_notice();
                                (
                                    line,
                                    requested.filter(|_| clip.is_some_and(|v| v.len() > 44)),
                                )
                            })
                            .unwrap();
                        let (expected, sound) = match (flag == team - 1, viewer == i) {
                            (false, true) => ("You took", "fx/misc/flag_snatch.wav"),
                            (false, false) => {
                                ("Your flag has been taken", "fx/misc/flag_taken.wav")
                            }
                            (true, true) => ("You captured", "fx/misc/flag_capture.wav"),
                            (true, false) => ("Your flag was captured", "fx/misc/flag_lost.wav"),
                        };
                        assert!(
                            line.contains(expected),
                            "{map} team {team} viewer {viewer}: {line:?} expected {expected}"
                        );
                        assert_eq!(clip.as_deref(), Some(sound), "{map} {line}");
                    }
                }
                assert_eq!(game.captures()[i], 1);
                game.bodies[i].pos = game.bodies[i].pos + V(20., 0., 0.);
                game.advance([idle; 2]).unwrap();
            }
            assert_eq!(game.captures(), [1, 1]);
            game.scene.toggle_score().unwrap();
            assert!(game.scene.score_pixels().is_some());
            game.scene.ctf.as_mut().unwrap().check_human("Visitor");
            let shooter = ((side as usize) - 1) ^ usize::from(map == "archipelago");
            let victim = 1 - shooter;
            let stolen = [2 - side as usize, side as usize - 1];
            let index = stolen[victim];
            let [x, y, z] = homes[index];
            game.bodies[victim] = Body {
                pos: V(x, y, z),
                ..Default::default()
            };
            game.advance([idle; 2]).unwrap();
            assert_eq!(game.objectives(shooter).unwrap()[index * 2].image, 0);
            let [x, y, z] = homes[0];
            for (i, body) in game.bodies.iter_mut().enumerate() {
                *body = Body {
                    pos: V(x, y + 10. * i as f32, z + 400.),
                    ..Default::default()
                };
            }
            game.yaw = [0., std::f32::consts::PI];
            let mut fire = [idle; 2];
            fire[shooter] = Sample {
                triggers: [true, false, false, false, false, false],
                ..Default::default()
            }
            .quantize()
            .unwrap();
            let mut hit_flash = false;
            for _ in 0..300 {
                game.advance(fire).unwrap();
                if game.health()[victim] > 0. && game.effects(victim).unwrap().damage_flash > 0. {
                    let mut frame = [0; 8];
                    receivers[victim]
                        .write_effects(&mut frame, 0, game.effects(victim).unwrap())
                        .unwrap();
                    let (received, _) = queues[victim].read_effects(&frame, 0).unwrap();
                    hit_flash |= received.damage_flash > 0.;
                }
                if game.health()[victim] <= 0. {
                    break;
                }
            }
            assert!(hit_flash, "{map} {side:?}");
            assert_eq!(game.health()[victim], 0., "{map} {side:?}");
            assert_eq!(game.kills()[shooter], 1, "{map} {side:?}");
            let dead = game.positions()[victim];
            let dropped = game.objectives(shooter).unwrap();
            assert_ne!(dropped[index * 2].image, 0);
            assert_ne!(dropped[index * 2 + 1].image, 0);
            let [x, y, z] = dropped[index * 2].position;
            game.bodies[shooter] = Body {
                pos: V(x, y, z),
                ..Default::default()
            };
            let mut respawn = [idle; 2];
            respawn[victim] = fire[shooter];
            game.advance(respawn).unwrap();
            assert_eq!(game.health()[victim], 0.);
            assert_eq!(game.objectives(shooter).unwrap()[index * 2 + 1].image, 0);
            for _ in 0..150 {
                game.advance([idle; 2]).unwrap();
                if game.scene.combat.status.respawn <= 0. && game.other.status.respawn <= 0. {
                    break;
                }
            }
            let before = game.positions()[shooter];
            game.advance(respawn).unwrap();
            assert!(game.health()[victim] > 0., "{map} {side:?}");
            assert_ne!(game.positions()[victim], dead);
            assert!((game.positions()[shooter][2] - before[2]).abs() < 5.);
            assert_eq!(game.kills()[shooter], 1);
            assert_eq!(game.captures(), [1, 1]);
            assert_eq!(
                game.scene.combat.status.weapon,
                crate::combat::Weapon::Blaster
            );
            assert_eq!(game.other.status.weapon, crate::combat::Weapon::Blaster);
            game.weapon_key(0, 2).unwrap();
            game.weapon_key(1, 3).unwrap();
            for _ in 0..18 {
                game.advance([idle; 2]).unwrap();
            }
            assert_eq!(
                game.weapons(),
                [crate::combat::Weapon::Disc, crate::combat::Weapon::Chain]
            );
            // Both players steal, then throw in opposite directions. Each
            // view keeps the empty stand separate from the moving flag.

            for (i, index) in stolen.into_iter().enumerate() {
                let [x, y, z] = homes[index];
                game.bodies[i] = Body {
                    pos: V(x, y, z),
                    ..Default::default()
                };
            }
            game.advance([idle; 2]).unwrap();
            for (i, index) in stolen.into_iter().enumerate() {
                let icons = game.objectives(i).unwrap();
                assert_eq!(icons[index * 2].image, 0, "{map} {side:?} {i}");
                assert_ne!(icons[index * 2 + 1].image, 0);
                game.bodies[i].pos.2 += 50.;
                game.yaw[i] = if i == 0 { 0. } else { std::f32::consts::PI };
                game.pitch[i] = 0.;
            }
            game.advance([idle; 2]).unwrap();
            for pose in game.flag_transforms() {
                assert_eq!(pose[7], 1.);
                assert!(pose[..7].iter().all(|v| v.is_finite()));
            }
            let carried = game.flag_transforms().collect::<Vec<_>>();
            for b in &mut game.bodies {
                b.pos.2 += 5.;
            }
            for (pose, old) in game.flag_transforms().zip(carried) {
                assert!((pose[6] - old[6] - 5.).abs() < 0.01);
            }
            for b in &mut game.bodies {
                b.pos.2 -= 5.;
            }
            for i in [1, 0] {
                game.throw_flag(i).unwrap();
            }
            let start = game.objectives(0).unwrap();
            game.advance([idle; 2]).unwrap();
            for (i, index) in stolen.into_iter().enumerate() {
                let icons = game.objectives(i).unwrap();
                assert_ne!(icons[index * 2].image, 0);
                assert_eq!(icons[index * 2 + 1].position, homes[index]);
                let dy = icons[index * 2].position[1] - start[index * 2].position[1];
                assert!(if i == 0 { dy > 0. } else { dy < 0. }, "{map} {i} {dy}");
            }
            assert!(game.throw_flag(2).is_err());
            let pads = [side as u8, side.opponent()].map(|team| {
                let fixture = game
                    .scene
                    .combat
                    .fixtures
                    .iter()
                    .find(|f| f.station().is_some() && f.team == team.into())
                    .unwrap();
                game.scene
                    .stations
                    .ai_pad(settings.station.as_ref().unwrap(), fixture.position)
                    .unwrap()
                    .0
            });
            let heavy = settings
                .loadouts
                .iter()
                .position(|k| k.profile == 2)
                .unwrap();
            assert!(game.order_loadout(1, heavy));
            assert!(!game.order_loadout(0, 0));
            for (i, pos) in pads.into_iter().rev().enumerate() {
                game.bodies[i] = Body {
                    pos,
                    ..Default::default()
                };
            }
            game.advance([idle; 2]).unwrap();
            assert!(
                !game.scene.stations.occupied() && !game.visitor.occupied(),
                "{map}"
            );
            for visit in [&game.scene.stations.visit, &game.visitor] {
                assert_eq!(
                    visit.notice.as_ref().unwrap().line,
                    "Access Denied -- Wrong team."
                );
            }
            for (i, pos) in pads.into_iter().enumerate() {
                game.bodies[i] = Body {
                    pos,
                    ..Default::default()
                };
            }
            for _ in 0..48 {
                game.advance([idle; 2]).unwrap();
            }
            assert_eq!(game.loadouts(), [1, heavy], "{map} {side:?}");
            assert_eq!(game.other.player_profile, 2);
            let heavy_frame = game.peer_frame(0).unwrap();
            assert_eq!(heavy_frame.instances[0][7], 2.);
            assert_ne!(heavy_frame.poses[0].count, 0);
            assert_ne!(heavy_frame.packs[0], 0);
            assert_eq!(game.scene.combat.range.roster().next().unwrap().armour, 2);
            assert_eq!(game.scene.combat.player_profile, 0);
            assert!(game.scene.stations.occupied() && game.visitor.occupied());
            game.bodies[0].pos.2 += 10.;
            game.advance([idle; 2]).unwrap();
            assert!(!game.scene.stations.occupied() && game.visitor.occupied());
            // Both players leave their stations and discard their own pack.
            game.bodies[1].pos.2 += 10.;
            game.advance([idle; 2]).unwrap();
            assert!(game.throw_pack(1));
            assert!(game.other.worn_pack.is_none());
            assert!(game.scene.worn_pack().is_some());
            assert!(game.throw_pack(0));
            assert_eq!(game.scene.dropped.len(), 2);
            let center = game.bodies[1].pos + UP * game.other.player_size().2 * 0.5;
            game.scene
                .dropped
                .push(packs::Drop::resting(crate::settings::Pack::Repair, center));
            game.advance([idle; 2]).unwrap();
            assert_eq!(game.other.worn_pack, Some(crate::settings::Pack::Repair));
            assert!(game.scene.worn_pack().is_none());
            assert_eq!(game.scene.dropped.len(), 2);
            game.pack_key(1, true).unwrap();
            game.pack_key(1, false).unwrap();
            assert!(game.gear.repair.equipped());
            assert!(!game.scene.repair.equipped());
            game.weapon_key(1, 1).unwrap();
            assert!(!game.gear.repair.equipped());
            // The visitor attacks the host's station. Let both players run
            // several more steps before checking script ownership.
            let i = game
                .scene
                .combat
                .fixtures
                .iter()
                .position(|f| f.station().is_some() && f.team == side as u32)
                .unwrap();
            let target = &game.scene.combat.fixtures[i];
            let origin = target.center + UP * (target.half.2 + 0.2);
            for _ in 0..40 {
                game.other.test_incoming_disc(origin, UP * -100.);
                game.advance([idle; 2]).unwrap();
                if !game.scene.combat.fixtures[i].intact() {
                    break;
                }
            }
            assert!(!game.scene.combat.fixtures[i].intact(), "{map} {side:?}");
            game.advance([idle; 2]).unwrap();
            let station = &game.scene.combat.fixtures[i];
            assert_eq!(station.state.last_team, Some(side.opponent()));
            assert!(matches!(
                station.state.last_client,
                Some(crate::settings::static_damage::Attacker::Peer(0))
            ));
            assert!(station.destroyed_from.is_none());
            assert!(game.other.fixtures.is_empty());
            if map == "katabatic" {
                let before = game.scene.ctf.as_ref().unwrap().human_stat("suicides");
                game.request_respawn(1).unwrap();
                game.advance([idle; 2]).unwrap();
                assert_eq!(game.other.status.health, 0.);
                assert_eq!(
                    game.scene.ctf.as_ref().unwrap().human_stat("suicides"),
                    [before[0], before[1] + 1]
                );
            }
            if map == "archipelago" {
                let &(bit, center, half) = game
                    .scene
                    .world
                    .generators
                    .iter()
                    .find(|(bit, _, _)| {
                        game.scene.combat.generators.teams[bit.trailing_zeros() as usize]
                            == Some(side as u32)
                    })
                    .unwrap();
                for _ in 0..40 {
                    game.other
                        .test_incoming_disc(center + UP * (half.2 + 0.2), UP * -100.);
                    game.advance([idle; 2]).unwrap();
                    if game.scene.combat.generators.destroyed & bit != 0 {
                        break;
                    }
                }
                let bank = &game.scene.combat.generators;
                assert_ne!(bank.destroyed & bit, 0);
                assert_eq!(game.scene.world.destroyed, bank.destroyed);
                assert_eq!(bank.last_team(bit), Some(side.opponent()));
                assert!(matches!(
                    bank.last_client(bit),
                    Some(crate::settings::static_damage::Attacker::Peer(0))
                ));
            }
        }
    }
}
