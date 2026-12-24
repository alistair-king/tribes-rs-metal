//! Places to spawn, from the `.spn` file beside each terrain.
use crate::collision::V;

pub(crate) struct Zone {
    pub center: V,
    pub radius: f32,
    pub indoor: bool,
    pub range: std::ops::Range<usize>,
}
#[derive(Default)]
pub(crate) struct Nodes {
    pub points: Vec<V>,
    pub zones: Vec<Zone>,
}
impl Nodes {
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        let mut bytes = bytes;
        let mut word = || -> Result<u32, String> {
            let (w, tail) = bytes.split_at_checked(4).ok_or("short spawn header")?;
            bytes = tail;
            Ok(u32::from_le_bytes(w.try_into().unwrap()))
        };
        if word()? != 8 {
            return Err("unsupported spawn version".into());
        }
        for _ in 0..5 {
            word()?;
        }
        let count = word()? as usize;
        if !(1..=100000).contains(&count) {
            return Err("invalid node count".into());
        }
        let mut points = Vec::with_capacity(count);
        for _ in 0..count {
            let v = V(
                f32::from_bits(word()?),
                f32::from_bits(word()?),
                f32::from_bits(word()?),
            );
            if !v.length().is_finite() {
                return Err("invalid spawn point".into());
            }
            points.push(v);
        }
        let count = word()? as usize;
        if count > 4096 || bytes.len() != count * 29 {
            return Err("invalid zone count".into());
        }
        let mut zones = Vec::new();
        for row in bytes.as_chunks::<29>().0 {
            let at = |i: usize| u32::from_le_bytes(row[i..i + 4].try_into().unwrap());
            let float = |i| f32::from_bits(at(i));
            let center = V(float(4), float(8), float(12));
            let radius = float(16);
            let start = at(25) as usize;
            let end = start + at(21) as usize;
            if !center.length().is_finite()
                || !(radius > 0. && radius.is_finite())
                || row[20] > 1
                || end > points.len()
            {
                return Err("invalid spawn zone".into());
            }
            zones.push(Zone {
                center,
                radius,
                indoor: row[20] != 0,
                range: start..end,
            });
        }
        Ok(Self { points, zones })
    }
}
