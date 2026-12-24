//! DTS 22 damage decals reference vertices on the receiving rigid mesh.
//! Their texture planes are in that mesh's local coordinates.
use super::{invalid, io, item, BTreeMap, Model, Stream, Vertex, V};

// First-detail generator variant. Rigid meshes precede projected decals.
pub(super) const RIGID_MESHES: usize = 74;
pub(super) const MESHES: usize = 372;

#[derive(Default)]
pub(super) struct Receivers(BTreeMap<(usize, usize), (V, Vertex)>);

impl Receivers {
    pub fn record(&mut self, mesh: usize, index: usize, local: V, vertex: Vertex) {
        self.0.insert((mesh, index), (local, vertex));
    }
}

pub(super) struct Damage<'a> {
    pub records: Stream<'a>,
    pub stages: Vec<Option<usize>>,
    pub rigid: usize,
    pub meshes: usize,
    pub wreck_objects: u32,
    pub receivers: Receivers,
}

// Stations, fixed turrets and pulse sensors key decals in Damage and
// switch receivers in Visibility. The sequences may appear in either order.
pub(super) fn fixture_visibility(
    strings: &[u8],
    mut tail: Stream,
    states: Stream,
    first: usize,
    objects: usize,
    decals: Stream,
    stages: &mut [Option<usize>],
) -> io::Result<(u32, u32)> {
    let start = strings
        .windows(12)
        .position(|s| s == b"Shape\0Start\0")
        .ok_or_else(|| invalid("missing turret names"))?;
    let sequences = tail.u32()?;
    let mut visibility = None;
    if sequences > 64 || objects > 32 || stages.len() > 64 {
        return Err(invalid("unsupported turret sequence table"));
    }
    for _ in 0..sequences {
        let name = tail
            .u32()?
            .checked_sub(first)
            .ok_or_else(|| invalid("turret sequence name"))?;
        tail.skip(1)?;
        let frames = tail.u32()?;
        tail.skip(7)?;
        let base = tail.u32()?;
        let decal_base = tail.u32()?;
        tail.skip(3)?;
        let mut selected = 0u64;
        let mut mask = 0u32;
        for track in 0..8 {
            tail.skip(1)?;
            let words = tail.u32()?;
            if words > 8 {
                return Err(invalid("oversized turret sequence mask"));
            }
            if track == 3 && words <= 2 {
                for j in 0..words {
                    selected |= (tail.u32()? as u64) << (32 * j);
                }
            } else if track == 5 && words == 1 {
                mask = tail.u32()? as u32;
            } else {
                tail.skip(words)?;
            }
        }
        let label = strings[start..]
            .split(|&v| v == 0)
            .nth(name)
            .unwrap_or_default();
        let hulk = label.eq_ignore_ascii_case(b"Visibility");
        if label.eq_ignore_ascii_case(b"Damage") && frames == 11 {
            let mut keys = Stream(decals.0);
            if selected != 0 {
                keys.skip(decal_base)?;
            }
            for (i, stage) in stages.iter_mut().enumerate() {
                if selected & (1 << i) != 0 {
                    let values = keys.take(frames * 4)?;
                    // Wreck-only receivers have permanent marks, even at key zero.
                    *stage = if values.iter().all(|&v| v == 0) {
                        Some(1)
                    } else {
                        onset(Stream(values), frames)?
                    };
                }
            }
        }
        if !hulk {
            continue;
        }
        if frames != 2
            || mask == 0
            || base < objects
            || u64::from(mask) >> objects != 0
            || base + frames * mask.count_ones() as usize > states.0.len() / 12
        {
            return Err(invalid("invalid turret visibility track"));
        }
        let mut keys = Stream(states.0);
        keys.skip(base * 3)?;
        let mut visible = 0;
        for i in 0..objects {
            if mask & (1 << i) == 0 {
                continue;
            }
            keys.skip(3)?;
            if keys.floats::<1>()?[0] > 0.5 {
                visible |= 1 << i;
            }
            keys.skip(2)?;
        }
        visibility = Some((mask, visible));
    }
    visibility.ok_or_else(|| invalid("missing turret visibility"))
}

// The generator's two-key Visibility sequence hides the intact assembly
// and reveals the hulk. Power and Damage have their own independent tracks.
pub(super) fn sequences(
    strings: &[u8],
    mut tail: Stream,
    states: Stream,
    objects: usize,
    count: usize,
    decals: Stream,
    wreck: bool,
) -> io::Result<(u32, [Option<usize>; 76])> {
    let mut stages = [None; 76];
    let mut seen = 0u128;
    let mut visible = 0;
    let names = strings
        .windows(9)
        .position(|s| s == b"Detail32\0")
        .ok_or_else(|| invalid("missing generator names"))?;
    let sequences = tail.u32()?;
    if sequences > 32 {
        return Err(invalid("too many generator sequences"));
    }
    for _ in 0..sequences {
        let name = tail.u32()?;
        tail.skip(1)?;
        let frames = tail.u32()?;
        tail.skip(7)?;
        let base = tail.u32()?;
        let decal_base = tail.u32()?;
        tail.skip(3)?;
        let mut selected = 0u128;
        let mut mask = 0u32;
        for track in 0..8 {
            tail.skip(1)?;
            let words = tail.u32()?;
            if words > 8 {
                return Err(invalid("oversized generator mask"));
            }
            if track == 3 && words <= 3 {
                for j in 0..words {
                    selected |= (tail.u32()? as u128) << (32 * j);
                }
            } else if track == 5 && words == 1 {
                mask = tail.u32()? as u32;
            } else {
                tail.skip(words)?
            }
        }
        let hulk = match strings[names..].split(|&c| c == 0).nth(name) {
            Some(b"Damage") if frames == 11 => false,
            Some(b"Visibility") if frames == 2 => true,
            Some(b"Power") if selected == 0 => continue,
            _ => return Err(invalid("unsupported generator sequence")),
        };
        if selected == 0 || selected >> 76 != 0 || selected & seen != 0 || decal_base < 76 {
            return Err(invalid("invalid generator decal mask"));
        }
        seen |= selected;
        let mut track = Stream(decals.0);
        track.skip(decal_base)?;
        for (i, stage) in stages.iter_mut().enumerate() {
            if selected & (1 << i) == 0 {
                continue;
            }
            let start = onset(Stream(track.take(frames * 4)?), frames)?;
            if hulk == wreck {
                *stage = start;
            }
        }
        if !hulk {
            continue;
        }
        if frames != 2
            || mask == 0
            || base < objects
            || (u64::from(mask) >> objects) != 0
            || base + 2 * mask.count_ones() as usize > count
        {
            return Err(invalid("invalid generator visibility"));
        }
        let mut keys = Stream(states.0);
        keys.skip(base * 3)?;

        for i in 0..objects {
            if mask & (1 << i) == 0 {
                continue;
            }
            keys.skip(3)?;
            if keys.floats::<1>()?[0] > 0.5 {
                visible |= 1 << i;
            }
            keys.skip(2)?;
        }
    }
    if visible == 0 || seen != (1u128 << 76) - 1 {
        return Err(invalid("incomplete generator sequences"));
    }
    Ok((visible, stages))
}

fn onset(mut keys: Stream, frames: usize) -> io::Result<Option<usize>> {
    let mut start = None;
    for frame in 0..frames {
        match keys.u32()? as u32 {
            u32::MAX if start.is_none() => (),
            0 if frame > 0 => {
                start.get_or_insert(frame);
            }
            _ => return Err(invalid("unsupported damage decal keys")),
        }
    }
    Ok(start)
}

impl Damage<'_> {
    pub fn append(
        mut self,
        model: &mut Model,
        parts: &[(usize, usize)],
        w: &mut Stream,
        h: &mut Stream,
    ) -> io::Result<()> {
        let mut mesh = self.rigid;
        for stage in self.stages {
            self.records.skip(1)?;
            let details = self.records.u32()?;
            if !(1..=16).contains(&details) || self.records.u32()? != mesh {
                return Err(invalid("invalid decal detail"));
            }
            let (receiver, _) = *item(parts, self.records.u32()?)?;
            // Intact and wreck objects have separate projected decals.
            let stage = stage.filter(|_| {
                self.receivers
                    .0
                    .range((receiver, 0)..=(receiver, usize::MAX))
                    .next()
                    .is_some()
            });
            self.records.skip(1)?;
            for detail in 0..details {
                mesh += 1;
                match w.u32()? {
                    4 => continue,
                    2 => (),
                    _ => return Err(invalid("invalid decal mesh")),
                }
                let count = w.u32()?;
                let mut flags = Stream(w.take(count * 4)?);
                let mut ranges = Stream(h.take(count * 4)?);
                let indices = h.take(w.u32()? * 2)?.as_chunks::<2>().0;
                if w.u32()? != 1 || w.u32()? != 0 {
                    return Err(invalid("unsupported decal projection frames"));
                }
                let planes = [w.floats::<4>()?, w.floats()?];
                let material = w.u32()?;
                let layer = material & 0x0fff_ffff;
                item(&model.names, layer)?;
                if w.u32()? != h.u16()? {
                    return Err(invalid("decal stream mismatch"));
                }
                let Some(stage) = stage.filter(|_| detail == 0) else {
                    continue;
                };
                for _ in 0..count {
                    if flags.u32()? != (material | 0x4000_0000) {
                        return Err(invalid("invalid decal strip"));
                    }
                    let start = ranges.u16()?;
                    let strip = indices
                        .get(start..start + ranges.u16()?)
                        .ok_or_else(|| invalid("invalid decal range"))?;
                    for (j, tri) in strip.windows(3).enumerate() {
                        if tri[0] == tri[1] || tri[1] == tri[2] || tri[0] == tri[2] {
                            continue;
                        }
                        if model.vertices.len() > 300_000 {
                            return Err(invalid("decal mesh limit"));
                        }
                        for k in [j % 2, 1 - j % 2, 2] {
                            let index = u16::from_le_bytes(tri[k]) as usize;
                            let &([x, y, z], vertex) = self
                                .receivers
                                .0
                                .get(&(receiver, index))
                                .ok_or_else(|| invalid("missing decal receiver"))?;
                            let uv = planes.map(|[a, b, c, d]| a * x + b * y + c * z + d);
                            model.vertices.push(Vertex {
                                uv,
                                layer,
                                stage,
                                ..vertex
                            });
                        }
                    }
                }
            }
        }
        if mesh != self.meshes {
            return Err(invalid("incomplete decal meshes"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn damage_keys_require_a_clean_start_and_persistent_marks() {
        let mut keys = [u32::MAX; 11];
        let read = |keys: [u32; 11]| onset(Stream(&keys.map(u32::to_le_bytes).concat()), 11);
        assert_eq!(read(keys).unwrap(), None);
        keys[6..].fill(0);
        assert_eq!(read(keys).unwrap(), Some(6));
        keys[8] = u32::MAX;
        assert!(read(keys).is_err());
        assert!(read([0; 11]).is_err());
        assert!(onset(Stream(&[]), 11).is_err());
    }
}
