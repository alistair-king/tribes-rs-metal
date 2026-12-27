//! Shadows of what moves. As in the original they do not follow the sun but
//! always fall the same way, and only on the ground and on buildings.
use super::*;
use crate::{
    collision::{prism::Corners, V},
    engine::{
        draw::{Picture, SHADES},
        sim::space::{array, center, v},
        vm::number::to_float,
    },
};

/// Where the light goes.
const WAY: Vector = [0.577_35, 0.577_35, -0.577_35];
/// How far a shadow reaches, in radii of what casts it.
const REACH: f32 = 10.;
const DARKNESS: f32 = 180. / 255.;
/// Room around the outline in its part of the picture.
const ROOM: f32 = 1.1;
/// Smaller shadows than this are left out, in pixels.
const LEAST: f32 = 4.;
/// An outline has about this many pixels from its middle to its edge.
const DETAIL: f32 = 64.;
/// Pixels of a round shadow.
const ROUND: u32 = 32;
/// Marks on a surface are drawn this much nearer to the eye, so that the
/// surface does not hide them. They stay at the same place on the screen.
const NEARER: f32 = 0.006;

pub(super) fn above_surface(at: Vector, eye: Vector) -> Vector {
    std::array::from_fn(|i| at[i] + (eye[i] - at[i]) * NEARER)
}
fn dot(a: Vector, b: Vector) -> f32 {
    (0..3).map(|i| a[i] * b[i]).sum()
}
fn along(at: Vector, way: Vector, far: f32) -> Vector {
    std::array::from_fn(|i| at[i] + way[i] * far)
}
/// The least level of detail for any shadow, and for one with an outline. The
/// original has these numbers in its classes, not in scripts.
fn levels(vm: &Vm<Sim>, id: u32) -> Option<[f32; 2]> {
    if vm.host.is_a(id, "Vehicle") {
        Some([0.2, 0.7])
    } else if vm.host.is_a(id, "Player") || vm.host.is_a(id, "Item") {
        Some([0.01, 0.4])
    } else {
        None
    }
}

struct Caster {
    id: u32,
    middle: Vector,
    radius: f32,
    /// How far away the surface is.
    far: f32,
    outlined: bool,
    size: f32,
}

impl Scene {
    pub(super) fn shadows(&mut self, vm: &mut Vm<Sim>, sight: &Sight) {
        let level = vm.global("pref::Shadows");
        let level = match &*level {
            "" => 1.,
            level => to_float(level) as f32,
        };
        let surfaces = vm.types(&["Terrain", "Interior"]);
        let mut casters = Vec::new();
        for id in vm.host.space.placed.clone() {
            let Some([least, outlined]) = levels(vm, id) else {
                continue;
            };
            let shape = vm.host.shape(id);
            if shape.mount.is_some() || shape.cloaked || shape.opacity() < 0.99 {
                continue;
            }
            let Some(place) = self.shown.get(&id).copied().filter(|_| level >= least) else {
                continue;
            };
            let bounds = vm.world_box(id);
            let radius = (v(bounds[1]) - v(bounds[0])).length() / 2.;
            let now = vm.host.position(id);
            let middle = center(bounds);
            let middle = std::array::from_fn(|i| middle[i] + place.position[i] - now[i]);
            // Wherever it falls, it would be out of view.
            if sight.see(middle, radius * (REACH + 2.)).is_none() {
                continue;
            }
            let end = along(middle, WAY, radius * REACH);
            let Some(hit) = vm.cast(middle, end, surfaces, &[]) else {
                continue;
            };
            let Some(ahead) = sight.see(hit.point, radius * 2.) else {
                continue;
            };
            let size = radius * sight.pixels / ahead;
            if size >= LEAST {
                casters.push(Caster {
                    id,
                    middle,
                    radius,
                    far: (v(hit.point) - v(middle)).length(),
                    outlined: level >= outlined,
                    size,
                });
            }
        }
        casters.sort_by(|a, b| b.size.total_cmp(&a.size));
        for caster in casters {
            self.shadow(vm, &caster, surfaces, sight);
        }
    }

    fn shadow(&mut self, vm: &mut Vm<Sim>, caster: &Caster, surfaces: u32, sight: &Sight) {
        let side = unit(cross(WAY, [0., 0., 1.]));
        let up = cross(side, WAY);
        let half = caster.radius * ROOM;
        let picture = if caster.outlined {
            let row = |axis: Vector| {
                let axis = axis.map(|n| n / half);
                [axis[0], axis[1], axis[2], -dot(axis, caster.middle)]
            };
            let rows = [row(side), row(up), [0., 0., 0., 0.5], [0., 0., 0., 1.]];
            let camera = std::array::from_fn(|column| rows.map(|row| row[column]));
            let outline = self.outline(vm, caster);
            let part = self.feed.shades.add(camera, outline);
            part.map(|part| (SHADES, part))
        } else {
            Some((self.round_shadow(), [0., 0., 1., 1.]))
        };
        let Some((texture, [left, top, right, bottom])) = picture else {
            return;
        };

        let reach = caster.radius * REACH;
        let deep = (caster.far + 2. * caster.radius).min(reach);
        let ends = [caster.middle, along(caster.middle, WAY, deep)];
        let edge = |pick: fn(f32, f32) -> f32, more: f32| {
            v(std::array::from_fn(|i| {
                pick(ends[0][i], ends[1][i]) + more * half
            }))
        };
        let (low, high) = (edge(f32::min, -1.), edge(f32::max, 1.));
        let faces = vm.with_world(|_, world| world.faces(low, high));
        let lit = faces
            .iter()
            .filter(|face| face.mask & surfaces != 0 && dot(array(face.normal), WAY) < -0.05);
        let mut vertices = Vec::new();
        for face in lit {
            // How far to the side, up and along the light, from the middle.
            let own = |p: V| {
                let p = along(array(p), caster.middle, -1.);
                [dot(p, side) / half, dot(p, up) / half, dot(p, WAY) / deep]
            };
            let corner = |[x, y, z]: Vector| {
                let at = along(caster.middle, side, x * half);
                let at = along(along(at, up, y * half), WAY, z * deep);
                let left_over = 1. - z * deep / reach;
                Vertex {
                    position: above_surface(at, sight.eye.position),
                    uv: [
                        left + (right - left) * (x + 1.) / 2.,
                        top + (bottom - top) * (1. - y) / 2.,
                    ],
                    color: [(left_over.clamp(0., 1.) * 255.) as u8; 4],
                    ..Vertex::default()
                }
            };
            let Corners::Three(corners) = face.corners else {
                continue;
            };
            let part = inside(corners.map(own));
            for i in 1..part.len().saturating_sub(1) {
                vertices.extend([part[0], part[i], part[i + 1]].map(corner));
            }
        }
        let draw = Draw {
            texture,
            mode: mode::CLAMPED | mode::TWO_SIDED | mode::FADES,
            blend: Blend::Subtractive,
            color: [DARKNESS; 4],
            ..Draw::default()
        };
        if !vertices.is_empty() {
            self.feed.draw_now(&vertices, draw);
        }
    }
    /// All solid parts of a shape and of those that ride on it, in white.
    fn outline(&mut self, vm: &mut Vm<Sim>, caster: &Caster) -> Vec<Draw> {
        // From a little way off, so that nothing is left out.
        let away = caster.radius * REACH;
        let [x, y, z] = caster.middle;
        let sight = Sight {
            eye: Transform {
                position: [x, y - away, z],
                rotation: matrix::IDENTITY,
            },
            reach: [1000.; 2],
            pixels: DETAIL * REACH,
            far: FAR,
        };
        let first = self.feed.draws.len();
        let mut all = vec![caster.id];
        all.extend(vm.host.shape(caster.id).riders.iter().copied());
        for id in all {
            if let Some(place) = self.shown.get(&id).copied() {
                self.shape(vm, id, place, &sight, false);
            }
        }
        let parts = self.feed.draws.split_off(first).into_iter();
        let solid = parts.filter(|draw| draw.blend == Blend::Opaque);
        let white = solid.map(|draw| Draw {
            texture: 0,
            light: 0,
            mode: mode::TWO_SIDED | mode::NO_DEPTH,
            color: [1.; 4],
            ..draw
        });
        white.collect()
    }
    fn round_shadow(&mut self) -> u32 {
        let feed = &mut self.feed;
        *self.round_shadow.get_or_insert_with(|| {
            let half = ROUND as f32 / 2.;
            let dark = |i: u32| {
                let [x, y] = [i % ROUND, i / ROUND].map(|n| (n as f32 + 0.5 - half) / half);
                ((1. - x * x - y * y).max(0.) * 255.) as u8
            };
            feed.add_picture(Picture {
                width: ROUND,
                height: ROUND,
                pixels: (0..ROUND * ROUND).flat_map(|i| [dark(i); 4]).collect(),
            })
        })
    }
}

/// The part of a triangle between -1 and 1 to the side and up, and between 0
/// and 1 along the light.
fn inside(corners: [Vector; 3]) -> Vec<Vector> {
    let mut part = corners.to_vec();
    for (axis, sign, most) in [
        (0, 1., 1.),
        (0, -1., 1.),
        (1, 1., 1.),
        (1, -1., 1.),
        (2, 1., 1.),
        (2, -1., 0.),
    ] {
        let room = |p: &Vector| most - p[axis] * sign;
        let mut kept = Vec::with_capacity(part.len() + 1);
        for (i, a) in part.iter().enumerate() {
            let b = &part[(i + 1) % part.len()];
            let (from, to) = (room(a), room(b));
            if from >= 0. {
                kept.push(*a);
            }
            if (from < 0.) != (to < 0.) {
                let share = from / (from - to);
                kept.push(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * share));
            }
        }
        part = kept;
    }
    part
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_triangle_is_cut_to_the_box() {
        let wide = inside([[-9., -9., 0.5], [9., -9., 0.5], [0., 9., 0.5]]);
        assert!(wide.len() >= 4, "{wide:?}");
        for [x, y, z] in &wide {
            assert!(x.abs() <= 1.001 && y.abs() <= 1.001 && *z == 0.5);
        }
        let whole = [[0., 0., 0.2], [0.5, 0., 0.2], [0., 0.5, 0.2]];
        assert_eq!(inside(whole), whole);
        // Behind the light, or beside it.
        assert!(inside(whole.map(|[x, y, _]| [x, y, -0.1])).is_empty());
        assert!(inside(whole.map(|[x, y, z]| [x + 2., y, z])).is_empty());
    }
}
