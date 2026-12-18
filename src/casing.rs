//! Cosmetic shell ejection. Only static world contacts affect these paths.
use crate::{
    collision::{World, UP, V},
    settings::Casing,
};
const LIMIT: usize = 288; // enough for three seconds from all thirteen shooters
const X: V = V(1., 0., 0.);
fn unit(v: V, fallback: V) -> V {
    let n = v.length();
    if n > 1e-5 {
        v * (1. / n)
    } else {
        fallback
    }
}

struct Shell {
    pos: V,
    velocity: V,
    right: V,
    axis: V,
    spin: f32,
    life: f32,
    contacts: u8,
    settled: bool,
}

#[derive(Default)]
pub(crate) struct Casings {
    shells: Vec<Shell>,
    render: Vec<[f32; 12]>,
    seed: u32,
}
impl Casings {
    fn random(&mut self) -> f32 {
        self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.seed >> 8) as f32 / 16777216.
    }

    pub fn eject(&mut self, c: &Casing, origin: V, aim: V, velocity: V, first_person: bool) {
        if !c.enabled {
            return;
        }
        let right = unit(aim.cross(UP), X);
        let up = right.cross(aim);
        let frame = |V(x, y, z): V| right * x + aim * y + up * z;
        let [x, y, z] = c.offset;
        let offset = if first_person {
            // Match launcherRotate and the resting chaingun pose. The player
            // callback starts shots at the eye, target callbacks at the muzzle.
            let [a, b, d] = c.muzzle;
            let (s, t) = 0.16_f32.sin_cos();
            let (u, v) = 0.09_f32.sin_cos();
            let forward = t * (y + b) - s * (z + d);
            V(
                0.23 + v * (x + a) + u * forward,
                0.94 + v * forward - u * (x + a),
                -0.355 + s * (y + b) + t * (z + d),
            )
        } else {
            V(x, y, z)
        };
        let [x, y, z] = c.direction;
        let dir = unit(frame(V(x, y, z)), right);
        let side = unit(dir.cross(UP), X);
        let (s, t) = (self.random() * std::f32::consts::TAU).sin_cos();
        let (sin, cos) = (self.random() * c.variance).sin_cos();
        let dir = dir * cos + (side * t + dir.cross(side) * s) * sin;
        let spin = c.spin[0] + (c.spin[1] - c.spin[0]) * self.random();
        if self.shells.len() == LIMIT {
            self.shells.remove(0);
        }
        self.shells.push(Shell {
            pos: origin + frame(offset),
            velocity: velocity + dir * c.speed,
            right,
            axis: aim,
            spin,
            life: c.life,
            contacts: 0,
            settled: false,
        });
    }
    pub fn tick(&mut self, c: &Casing, world: &World, gravity: f32, dt: f32) {
        self.shells.retain_mut(|shell| {
            shell.life -= dt;
            if shell.life <= 0. {
                return false;
            }
            if shell.settled {
                return true;
            }
            let (s, t) = (shell.spin * dt).sin_cos();
            shell.axis = unit(shell.axis * t + shell.right.cross(shell.axis) * s, UP);
            shell.velocity.2 -= gravity * dt;
            let delta = shell.velocity * dt;
            if let Some((point, n)) = world.cast_normal(shell.pos, delta) {
                shell.pos = point + n * c.radius;
                shell.contacts += 1;
                if shell.contacts >= c.bounces {
                    if !c.settle {
                        return false;
                    }
                    shell.settled = true;
                    if c.snap {
                        let fallback = unit(n.cross(UP), X);
                        shell.axis = unit(shell.axis.planar(n), fallback);
                        shell.right = shell.axis.cross(n);
                    }
                } else {
                    shell.velocity = shell.velocity.planar(n) * (1. - c.friction)
                        - n * (shell.velocity.dot(n) * c.elasticity);
                }
            } else {
                shell.pos = shell.pos + delta;
            }
            true
        });
    }

    pub fn frame(&mut self, c: &Casing) -> &[[f32; 12]] {
        self.render.clear();
        for shell in &self.shells {
            let V(x, y, z) = shell.pos;
            let V(rx, ry, rz) = shell.right;
            let V(ax, ay, az) = shell.axis;
            let opacity = if c.fade {
                (shell.life / (c.life * 0.25)).min(1.)
            } else {
                1.
            };
            self.render
                .push([x, y, z, opacity, rx, ry, rz, 0., ax, ay, az, 0.]);
        }
        &self.render
    }
}
