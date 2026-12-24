//! Flag Item ghosts. The message stream determines possession. The ghost
//! supplies the world transform while the flag is out of a player's hands.
use super::{FlagState, Reader, Recording, MOVE_MS};
use crate::{
    collision::{World, V},
    script::ctf::Live,
};

#[derive(Clone, Copy, Debug)]
pub(super) struct Motion {
    pub(super) tick: usize,
    pub(super) point: V,
    pub(super) velocity: V,
    pub(super) yaw: u32,
}
fn vector(r: &mut Reader<'_>, limit: f32) -> Option<V> {
    let mut field = || {
        let x = f32::from_bits(r.get(32)?);
        (x.abs() < limit && (x == 0. || x.is_normal())).then_some(x)
    };
    Some(V(field()?, field()?, field()?))
}
impl Motion {
    fn read(mut r: Reader<'_>, tick: usize) -> Option<Self> {
        let yaw = r.get(32)?;
        Self::body(r, tick, yaw)
    }
    pub(super) fn body(mut r: Reader<'_>, tick: usize, yaw: u32) -> Option<Self> {
        if !(0.0..=std::f32::consts::TAU).contains(&f32::from_bits(yaw)) || r.get(1)? != 1 {
            return None;
        }
        let point = vector(&mut r, 32768.)?;
        let velocity = if r.get(1)? != 0 {
            V::default()
        } else {
            vector(&mut r, 512.)?
        };
        Some(Self {
            tick,
            point,
            velocity,
            yaw,
        })
    }
}

#[derive(Default)]
pub(super) struct Items {
    pub(super) packs: super::packs::Packs,
    homes: Vec<(u32, u32, V)>,
    starts: Vec<(u32, Motion)>,
    updates: Vec<Motion>,
    paths: [Vec<(usize, V)>; 2],
}

impl Items {
    // Reader starts immediately after the class, datablock and target flags.
    pub(super) fn initial(&mut self, header: u32, mut r: Reader<'_>, tick: usize) -> Option<()> {
        let data = header >> 9 & 2047;
        let target = r.get(9)?;
        if target < 32
            || self.homes.len() >= 2
                && !self
                    .homes
                    .iter()
                    .any(|&(d, id, _)| d == data && id == target)
        {
            return None;
        }
        let base = r.pos;
        if r.get(22)? != if tick == 0 { 0x2ff003 } else { 0x37f803 } {
            return None;
        }
        // A flag first scoped when already at rest can include one more
        // 32-bit field. Only the moving layout is needed after a drop.
        r.pos = base + 79;
        if r.get(32)? != 0 || r.get(24)? != 0 || r.get(7)? != 0x20 {
            return None;
        }
        r.pos = base + 145;
        if r.get(1)? != 0 {
            r.pos += 10;
        }
        r.pos += 2;
        let motion = Motion::read(r, tick)?;
        if tick == 0 {
            self.homes.push((data, target, motion.point));
        } else if self
            .homes
            .iter()
            .any(|&(d, id, _)| d == data && id == target)
        {
            self.starts.push((target, motion));
        }
        Some(())
    }
    pub(super) fn update(&mut self, r: Reader<'_>, tick: usize) {
        if self.starts.is_empty() && !self.packs.has_motion() {
            return;
        }
        if let Some(m) = Motion::read(r, tick) {
            self.packs.update(m);
            if self
                .starts
                .iter()
                .rev()
                .take(2)
                .any(|(_, s)| s.yaw == m.yaw)
            {
                self.updates.push(m);
            }
        }
    }
}

impl Recording {
    pub(crate) fn prepare_drops(&mut self, ctf: &Live, world: &World, gravity: f32) {
        let items = &mut self.stations.items;
        let dt = MOVE_MS as f32 / 1000.;
        for (team, keys) in self.flags.0.iter().enumerate() {
            let Some(mount) = ctf.flag_mount(team) else {
                continue;
            };
            let [x, y, z] = mount.home.position;
            let home = V(x, y, z);
            let id = items
                .homes
                .iter()
                .find(|(_, _, p)| (*p - home).length() < 2.)
                .map(|v| v.1);
            let path = &mut items.paths[team];
            path.clear();
            for (i, &(start, state)) in keys.iter().enumerate() {
                if state != FlagState::Dropped {
                    continue;
                }
                let end = keys
                    .get(i + 1)
                    .map_or(self.frames.len(), |v| v.0)
                    .min(self.frames.len());
                if start >= end {
                    continue;
                }
                let first = items
                    .starts
                    .iter()
                    .find(|(target, m)| Some(*target) == id && (start..end).contains(&m.tick))
                    .map(|v| v.1);
                let carrier = self.players.last_carrier(start, team);
                let Some(mut m) = first else {
                    // A grab and immediate loss in one packet can leave the
                    // same Item scoped. Preserve its last known location.
                    let instant =
                        matches!(keys[..i].last(), Some((t, FlagState::Carried(_))) if *t == start);
                    let previous = if instant {
                        match self.flags.at(team, start.saturating_sub(1)) {
                            FlagState::Home => Some(V::default()),
                            FlagState::Dropped => path.last().map(|v| v.1),
                            _ => None,
                        }
                    } else {
                        None
                    };
                    if let Some(offset) = carrier.map(|p| p - home).or(previous) {
                        path.push((start, offset));
                    }
                    continue;
                };
                // Some player tracks are ambiguous. Reject a stale carrier
                // rather than streaking across the map on the first update.
                let delay = ((m.tick - start) as f32 * dt).min(0.25);
                let estimate =
                    m.point - m.velocity * delay - V(0., 0., 0.5 * gravity * delay * delay);
                let from = carrier
                    .filter(|p| (*p - estimate).length() < 3.)
                    .unwrap_or(estimate);
                for t in start..m.tick {
                    let f = (t - start) as f32 / (m.tick - start) as f32;
                    path.push((t, from + (m.point - from) * f - home));
                }
                let mut t = m.tick;
                let begin = items.updates.partition_point(|u| u.tick <= t);
                for next in items.updates[begin..].iter().take_while(|u| u.tick < end) {
                    if next.tick <= t
                        || next.tick - t > 16
                        || next.yaw != m.yaw
                        || (next.point - m.point).length()
                            > 2. + (next.tick - t) as f32 * dt * (m.velocity.length() + 10.)
                    {
                        continue;
                    }
                    while t < next.tick {
                        let f = (t - m.tick) as f32 / (next.tick - m.tick) as f32;
                        path.push((t, m.point + (next.point - m.point) * f - home));
                        t += 1;
                    }
                    m = *next;
                }
                while t < end {
                    path.push((t, m.point - home));
                    if m.velocity == V::default()
                        || ctf.advance_drop(world, gravity, &mut m.point, &mut m.velocity)
                    {
                        break;
                    }
                    t += 1;
                }
            }
        }
    }
    pub(crate) fn dropped_flag(&self, team: usize, time: f32) -> Option<[f32; 8]> {
        sample(&self.flags.0[team], &self.stations.items.paths[team], time)
    }
}

fn sample(keys: &[(usize, FlagState)], path: &[(usize, V)], time: f32) -> Option<[f32; 8]> {
    let tick = time as usize;
    let event = keys.partition_point(|k| k.0 <= tick);
    let &(start, FlagState::Dropped) = keys[..event].last()? else {
        return None;
    };
    let i = path.partition_point(|k| k.0 <= tick);
    let &(t, mut p) = path[..i].last()?;
    if t < start {
        return None;
    }
    if let Some(&(next, q)) = path.get(i) {
        if next == t + 1 && keys.get(event).is_none_or(|k| next < k.0) {
            p = p + (q - p) * time.fract();
        }
    }
    Some([0., 0., 0., 1., p.0, p.1, p.2, 1.])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::{
        recording::{stations::Stations, Protocol},
        Writer,
    };

    fn item(id: u32, snapshot: bool, speed: f32) -> [u8; 64] {
        let mut bytes = [0; 64];
        let mut b = Writer {
            bytes: &mut bytes,
            pos: 3,
        };
        b.put(288 | (975 << 9) | (3 << 20), 22);
        b.put(id, 9);
        let base = b.pos;
        b.put(if snapshot { 0x2ff003 } else { 0x37f803 }, 22);
        b.pos = base + 135;
        b.put(0x20, 7);
        b.pos = base + 145;
        b.put(u32::from(!snapshot), 1);
        if !snapshot {
            b.put(12, 10);
        }
        b.put(0, 2);
        b.put(1f32.to_bits(), 32);
        b.put(1, 1);
        for v in [120f32, 272., 90.] {
            b.put(v.to_bits(), 32);
        }
        b.put(u32::from(snapshot), 1);
        if !snapshot {
            for v in [speed, -5., 2.] {
                b.put(v.to_bits(), 32);
            }
        }
        bytes
    }

    #[test]
    fn unaligned_items_require_a_known_target_and_complete_finite_motion() {
        for protocol in [Protocol::Compact, Protocol::Timestamped] {
            let mut s = Stations::default();
            s.packet(protocol, &item(61, true, 0.), 0);
            s.packet(protocol, &item(62, false, 1.), 1);
            s.packet(protocol, &item(61, false, f32::NAN), 2);
            s.packet(protocol, &item(61, false, 1.)[..44], 3);
            s.packet(protocol, &item(61, false, 1.), 4);
            assert_eq!(s.items.starts.len(), 1);
            let (id, m) = s.items.starts[0];
            assert_eq!((id, m.tick), (61, 4));
            assert_eq!(m.point, V(120., 272., 90.));
            assert_eq!(m.velocity, V(1., -5., 2.));
        }
    }

    #[test]
    fn drops_interpolate_hold_and_clear_even_across_seeks() {
        use FlagState::*;
        let keys = [
            (1, Carried(47)),
            (2, Dropped),
            (6, Carried(50)),
            (7, Dropped),
            (8, Home),
        ];
        let path = [(2, V(1., 2., 3.)), (3, V(3., 2., 1.))];
        let at = |t| sample(&keys, &path, t);
        assert_eq!(at(2.5), Some([0., 0., 0., 1., 2., 2., 2., 1.]));
        assert_eq!(at(5.9), at(3.));
        for t in [6., 7., 8., 1.] {
            assert_eq!(at(t), None);
        }
        assert_eq!(at(2.).unwrap()[4], 1.);
    }
}
