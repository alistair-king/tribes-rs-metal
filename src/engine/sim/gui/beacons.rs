//! Marks over the beacons and target lasers of the player's own side. Where a
//! weapon has to point to hit one, there is a second mark.
use super::{
    super::{lock, projectile::GRAVITY, Sim},
    look::Color,
    paint::{Area, Painter},
};
use crate::engine::{
    matrix::Vector,
    vm::{number::to_float, Vm},
};
use std::f32::consts::TAU;

/// The start of the names of the fields with colours, by kind of beacon.
const COLORS: [&str; 3] = ["enemy", "friend", "vehicle"];
const FRIEND: usize = 1;
/// Marks are this far from the eye, in metres.
const FAR: f32 = 100.;
/// Nobody needs to know more distances than this.
const MOST: f32 = 999.9;

/// Where to point so that a shot from here gets there.
fn aim(vm: &Vm<Sim>, shot: u32, from: Vector, to: Vector) -> Option<Vector> {
    let n = |name| vm.host.number(shot, name);
    let way: Vector = std::array::from_fn(|i| to[i] - from[i]);
    let flat = way[0].hypot(way[1]);
    let far = flat.hypot(way[2]);
    if far < 0.1 {
        return None;
    }
    if vm.host.is_a(shot, "GrenadeProjectileData") {
        let slope = slope(
            [flat, way[2]],
            n("muzzleVelocity"),
            -GRAVITY * n("gravityMod"),
        )?;
        let [x, y] = [way[0], way[1]].map(|n| n / flat.max(1e-3));
        let long = slope.hypot(1.);
        return Some([x / long, y / long, slope / long]);
    }
    let reach = n("dryVelocity") * n("lifetimeMS") / 1000.;
    let straight = vm.host.is_a(shot, "LinearProjectileData");
    (straight && far <= reach).then(|| way.map(|n| n / far))
}
/// How steep the flatter of the two ways to throw something is.
fn slope([flat, up]: [f32; 2], speed: f32, fall: f32) -> Option<f32> {
    if fall <= 0. {
        return Some(up / flat.max(1e-3));
    }
    let square = speed * speed;
    let root = square * square - fall * (fall * flat * flat + 2. * up * square);
    (root >= 0.).then(|| (square - root.sqrt()) / (fall * flat.max(1e-3)))
}

pub(super) fn paint(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let (Some(control), true) = (
        vm.host.own_control(),
        vm.host.is_on(area.id, "beaconsVisible"),
    ) else {
        return;
    };
    let viewer = vm.host.viewpoint(control);
    let eye = vm.eye(viewer).position;
    let held = vm.host.mounted(viewer, 0);
    let shot = held.and_then(|image| vm.host.reference(image, "projectile"));
    let field = |vm: &Vm<Sim>, name| vm.host.text(area.id, name);
    let [base, target] =
        ["beaconBaseTextureName", "beaconTargetTextureName"].map(|name| vm.image(&field(vm, name)));
    let (Some(base), Some(target)) = (base, target) else {
        return;
    };
    let period = vm.field_number(area.id, "beaconTargetPeriod").max(1.) as u32;
    let turn = (vm.host.screen.clock % period) as f32 / period as f32 * TAU;
    let width = vm.field_number(area.id, "beaconLineWidth");
    let below = vm.field_number(area.id, "beaconTextYOffset") as i32;
    for (id, at, kind) in vm.beacons(control) {
        let far = (0..3).map(|i| (at[i] - eye[i]).powi(2)).sum::<f32>().sqrt();
        let Some(place) = p.project(at).filter(|_| far > 0.1 && id != viewer) else {
            continue;
        };
        let name = format!("{}BeaconLineBeginColor", COLORS[kind]);
        let [r, g, b, a]: [f32; 4] = vm.host.floats(area.id, &name);
        let color: Color = [r, g, b, a].map(|n| (n.clamp(0., 1.) * 255.) as u8);
        p.turned(&base, place, 0., color);
        if let Some(font) = &area.look.font {
            let words = format!("{:.1}", far.min(MOST));
            let x = place[0] as i32 - font.width(&words) / 2;
            let y = place[1] as i32 + base.size[1] / 2 + below;
            p.text(font, [x, y], &words, area.look.colors[0], &[]);
        }
        let way = shot.filter(|_| kind != FRIEND);
        let way = way.and_then(|shot| aim(vm, shot, eye, at));
        let there = way.map(|way| std::array::from_fn(|i| eye[i] + way[i] * FAR));
        if let Some(there) = there.and_then(|at| p.project(at)) {
            p.turned(&target, there, turn, color);
            p.line([place, there], width, color);
        }
    }
}
impl Vm<Sim> {
    /// Beacons and target lasers that help this side: which, where and what
    /// kind.
    fn beacons(&mut self, control: u32) -> Vec<(u32, Vector, usize)> {
        let mut found = Vec::new();
        for &id in &self.host.space.placed {
            let sim = &self.host;
            if sim.is_hidden(id) {
                continue;
            }
            if sim.is_a(id, "BeaconObject") {
                if sim.targets.allied(control, id) {
                    found.push((id, sim.position(id), lock::beacon_kind(sim, id)));
                }
            } else if sim.is_a(id, "TargetProjectile") {
                let source = to_float(&sim.text(id, "sourceObject")) as u32;
                let own = source != control && sim.targets.allied(control, source);
                if let Some((end, ..)) = sim.beam_state(id).filter(|_| own) {
                    found.push((id, end, 0));
                }
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_throw_ends_at_its_target() {
        for (flat, up) in [(100., 0.), (60., 20.), (80., -30.)] {
            let slope = slope([flat, up], 50., 9.81).unwrap();
            let time = flat / (50. / slope.hypot(1.));
            let height = 50. * slope / slope.hypot(1.) * time - 9.81 * time * time / 2.;
            assert!((height - up).abs() < 0.05, "{height} {up}");
        }
        // Too far.
        assert!(slope([400., 0.], 50., 9.81).is_none());
    }
}
