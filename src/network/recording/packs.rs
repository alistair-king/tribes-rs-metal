//! Repair pack Item ghosts are independent of the image on the wearer's back.
use super::{flags::Motion, Reader, Recording, MOVE_MS};
use crate::{
    collision::{World, UP, V},
    combat::{Water, Weapon},
    movement::{LooseItem, DT},
    settings::{pack_transfer::ThrowInput, Pack, Settings},
};

struct Path {
    initial: Motion,
    fixed: bool,
    updates: Vec<Motion>,
    samples: Vec<(usize, [f32; 4])>,
    end: usize,
}
impl Path {
    fn sample(&self, time: f32) -> Option<([f32; 4], f32)> {
        let tick = time as usize;
        if tick < self.initial.tick || tick >= self.end {
            return None;
        }
        let i = self.samples.partition_point(|(t, _)| *t <= tick);
        let (_, mut point) = *self.samples.get(i.checked_sub(1)?)?;
        if let Some(&(_, to)) = self.samples.get(i).filter(|(t, _)| *t == tick + 1) {
            let f = time.fract();
            for (v, b) in point.iter_mut().zip(to) {
                *v += (b - *v) * f;
            }
        }
        Some((point, f32::from_bits(self.initial.yaw)))
    }
}
#[derive(Default)]
pub(super) struct Packs {
    paths: Vec<Path>,
    moving: Vec<usize>,
}
impl Packs {
    pub(super) fn initial(&mut self, mut r: Reader<'_>, tick: usize) -> Option<()> {
        // Untargeted ShapeBase, optional extra word, then Item flags.
        let prefix = r.get(32)?;
        if prefix != 0x3fdfe00d && !(tick == 0 && prefix == 0x3fbfc00d) {
            return None;
        }
        match r.get(32)? {
            0x83fdfec6 | 0x83fdfe86 => (),
            0xc0000026 if r.get(32)? == 0x83fdfe9f => (),
            _ => return None,
        }
        if r.get(32)? != 0 || r.get(32)? != 0 || r.get(2)? != 2 {
            return None;
        }
        let rotate = r.get(1)? != 0;
        let fixed = r.get(1)? != 0;
        if r.get(2)? != 0 {
            return None;
        }
        if r.get(1)? != 0 {
            r.pos += 10;
        }
        let yaw = if rotate {
            r.pos += 1;
            0
        } else {
            if r.get(1)? != 1 {
                return None;
            }
            r.pos += 1;
            r.get(32)?
        };
        let initial = Motion::body(r, tick, yaw)?;
        if fixed && initial.velocity != V::default() {
            return None;
        }
        if !fixed && initial.velocity != V::default() {
            self.moving.push(self.paths.len());
        }
        self.paths.push(Path {
            initial,
            fixed,
            updates: vec![],
            samples: vec![],
            end: 0,
        });
        Some(())
    }
    pub(super) fn has_motion(&self) -> bool {
        !self.moving.is_empty()
    }
    pub(super) fn update(&mut self, m: Motion) {
        self.moving.retain(|&i| {
            let path = &self.paths[i];
            m.tick
                .saturating_sub(path.updates.last().unwrap_or(&path.initial).tick)
                <= 16
        });
        for &i in self.moving.iter().rev() {
            let path = &mut self.paths[i];
            let last = path.updates.last().unwrap_or(&path.initial);
            if m.yaw == last.yaw
                && m.tick > last.tick
                && last.velocity != V::default()
                && (m.point - last.point).length()
                    <= 2.
                        + (m.tick - last.tick) as f32
                            * MOVE_MS as f32
                            * 0.001
                            * (last.velocity.length() + 10.)
            {
                path.updates.push(m);
                break;
            }
        }
    }
}
impl Recording {
    pub(crate) fn prepare_packs(&mut self, world: &World, settings: &Settings, water: Water) {
        self.stations
            .items
            .packs
            .prepare(world, settings, water, &self.frames, &self.players);
    }
    pub fn repair_packs(&self, time: f32) -> impl Iterator<Item = ([f32; 4], f32)> + '_ {
        self.stations
            .items
            .packs
            .paths
            .iter()
            .filter_map(move |p| p.sample(time))
    }
}
impl Packs {
    fn prepare(
        &mut self,
        world: &World,
        settings: &Settings,
        water: Water,
        frames: &[[f32; 7]],
        players: &super::players::Players,
    ) {
        let paths = &mut self.paths;
        if paths.is_empty() {
            return;
        }
        let Some(toss) = settings.toss.as_ref() else {
            return;
        };
        let physics = &toss.physics[Pack::Repair as usize];
        let mut active: Vec<(usize, LooseItem)> = vec![];
        let mut next = 0;
        for path in paths.iter_mut() {
            path.samples.clear();
            path.end = 0;
        }
        let mut visitors = Vec::new();
        let mut changes = players.gear_changes.iter().peekable();
        let mut class = 0;
        for (tick, &[x, y, z, _, _, _, body]) in frames.iter().enumerate() {
            while let Some(&&(_, armour, pack)) = changes.peek().filter(|(t, _, _)| *t <= tick) {
                class = armour.unwrap_or(if pack.is_none() { 0 } else { class });
                changes.next();
            }
            while let Some(path) = paths.get(next).filter(|p| p.initial.tick <= tick) {
                let m = path.initial;
                let index = next;
                next += 1;
                // Use the same script lifetime and fade as a live throw. The
                // recorded transform and velocity override the launch impulse.
                let input = ThrowInput {
                    feet: m.point,
                    size: settings.damage.profiles[0].size,
                    aim: V(0., 1., 0.),
                    ..Default::default()
                };
                let Ok(drop) = toss.scripts.throw_stock(
                    Pack::Repair,
                    input,
                    &settings.field_orders[0][0],
                    &mut [0; Weapon::ALL.len()],
                    &Default::default(),
                ) else {
                    continue;
                };
                let mut item = LooseItem::thrown(0, Pack::Repair, physics.mass, drop);
                item.replay_pose(m.point, m.velocity, f32::from_bits(m.yaw), path.fixed);
                // A respawn or scope re-entry replaces the previous world copy.
                active.retain(|(_, p)| (p.pos - m.point).length() > 0.05);
                if active.len() == 32 {
                    active.remove(0);
                }
                active.push((index, item));
            }
            if active.is_empty() {
                continue;
            }
            let local = (body > 0.).then_some(([x, y, z], [0.; 3], class));
            visitors.clear();
            visitors.extend(local.into_iter().chain(players.visitors(tick)));
            active.retain_mut(|(i, item)| {
                let path = &mut paths[*i];
                if !path.fixed && tick > path.initial.tick {
                    for _ in 0..(MOVE_MS as f32 * 0.001 / DT).round() as usize {
                        if !item.replay_step(physics, settings.tuning.gravity, water, world) {
                            return false;
                        }
                    }
                    if let Ok(j) = path.updates.binary_search_by_key(&tick, |m| m.tick) {
                        let m = path.updates[j];
                        item.replay_pose(m.point, m.velocity, f32::from_bits(m.yaw), false);
                    }
                }
                // The recording doesn't supply a complete delete stream. Use
                // live pickup bounds, throw timeout and occlusion for contact.
                if visitors.iter().any(|&([a, b, h], _, class)| {
                    let size = settings.damage.profiles[class].size;
                    item.contact(
                        world,
                        V(a, b, h) + UP * (size.2 * 0.5),
                        size,
                        physics.radius,
                    )
                }) {
                    return false;
                }
                let point = item.frame().1;
                if path.samples.last().is_none_or(|&(_, p)| p != point) {
                    path.samples.push((tick, point));
                }
                path.end = tick + 1;
                true
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::{
        recording::{players::WeaponTable, stations::Stations, Protocol},
        Writer,
    };
    fn packet(id: u32, snapshot: bool, speed: Option<f32>) -> [u8; 64] {
        let mut bytes = [0; 64];
        let mut w = Writer {
            bytes: &mut bytes,
            pos: 5,
        };
        w.put(288, 9);
        w.put(id, 11);
        w.put(if snapshot { 0x3fbfc00d } else { 0x3fdfe00d }, 32);
        w.put(0x83fdfec6, 32);
        w.pos += 64;
        if speed.is_some() {
            w.put(0x42, 7);
            w.put(59, 10);
            w.put(3, 2);
        } else {
            w.put(0x8a, 9);
        }
        w.put(1f32.to_bits(), 32);
        w.put(1, 1);
        for v in [10f32, 20., 30.] {
            w.put(v.to_bits(), 32);
        }
        w.put(speed.is_none() as u32, 1);
        if let Some(dx) = speed {
            w.put(dx.to_bits(), 32);
            w.put(0, 32);
            w.put(0, 32);
        }
        bytes
    }
    #[test]
    fn repair_items_use_the_image_table_and_validate_complete_motion() {
        for (protocol, table, id) in [
            (Protocol::Timestamped, WeaponTable::Early, 700),
            (Protocol::Compact, WeaponTable::Early, 704),
            (Protocol::Compact, WeaponTable::Late, 707),
        ] {
            let mut s = Stations::default();
            s.set_turret_table(protocol, table);
            s.packet(protocol, &packet(id, true, None), 0);
            s.packet(protocol, &packet(id - 1, false, None), 1);
            s.packet(protocol, &packet(id, false, Some(f32::NAN)), 2);
            s.packet(protocol, &packet(id, false, Some(4.))[..44], 3);
            s.packet(protocol, &packet(id, false, Some(4.)), 4);
            let paths = &s.items.packs.paths;
            assert_eq!(paths.len(), 2);
            assert!(paths[0].fixed);
            assert_eq!(paths[0].initial.point, V(10., 20., 30.));
            assert_eq!(paths[1].initial.velocity, V(4., 0., 0.));
            assert_eq!(paths[1].initial.tick, 4);
        }
    }
    #[test]
    #[ignore = "requires local installer"]
    fn pickup_throw_respawn_and_rewind() {
        let (_, settings) =
            crate::Inventory::load_replay_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let mut s = Stations::default();
        let protocol = Protocol::Compact;
        s.packet(protocol, &packet(707, true, None), 0);
        s.packet(protocol, &packet(707, false, Some(4.)), 6);
        s.packet(protocol, &packet(707, false, None), 12);
        let mut frames = [[0.; 7]; 20];
        frames[4] = [10., 20., 30., 0., 0., 0., 1.];
        let packs = &mut s.items.packs;
        packs.prepare(
            &World::empty(),
            &settings,
            Water::default(),
            &frames,
            &Default::default(),
        );
        let visible = |t| {
            packs
                .paths
                .iter()
                .filter_map(|p| p.sample(t))
                .collect::<Vec<_>>()
        };
        assert_eq!(visible(3.).len(), 1);
        assert!(visible(4.).is_empty());
        assert_eq!(visible(6.)[0].0[0], 10.);
        let mid = visible(6.5)[0].0;
        assert!(mid[0] > 10. && mid[0] < visible(7.)[0].0[0] && mid[2] < 30.);
        assert_eq!(visible(12.).len(), 2);
        assert_eq!(visible(3.)[0].0, [10., 20., 30., 1.]);
    }
}
