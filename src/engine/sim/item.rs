//! Things that lie around: weapons, packs and flags. They fall, bounce and come
//! to rest by the rules of the original's `Item`.
use super::{
    methods::{add_rows, this, Row},
    space::{center, Bounds},
    Sim,
};
use crate::{
    collision::V,
    engine::{
        matrix::{self, Transform, Vector},
        vm::{Objects, Vm},
    },
};

/// The original moves items by this many seconds in a tick of 32 ms.
const STEP: f32 = 1. / 32.;
/// Slower than this, an item on the ground stops.
const REST_SPEED: f32 = 0.15;
/// Ticks until a resting item checks whether something still holds it.
const REST_TICKS: u32 = 64;
/// Ticks during which a thrown item ignores whoever threw it.
const IGNORE_TICKS: u32 = 15;
const MAX_BOUNCES: usize = 3;

pub(super) struct Item {
    pub resting: bool,
    rested: u32,
    ignored: Option<(u32, u32)>,
    /// Where a sticky item hit something, and the normal there.
    stuck: Option<(Vector, Vector)>,
}
impl Default for Item {
    fn default() -> Self {
        Self {
            resting: true,
            rested: 0,
            ignored: None,
            stuck: None,
        }
    }
}
impl Item {
    pub fn ignores(&self, id: u32) -> bool {
        self.ignored.is_some_and(|(other, _)| other == id)
    }
    /// Something moved it.
    pub fn wake(&mut self) {
        (self.resting, self.rested) = (false, 0);
    }
}

struct Hit {
    part: f32,
    normal: V,
    object: Option<u32>,
}

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}

impl Vm<Sim> {
    pub(super) fn tick_item(&mut self, id: u32) {
        let fixed = self.host.is_on(id, "static") || self.host.is_hidden(id);
        let Some(data) = self.host.reference(id, "dataBlock") else {
            return;
        };
        let sticky = self.host.is_on(data, "sticky");
        let item = &mut self.host.shape(id).item;
        item.ignored = item
            .ignored
            .and_then(|(other, left)| (left > 1).then(|| (other, left - 1)));
        if item.resting && !fixed && !sticky {
            item.rested += 1;
            if item.rested > REST_TICKS {
                item.wake();
            }
        }
        if fixed || item.resting {
            return;
        }

        let n = |name| self.host.number(data, name);
        let gravity = self.host.space.gravity * n("gravityMod") * STEP;
        let (limit, friction, bounce) = (n("maxVelocity"), n("friction"), 1. + n("elasticity"));
        let (drag, density) = (n("drag"), n("density").max(0.01));
        let around = self.world_box(id);
        let liquid = self.host.liquid(
            [center(around)[0], center(around)[1], around[0][2]],
            around[1][2] - around[0][2],
        );
        let mut velocity = self.host.shape(id).body.velocity;
        velocity.2 += gravity;
        let speed = velocity.length();
        if limit > 0. && speed > limit * 1.05 {
            velocity = velocity - velocity * ((1. - limit / speed) * 0.1);
        }
        if let Some(liquid) = &liquid {
            let medium = liquid.medium;
            velocity.2 -= gravity * medium.coverage * medium.density / density;
            velocity = velocity - velocity * (drag * medium.viscosity * medium.coverage * STEP);
        }

        let statics = self.types(&["Static"]);
        let world = self.types(&["Terrain", "Interior"]);
        let place = self.host.transform(id);
        let mut moved = V::default();
        let (mut left, mut touched) = (STEP, Vec::new());
        let (mut hit_fixed, mut hit_loose, mut stuck) = (false, false, false);
        for bounces in 0.. {
            if bounces == MAX_BOUNCES {
                velocity = V::default();
                break;
            }
            let delta = velocity * left;
            let Some(hit) = self.sweep_item(id, around, moved, delta) else {
                moved = moved + delta;
                break;
            };
            moved = moved + delta * hit.part;
            left -= left * hit.part;
            let object = hit.object.or(self.host.terrain());
            let kind = object.map_or(0, |other| self.host.type_mask(other));
            if sticky && kind & world != 0 {
                let V(x, y, z) = moved;
                let at = matrix::add(place.position, [x, y, z]);
                let item = &mut self.host.shape(id).item;
                item.stuck = Some((at, [hit.normal.0, hit.normal.1, hit.normal.2]));
                velocity = V::default();
                (item.resting, item.rested, stuck) = (true, 0, true);
                break;
            }
            let into = -velocity.dot(hit.normal);
            let mut slide = velocity + hit.normal * into;
            let grip = into * friction;
            if grip < slide.length() {
                slide = slide * (grip / slide.length());
            }
            velocity = velocity + hit.normal * (into * bounce + 0.002) - slide;
            (hit_fixed, hit_loose) = (true, hit_loose || kind & statics == 0);
            touched.extend(
                hit.object
                    .filter(|other| self.host.is_a(*other, "ShapeBase")),
            );
        }

        let shape = self.host.shape(id);
        if hit_fixed && !hit_loose && velocity.length() < REST_SPEED {
            velocity = V::default();
            (shape.item.resting, shape.item.rested) = (true, 0);
        }
        shape.body.velocity = velocity;
        let V(x, y, z) = moved;
        self.host
            .set_position(id, matrix::add(place.position, [x, y, z]));
        for other in touched {
            self.contact(id, other);
        }
        if stuck && self.host.get(id).is_some() {
            self.notify_data(id, "onStickyCollision", &[]);
        }
        if self.host.get(id).is_some() {
            self.wet(id, liquid);
        }
    }
    /// The first thing in an item's way.
    fn sweep_item(&mut self, id: u32, around: Bounds, moved: V, delta: V) -> Option<Hit> {
        let solid = self.types(&["Terrain", "Interior", "StaticShape", "StaticTS"]);
        let loose = self.types(&["Player", "Vehicle"]);
        let corner = |[x, y, z]: Vector| V(x, y, z);
        let half = (corner(around[1]) - corner(around[0])) * 0.5;
        let middle = corner(center(around)) + moved;
        let found = self.with_world(|_, world| world.sweep(middle, half, delta, solid));
        let mut best = found.map(|(part, normal, object)| Hit {
            part,
            normal,
            object,
        });
        for other in self.host.boxed(loose) {
            if other == id || self.host.shape(id).item.ignores(other) {
                continue;
            }
            // A box that moves towards a box is a point that moves towards a
            // larger box.
            let [low, high] = self.world_box(other);
            let grown = [
                [low[0] - half.0, low[1] - half.1, low[2] - half.2],
                [high[0] + half.0, high[1] + half.1, high[2] + half.2],
            ];
            let from = [middle.0, middle.1, middle.2];
            let hit = super::space::enter(grown, from, [delta.0, delta.1, delta.2]);
            let Some((part, normal)) = hit else { continue };
            if best.as_ref().is_none_or(|b| part < b.part) {
                best = Some(Hit {
                    part,
                    normal: corner(normal),
                    object: Some(other),
                });
            }
        }
        best
    }
}

impl Sim {
    /// A script put an item somewhere. Items stand upright and fall again.
    pub(super) fn settle_item(&mut self, id: u32) {
        let place = self.transform(id);
        let [x, y, _] = super::space::forward(place.rotation);
        let turn = if self.is_on(id, "rotate") {
            0.
        } else {
            x.atan2(y)
        };
        let rotation = matrix::rotation([0., 0., 1.], turn);
        self.set_transform(id, Transform { rotation, ..place });
        if !self.is_on(id, "static") {
            self.shape(id).item.wake();
        }
    }
}

const CALLS: &[Row] = &[
    ("Item", "isStatic", |vm, a| {
        vm.host.is_on(this(a), "static").into()
    }),
    ("Item", "isRotating", |vm, a| {
        vm.host.is_on(this(a), "rotate").into()
    }),
    ("Item", "setCollisionTimeout", |vm, a| {
        let other = vm.host.find(&a[1]);
        if let Some(other) = other {
            vm.host.shape(this(a)).item.ignored = Some((other, IGNORE_TICKS));
        }
        other.is_some().into()
    }),
    ("Item", "getLastStickyPos", |vm, a| {
        let stuck = vm.host.shape(this(a)).item.stuck.unwrap_or_default();
        matrix::print(&stuck.0).into()
    }),
    ("Item", "getLastStickyNormal", |vm, a| {
        let stuck = vm.host.shape(this(a)).item.stuck.unwrap_or_default();
        matrix::print(&stuck.1).into()
    }),
];
