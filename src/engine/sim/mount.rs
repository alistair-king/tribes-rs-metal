//! Objects that sit on others, such as a pilot in a vehicle or a turret on it.
use super::{
    methods::{add_rows, this, Row},
    Sim,
};
use crate::engine::{
    matrix,
    vm::{number::to_int, Objects, Vm},
};

const MOST_NODES: i32 = 32;

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}

impl Sim {
    /// What an object sits on and at which node.
    pub(super) fn mount(&self, id: u32) -> Option<(u32, u32)> {
        self.shapes.get(&id)?.mount
    }
    fn riders(&self, id: u32) -> &[u32] {
        self.shapes.get(&id).map_or(&[], |shape| &shape.riders)
    }
}

impl Vm<Sim> {
    pub(super) fn mount_object(&mut self, id: u32, rider: u32, node: u32) {
        self.unmount(rider);
        if self.host.get(id).is_none() || self.host.get(rider).is_none() {
            return;
        }
        self.host.shape(rider).mount = Some((id, node));
        // The newest is first.
        self.host.shape(id).riders.insert(0, rider);
        self.follow(rider);
        let args = [id.to_string().into(), node.to_string().into()];
        self.notify_data(rider, "onMount", &args);
    }
    pub(super) fn unmount(&mut self, rider: u32) {
        let Some((id, node)) = self.host.mount(rider) else {
            return;
        };
        self.host.shape(rider).mount = None;
        self.host.shape(id).riders.retain(|r| *r != rider);
        let args = [id.to_string().into(), node.to_string().into()];
        self.notify_data(rider, "onUnmount", &args);
    }
    /// Before an object goes, everything lets go of it.
    pub(super) fn release(&mut self, id: u32) {
        self.unmount(id);
        for rider in self.host.riders(id).to_vec() {
            self.unmount(rider);
        }
    }
    /// Go where the mount goes.
    pub(super) fn follow(&mut self, rider: u32) {
        if let Some((id, node)) = self.host.mount(rider) {
            let mut place = self.slot(id, node);
            if self.host.is_a(rider, "Player") {
                // A passenger can turn on the seat.
                let turn = matrix::rotation([0., 0., 1.], self.host.shape(rider).yaw);
                place.rotation = matrix::multiply(place.rotation, turn);
            }
            self.host.set_transform(rider, place);
        }
    }
}

const CALLS: &[Row] = &[
    ("ShapeBase", "mountObject", |vm, a| {
        let Some(rider) = vm
            .host
            .find(&a[1])
            .filter(|r| vm.host.is_a(*r, "ShapeBase"))
        else {
            return false.into();
        };
        let node = to_int(&a[2]);
        if (0..MOST_NODES).contains(&(node as i32)) && rider != this(a) {
            vm.mount_object(this(a), rider, node);
        }
        true.into()
    }),
    ("ShapeBase", "unmountObject", |vm, a| {
        let rider = vm.host.find(&a[1]);
        if let Some(rider) = rider {
            if vm.host.mount(rider).is_some_and(|(id, _)| id == this(a)) {
                vm.unmount(rider);
            }
        }
        rider.is_some().into()
    }),
    ("ShapeBase", "unmount", |vm, a| {
        vm.unmount(this(a));
        ().into()
    }),
    ("ShapeBase", "isMounted", |vm, a| {
        vm.host.mount(this(a)).is_some().into()
    }),
    ("ShapeBase", "getObjectMount", |vm, a| {
        vm.host.mount(this(a)).map_or(0, |(id, _)| id).into()
    }),
    ("ShapeBase", "getMountedObjectCount", |vm, a| {
        (vm.host.riders(this(a)).len() as u32).into()
    }),
    ("ShapeBase", "getMountedObject", |vm, a| {
        let riders = vm.host.riders(this(a));
        let rider = riders.get(to_int(&a[1]) as usize);
        rider.copied().unwrap_or(0).into()
    }),
    ("ShapeBase", "getMountedObjectNode", |vm, a| {
        let rider = vm.host.riders(this(a)).get(to_int(&a[1]) as usize);
        let node = rider.and_then(|rider| vm.host.mount(*rider));
        node.map_or(-1, |(_, node)| node as i32).into()
    }),
    ("ShapeBase", "getMountNodeObject", |vm, a| {
        let wanted = to_int(&a[1]);
        let mut riders = vm.host.riders(this(a)).iter();
        let at = |r: &&u32| vm.host.mount(**r).is_some_and(|(_, node)| node == wanted);
        riders.find(at).copied().unwrap_or(0).into()
    }),
];
