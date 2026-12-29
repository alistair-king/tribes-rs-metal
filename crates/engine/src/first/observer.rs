//! The camera of those who don't play: it flies, or it looks at something from
//! all sides. Follows the original program, see `docs/original-executable.md`.
use super::{
    functions::{number, truth},
    player::TICK,
    ray,
    space::Body,
    world::World,
};
use crate::{
    matrix::{self, Transform, Vector},
    vm::{Native, Vm},
};

/// Metres in a second, and the same with the jet.
const SPEED: f32 = 10.;
const FAST: f32 = 30.;
/// How far up and down it can look, in radians.
const MOST_UP: f32 = 1.396_2;

#[derive(Clone, Copy)]
pub(super) enum View {
    /// By itself.
    Free { moves: bool, turns: bool },
    /// Around the middle of an object, or around a place.
    Orbit {
        target: Option<u32>,
        middle: Vector,
        /// Metres. Less than nothing looks where the target looks, from
        /// behind, and nothing looks through its eyes.
        far: f32,
        limits: [f32; 2],
    },
}

impl Default for View {
    fn default() -> Self {
        Self::Free {
            moves: true,
            turns: true,
        }
    }
}

pub(super) const TABLE: &[(&str, usize, usize, Native<World>)] = &[
    ("setFlyMode", 3, 5, |vm, a| {
        let place = [&a[1], &a[2]].map(|text| matrix::numbers(text));
        let [moves, turns] = [3, 4].map(|i| a.get(i).is_some_and(|text| truth(text)));
        set(vm, &a[0], place, View::Free { moves, turns })
    }),
    // Whose damage the display would show, which has only the player's own.
    ("setDamageObject", 2, 2, |_, _| "true".into()),
    ("setOrbitObject", 5, 6, |vm, a| {
        let Some(target) = target(&vm.host, &a[1]) else {
            return "false".into();
        };
        let place = [vm.host.place(target).position, [0.; 3]];
        let view = View::Orbit {
            target: Some(target),
            middle: place[0],
            far: number(&a[2]),
            limits: [number(&a[3]), number(&a[4])],
        };
        set(vm, &a[0], place, view)
    }),
];
/// An object, or what a client owns.
fn target(world: &World, text: &str) -> Option<u32> {
    let owned = |text| world.server.client(text)?.owned;
    world.object(text).or_else(|| owned(text))
}
fn set(
    vm: &mut Vm<World>,
    client: &str,
    [position, rotation]: [Vector; 2],
    view: View,
) -> crate::vm::Value {
    let id = vm.host.server.client(client).map(|client| client.id);
    let client = id.and_then(|id| vm.host.server.client_mut(id));
    let Some((client, camera)) = client.and_then(|c| c.camera.map(|camera| (c, camera))) else {
        return "false".into();
    };
    client.view = view;
    if let Some(base) = vm.host.base_mut(camera) {
        (base.position, base.rotation) = (position, rotation);
    }
    "true".into()
}
/// Move all cameras that someone steers.
pub(super) fn tick(vm: &mut Vm<World>) {
    let clients = vm.host.server.clients.iter();
    let watching =
        clients.filter(|client| client.camera.is_some() && client.control == client.camera);
    let watching: Vec<_> = watching
        .map(|c| (c.id, c.camera.unwrap(), c.view))
        .collect();
    for (client, camera, mut view) in watching {
        let Some(base) = vm.host.base_mut(camera) else {
            continue;
        };
        let wish = base.wish;
        let speed = if wish.jet { FAST } else { SPEED } * TICK;
        let [up, _, left] = &mut base.rotation;
        if !matches!(view, View::Free { turns: false, .. }) {
            *left += wish.turn[0];
            *up = (*up + wish.turn[1]).clamp(-MOST_UP, MOST_UP);
        }
        let mut at = Transform {
            position: base.position,
            rotation: matrix::from_euler(base.rotation),
        };
        match &mut view {
            View::Free { moves, turns } if *moves && *turns => {
                at.position = at.point([wish.way[0] * speed, wish.way[1] * speed, 0.]);
            }
            View::Free { .. } => {}
            View::Orbit {
                target,
                middle,
                far,
                limits,
            } => {
                if *far > 0. {
                    *far = (*far - wish.way[1] * speed).max(limits[0]).min(limits[1]);
                }
                match *target {
                    Some(target) if vm.host.base(target).is_some() => {
                        at = around(&vm.host, target, at, *far);
                    }
                    Some(_) => {}
                    None => {
                        at.position = *middle;
                        at = ray::behind(&vm.host, at, *far, camera);
                    }
                }
            }
        }
        let is_led = matches!(view, View::Orbit { far, .. } if far <= 0.);
        let base = vm.host.base_mut(camera).unwrap();
        base.position = at.position;
        if is_led {
            base.rotation = super::vehicles::euler(at.rotation);
        }
        vm.host.server.client_mut(client).unwrap().view = view;
    }
}
fn around(world: &World, target: u32, at: Transform, far: f32) -> Transform {
    if far > 0. {
        let [low, high] = world.bounds(target);
        let middle = std::array::from_fn(|i| (low[i] + high[i]) * 0.5);
        let middle = Transform {
            position: middle,
            ..at
        };
        return ray::behind(world, middle, far, target);
    }
    let place = world.place(target);
    let body = world.base(target).and_then(|base| base.body.as_deref());
    let mut eye = body.map_or(place, |body| Body::eye(body, place, 0.));
    eye.position = eye.point([0., far, 0.]);
    eye
}
