//! Cosmetic StaticShapeDebris. One bounded group per destroyed generator.
//! No contacts feed back into gameplay or the weapon random stream.
use crate::{
    collision::{World, UP, V},
    settings::ShapeDebris,
};

struct Piece {
    pos: V,
    velocity: V,
    right: V,
    forward: V,
    spin: f32,
    contacts: u8,
}

struct Burst {
    source: u8,
    life: f32,
    parts: Vec<Piece>,
}

#[derive(Default)]
pub(crate) struct Fragments {
    bursts: Vec<Burst>,
    render: Vec<[f32; 12]>,
    seed: u32,
}

impl Fragments {
    pub fn explode(&mut self, c: &ShapeDebris, source: u8, center: V) {
        self.bursts.retain(|b| b.source != source);
        let mut random = || {
            self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (self.seed >> 8) as f32 / 16777216.
        };
        let mut parts = Vec::with_capacity(c.pieces.len());
        let phase = random();
        for i in 0..c.pieces.len() {
            // Spread azimuths around the casing with a small upward bias.
            let angle = phase + (i as f32 + random()) / c.pieces.len() as f32;
            let (s, t) = (angle * std::f32::consts::TAU).sin_cos();
            let z = random() * 1.3 - 0.35;
            let horizontal = V(t, s, 0.);
            let dir = horizontal * (1. - z * z).sqrt() + UP * z;
            let speed = c.speed + c.variance * (2. * random() - 1.);
            let spin = c.spin[0] + random() * (c.spin[1] - c.spin[0]);
            parts.push(Piece {
                pos: center,
                velocity: dir * speed,
                right: horizontal.cross(UP),
                forward: dir,
                spin,
                contacts: 0,
            });
        }
        self.bursts.push(Burst {
            source,
            life: c.life,
            parts,
        });
    }

    pub fn tick(&mut self, c: &ShapeDebris, world: &World, gravity: f32, dt: f32) {
        self.bursts.retain_mut(|b| {
            b.life -= dt;
            if b.life <= 0. {
                return false;
            }
            for (p, indices) in b.parts.iter_mut().zip(&c.pieces) {
                if p.contacts >= c.bounces {
                    continue;
                }
                let (s, t) = (p.spin * dt).sin_cos();
                let axis = p.forward * t + p.right.cross(p.forward) * s;
                p.forward = axis * (1. / axis.length());
                p.velocity.2 -= gravity * dt;
                let delta = p.velocity * dt;
                // Let pieces escape their own wreck. Test the rest of the scene.
                // Probe ahead so contact occurs at the rotating surface
                // instead of letting the centre sink to the floor first.
                let next = p.pos + delta;
                let probe = delta + p.velocity.limited(1.) * c.radius;
                if let Some((point, n, _)) = world.cast_except(p.pos, probe, b.source) {
                    let up = p.right.cross(p.forward);
                    let support = c.mesh.vertices[indices.clone()]
                        .iter()
                        .map(|v| -n.dot(p.right * v[0] + p.forward * v[1] + up * v[2]))
                        .fold(0., f32::max);
                    let gap = (next - point).dot(n) - support;
                    if gap > 0. {
                        p.pos = next;
                        continue;
                    }
                    p.contacts += 1;
                    p.pos = next + n * (0.002 - gap);
                    p.velocity = p.velocity.planar(n) * (1. - c.friction)
                        - n * (p.velocity.dot(n) * c.elasticity);
                    // Approximate radius-dependent spin loss on impact.
                    p.spin *= 1. - c.friction * (support / c.radius).min(1.);
                } else {
                    p.pos = p.pos + delta;
                }
            }
            true
        });
    }

    pub fn frame(&mut self) -> &[[f32; 12]] {
        self.render.clear();
        for b in &self.bursts {
            for p in &b.parts {
                let V(x, y, z) = p.pos;
                let V(a, b, c) = p.right;
                let V(d, e, f) = p.forward;
                self.render.push([x, y, z, 1., a, b, c, 0., d, e, f, 0.]);
            }
        }
        &self.render
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Mesh;

    #[test]
    fn pieces_settle_on_the_floor_then_expire_independently() {
        let mut world = World::empty();
        world.insert(V(-20., -20., 0.), V(20., -20., 0.), V(0., 20., 0.));
        let mut mesh = Mesh::default();
        for z in [-0.1, 0.1] {
            let mut v = [0.; 12];
            v[2] = z;
            mesh.vertices.push(v);
        }
        let config = ShapeDebris {
            mesh: mesh.into(),
            speed: 1.,
            variance: 0.,
            life: 3.,
            spin: [0., 0.],
            bounces: 2,
            elasticity: 0.2,
            friction: 0.5,
            radius: 0.4,
            pieces: std::iter::once(0..2).collect(),
        };
        let mut f = Fragments::default();
        f.explode(&config, 1, UP);
        f.explode(&config, 1, UP);
        assert_eq!(f.frame().len(), 1);
        let part = &mut f.bursts[0].parts[0];
        part.right = V(1., 0., 0.);
        part.forward = V(0., 1., 0.);
        part.velocity = UP * -1.;
        for _ in 0..125 {
            f.tick(&config, &world, 20., 0.008);
        }
        assert_eq!(f.bursts[0].parts[0].contacts, 2);
        let settled = f.frame()[0];
        assert!((settled[2] - 0.102).abs() < 0.001);
        f.explode(&config, 2, UP);
        for _ in 0..125 {
            f.tick(&config, &world, 20., 0.008);
        }
        assert_eq!(f.frame()[0], settled);
        for _ in 0..130 {
            f.tick(&config, &world, 20., 0.008);
        }
        assert_eq!(f.frame().len(), 1);
        assert_eq!(f.bursts[0].source, 2);
        for _ in 0..125 {
            f.tick(&config, &world, 20., 0.008);
        }
        assert!(f.frame().is_empty());
    }
}
