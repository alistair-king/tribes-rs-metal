//! What the ground under the feet is made of, which decides how steps sound.
use crate::{
    first::{
        collision::{cross, dot, minus, Solids},
        ground::EDGE,
        materials, ray, world,
        world::World,
    },
    interior,
    matrix::{self, Vector},
    vm::Vm,
};
use std::{collections::HashMap, io, rc::Rc};

/// Steps look for the ground this far above and below the feet.
const REACH: f32 = 0.5;

/// Known kinds of ground, by the object.
#[derive(Default)]
pub(super) struct Floors(HashMap<u32, Rc<Floor>>);
enum Floor {
    /// The kind of each material of the land.
    Land(Vec<usize>),
    /// The surfaces of a building, each with its kind.
    Building(Vec<(Vec<Vector>, usize)>),
    /// The usual kind.
    Other,
}

fn read(vm: &mut Vm<World>, id: u32) -> io::Result<Floor> {
    let kinds = |vm: &mut Vm<World>, file: &str| materials::kinds(&vm.files.read(file)?);
    if vm.host.is_a(id, "SimTerrain") {
        let (_, ground) = world::ground(vm)?;
        return Ok(Floor::Land(kinds(vm, &ground.materials)?));
    }
    if !vm.host.is_a(id, "InteriorShape") {
        return Ok(Floor::Other);
    }
    let file = vm.host.text(id, "fileName").to_ascii_lowercase();
    let index = interior::first::index(&vm.files.read(&file)?)?;
    let kinds = kinds(vm, &index.materials)?;
    let surfaces = interior::first::surfaces(&vm.files.read(&index.form)?)?;
    let kind = |material: usize| kinds.get(material).copied().unwrap_or(0);
    let surfaces = surfaces.into_iter();
    Ok(Floor::Building(
        surfaces.map(|(form, m)| (form, kind(m))).collect(),
    ))
}
/// The kind of ground under a player. None in the air.
pub(super) fn under(vm: &mut Vm<World>, player: u32) -> Option<usize> {
    let feet = vm.host.place(player).position;
    let [from, to] = [REACH, -REACH].map(|z| matrix::add(feet, [0., 0., z]));
    let hit = ray::cast_to(&vm.host, from, to, player, &[])?;
    let known = vm.host.sounds.floors.0.get(&hit.object).cloned();
    let floor = known.unwrap_or_else(|| {
        // The game already said what is wrong with the file.
        let floor = Rc::new(read(vm, hit.object).unwrap_or(Floor::Other));
        let floors = &mut vm.host.sounds.floors.0;
        floors.insert(hit.object, floor.clone());
        floor
    });
    let at: Vector = std::array::from_fn(|i| from[i] + (to[i] - from[i]) * hit.part);
    Some(match &*floor {
        Floor::Land(kinds) => {
            let material = material(vm.host.solids.as_ref()?, at)?;
            kinds.get(material).copied().unwrap_or(0)
        }
        Floor::Building(surfaces) => {
            let place = vm.host.place(hit.object);
            closest(surfaces, place.inverse().point(at)).unwrap_or(0)
        }
        Floor::Other => 0,
    })
}
/// The number of the land's material at a place. The land repeats itself.
fn material(solids: &Solids, at: Vector) -> Option<usize> {
    let cell = |axis: usize| {
        let cell = (at[axis] - solids.corner[axis]) / solids.ground.square;
        (cell.floor() as i64).rem_euclid(EDGE as i64) as usize
    };
    let square = solids.ground.squares.get(cell(1) * EDGE + cell(0))?;
    Some(square.material.into())
}
/// The surface that a point is on.
fn closest(surfaces: &[(Vec<Vector>, usize)], at: Vector) -> Option<usize> {
    let far = |corners: &[Vector]| {
        let [a, b, c, ..] = corners else { return None };
        let normal = cross(minus(*b, *a), minus(*c, *a));
        let length = dot(normal, normal).sqrt();
        if length == 0. {
            return None;
        }
        let sides = corners.iter().zip(corners.iter().cycle().skip(1));
        let mut sides = sides.map(|(from, to)| {
            let side = cross(minus(*to, *from), minus(at, *from));
            dot(side, normal) / length
        });
        let is_over = sides.all(|side| side >= -0.01);
        is_over.then(|| (dot(minus(at, *a), normal) / length).abs())
    };
    let near = surfaces.iter().filter_map(|(corners, kind)| {
        let far = far(corners)?;
        (far < REACH).then_some((far, *kind))
    });
    let best = near.min_by(|(a, _), (b, _)| a.total_cmp(b));
    best.map(|(_, kind)| kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_is_on_the_closest_surface() {
        let square = |z: f32| {
            let corner = |x, y| [x, y, z];
            vec![
                corner(0., 0.),
                corner(4., 0.),
                corner(4., 4.),
                corner(0., 4.),
            ]
        };
        let surfaces = [(square(0.), 3), (square(0.3), 8)];
        assert_eq!(closest(&surfaces, [1., 1., 0.05]), Some(3));
        assert_eq!(closest(&surfaces, [1., 1., 0.29]), Some(8));
        assert_eq!(closest(&surfaces, [5., 1., 0.]), None);
    }
}
