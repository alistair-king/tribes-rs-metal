//! Headless, two-connection movement and CTF objective harness. Each input
//! source submits moves, never positions. No socket, bot or prediction loop.
use super::*;
use crate::{
    combat::Combat,
    network::{Move, MOVE_MS},
};

pub struct HumanMatch {
    scene: Simulation,
    other: Combat,
    visitor: crate::station::Visit,
    bodies: [Body; 2],
    yaw: [f32; 2],
    pitch: [f32; 2],
    jump: [bool; 2],
    observer: [ObserverInput; 2],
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
            bodies,
            yaw: [first, second],
            pitch: [0.; 2],
            jump: [false; 2],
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
            c.select(weapon);
        }
        Ok(())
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
        let (actor, opponent) = match player {
            0 => (&self.scene.combat, &self.other),
            1 => (&self.other, &self.scene.combat),
            _ => return None,
        };
        let (lock_warning, home_warning) = opponent.warnings_for(crate::fire::Target::Armour(0));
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
    pub fn loadouts(&self) -> [usize; 2] {
        [self.scene.combat.active_loadout, self.other.active_loadout]
    }
    pub fn weapons(&self) -> [crate::combat::Weapon; 2] {
        [self.scene.combat.status.weapon, self.other.status.weapon]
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
        let mut inputs = std::array::from_fn::<_, 2, _>(|i| {
            let s = moves[i].expand();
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
        let scene = &mut self.scene;
        let live = scene.ctf.as_mut().unwrap();
        let ms = (DT * 1000.).round() as u32;
        for (i, c) in [&mut scene.combat, &mut self.other].into_iter().enumerate() {
            self.observer[i].update(c, &mut inputs[i]);
            self.bodies[i].pending_jump = inputs[i].jump && !self.jump[i];
            self.jump[i] = inputs[i].jump;
        }
        for _ in 0..MOVE_MS / ms {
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
                fresh.generators = c.generators;
                fresh.queued_client = c.queued_client.take();
                fresh.queued_loadout = c.queued_loadout;
                fresh.queued_repair = c.queued_repair;
                *c = fresh;
                if i == 0 {
                    live.equip_local(c)?;
                }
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
            for (i, c) in [&mut *first, &mut *second].into_iter().enumerate() {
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
                c.input(input.fire && c.status.health > 0. && !visit.unmounted());
                c.tick(
                    DT,
                    &scene.world,
                    body.pos + UP * c.eye_height(),
                    &mut body.velocity,
                    aim,
                );
            }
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
            let target = crate::fire::Target::Armour(0);
            let (lock, home) = first.warnings_for(target);
            second.incoming_warnings(lock, home)?;
            let (lock, home) = second.warnings_for(target);
            first.incoming_warnings(lock, home)?;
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
            std::mem::swap(&mut first.fixtures, &mut second.fixtures);
            std::mem::swap(&mut first.generators, &mut second.generators);
            let peer_service = service(&mut scene.stations, &self.visitor, &self.bodies[1], second);
            std::mem::swap(&mut first.fixtures, &mut second.fixtures);
            std::mem::swap(&mut first.generators, &mut second.generators);
            scene.stations.exchange_visitor(&mut self.visitor);
            for (i, (c, service)) in [(&mut *first, local_service), (&mut *second, peer_service)]
                .into_iter()
                .enumerate()
            {
                if c.callback_error {
                    return Err(format!("human {} combat callback failed", i + 1));
                }
                let body = &mut self.bodies[i];
                if service != Service::Free {
                    body.velocity = V::default();
                    body.jetting = false;
                    body.pending_jump = false;
                    if service != Service::Hold {
                        c.advance_pack(0., Some(false));
                    }
                    match service {
                        Service::Enter { origin, lift } => {
                            (body.pos, body.support) =
                                station_position(&scene.world, origin, lift, &mut body.velocity)
                        }
                        Service::EnterField(at) => body.pos = at,
                        _ => {}
                    }
                } else if c.status.health > 0. {
                    body.step(
                        &scene.world,
                        c,
                        inputs[i],
                        (scene.liquid_density, scene.viscosity),
                        &mut GroundAudio::default(),
                    );
                }
            }
            sync(first, second, 1, &self.bodies);
            let local = &self.bodies[0];
            live.tick(
                &scene.combat,
                &scene.world,
                local.pos,
                local.velocity,
                false,
                ms,
            )?;
        }
        Ok(())
    }
}

#[test]
#[ignore = "local installer"]
fn shared_human_match() {
    use crate::network::{ClientFields, Inbox, MoveQueue, Sample};
    let (inv, settings) =
        crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    for map in ["dangerouscrossing", "katabatic", "archipelago"] {
        let terrain = inv.terrain(map).unwrap();
        let mut mesh = inv.interiors(&terrain.instances).unwrap();
        inv.append_shapes(&mut mesh, &terrain.fixtures).unwrap();
        inv.append_generators(&mut mesh, &terrain, &settings)
            .unwrap();
        inv.append_stations(&mut mesh, &terrain, &settings).unwrap();
        for side in [CtfTeam::One, CtfTeam::Two] {
            let scene = Simulation::new(&terrain, &mesh, settings.clone());
            let mut game = HumanMatch::new(scene, side, "Visitor").unwrap();
            let before = game.positions();
            assert_ne!(before[0], before[1]);
            let mut queues = [MoveQueue::default(), MoveQueue::default()];
            let mut receivers = [Inbox::default(), Inbox::default()];
            for tick in 0..24 {
                let moves = std::array::from_fn(|i| {
                    let sample = Sample {
                        axes: if i == 0 { [1., 0., 0.] } else { [0., 1., 0.] },
                        ..Default::default()
                    };
                    let mut counters = [0; 6];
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
                for i in 0..2 {
                    let mut ack = [0; 5];
                    let effects = game.effects(i).unwrap();
                    let end = receivers[i].write_effects(&mut ack, i, effects).unwrap();
                    assert_eq!(queues[i].read_effects(&ack, i), Some((effects, end)));
                }
            }
            assert!(game.bodies[1].jetting && !game.bodies[0].jetting);
            for (pos, old) in game.positions().iter().zip(before) {
                assert!((pos[0] - old[0]).hypot(pos[1] - old[1]) > 0.1);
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
            assert_eq!(game.scene.combat.range.roster().next().unwrap().armour, 2);
            assert_eq!(game.scene.combat.player_profile, 0);
            assert!(game.scene.stations.occupied() && game.visitor.occupied());
            game.bodies[0].pos.2 += 10.;
            game.advance([idle; 2]).unwrap();
            assert!(!game.scene.stations.occupied() && game.visitor.occupied());
        }
    }
}
