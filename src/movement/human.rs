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
    bodies: [Body; 2],
    yaw: [f32; 2],
    jump: [bool; 2],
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
        Ok(Self {
            scene,
            other,
            bodies,
            yaw: [first, second],
            jump: [false; 2],
        })
    }
    pub fn positions(&self) -> [[f32; 3]; 2] {
        self.bodies.each_ref().map(|b| [b.pos.0, b.pos.1, b.pos.2])
    }
    pub fn captures(&self) -> [u32; 2] {
        self.scene.ctf.as_ref().unwrap().human_caps()
    }
    /// Advance one input interval with four existing solver substeps.
    pub fn advance(&mut self, moves: [Move; 2]) -> Result<(), String> {
        let inputs = std::array::from_fn::<_, 2, _>(|i| {
            let s = moves[i].expand();
            self.yaw[i] += s.rotation[0];
            let jump = s.triggers[2];
            self.bodies[i].pending_jump = jump && !self.jump[i];
            self.jump[i] = jump;
            Input {
                yaw: self.yaw[i],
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
        for _ in 0..MOVE_MS / ms {
            for (i, c) in [&mut scene.combat, &mut self.other].into_iter().enumerate() {
                self.bodies[i].step(
                    &scene.world,
                    c,
                    inputs[i],
                    (scene.liquid_density, scene.viscosity),
                    &mut GroundAudio::default(),
                );
            }
            let peer = &self.bodies[1];
            scene
                .combat
                .range
                .human_pose(peer.pos, peer.velocity, self.yaw[1], peer.jetting);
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
                    receivers[i].write_ack(&mut ack, i).unwrap();
                    queues[i].read_ack(&ack, i).unwrap();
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
        }
    }
}
