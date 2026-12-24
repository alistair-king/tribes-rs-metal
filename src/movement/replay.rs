use super::{ChaseView, Exhaust, Simulation, V};
use crate::{
    network::recording::{Actor, FlagState, Recording},
    shape::armour::{Motion, Playback},
    TargetFrame,
};

impl Simulation {
    /// Pose remote bodies and their attachments at the same interpolated time.
    pub fn replay_bodies(
        &self,
        recording: &Recording,
        tick: f32,
        actors: &[Actor],
        targets: &mut TargetFrame,
        joints: &mut [[f32; 8]; 120],
    ) {
        let Some(rigs) = &self.combat.range.rigs else {
            return;
        };
        let flags = [0, 1].map(|team| recording.flags.at(team, tick as usize));
        let mounts = self.ctf.as_ref().zip(recording.flag_start);
        if let Some((_, start)) = mounts {
            for (i, state) in flags.iter().enumerate() {
                // Explicitly restore the home pose when seeking before a pickup.
                if let Some(key) = recording.dropped_flag(i, tick) {
                    joints[start + i] = key;
                    continue;
                }
                joints[start + i] = [
                    0.,
                    0.,
                    0.,
                    1.,
                    0.,
                    0.,
                    0.,
                    if *state == FlagState::Home { 1. } else { -1. },
                ];
            }
        }
        for (i, a) in actors.iter().enumerate() {
            targets.repairs[i] = [0.; 8];
            targets.poses[i] = a.death;
            targets.jets[i] = Default::default();
            if a.death.count != 0 {
                continue;
            }
            let class = a.armour as usize;
            let rig = &rigs[class];
            let [x, y, z, yaw, travel, _] = a.motion;
            let (s, c) = yaw.sin_cos();
            let [vx, vy, vz] = a.velocity;
            let pose = &mut targets.poses[i];
            if a.jet_seconds >= 0. {
                *pose = rig.player_pose(
                    Playback {
                        motion: Motion::Jet,
                        seconds: a.jet_seconds,
                        ..Default::default()
                    },
                    0.,
                    0.,
                );
                if let Some(jets) = &self.combat.settings.jets {
                    targets.jets[i] = Exhaust {
                        feet: V(x, y, z),
                        velocity: V(vx, vy, vz),
                        facing: [c, -s],
                        jet_time: a.jet_seconds,
                        jet_release: 0.,
                    }
                    .draw(&jets[class], rig, pose);
                }
            }
            if a.slot == 4 {
                let moving = travel >= 0.;
                if pose.count == 0 {
                    rig.sample(
                        if moving {
                            travel
                        } else {
                            tick * crate::network::MOVE_MS as f32 / 1000.
                        },
                        [0., if moving { 1. } else { 0. }],
                        0.,
                        [a.pitch, 0., 1.],
                        pose,
                    );
                }
                if let Some(end) = recording.weapon.repair_endpoint(tick as usize, a.repair_id) {
                    let [tx, ty, tz] = rig.player_tip(pose, 4);
                    let start = V(x + c * tx + s * ty, y - s * tx + c * ty, z + tz);
                    targets.repairs[i] = [
                        start.0,
                        start.1,
                        start.2,
                        1.,
                        end.0,
                        end.1,
                        end.2,
                        (end - start).length(),
                    ];
                }
            }
            let Some((ctf, start)) = mounts else { continue };
            for team in 0..2 {
                if a.flags & (1 << team) == 0 {
                    continue;
                }
                if pose.count == 0 {
                    let moving = travel >= 0.;
                    rig.sample(
                        if moving {
                            travel
                        } else {
                            tick * crate::network::MOVE_MS as f32 / 1000.
                        },
                        [0., if moving { 1. } else { 0. }],
                        0.,
                        [0.; 3],
                        pose,
                    );
                }
                let mut view = ChaseView {
                    pose: *pose,
                    ..Default::default()
                };
                view.body[..3].copy_from_slice(&[x, y, z]);
                view.body[9..11].copy_from_slice(&[c, -s]);
                if let Some(transform) = ctf
                    .flag_mount(team)
                    .and_then(|mount| mount.pose(rig, &view))
                {
                    joints[start + team] = transform;
                }
            }
        }
    }
}
