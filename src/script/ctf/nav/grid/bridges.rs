//! Candidate connections between regions, including pairs of interior nodes.
//! The last word of each connection is still opaque. Walking clearance is checked separately.
use super::*;
#[derive(Clone, Copy)]
pub(in crate::script::ctf::nav) struct Bridge {
    pub node: usize,
    pub outside: V,
}
fn pair(bytes: &[u8]) -> (usize, usize) {
    (
        u16::from_le_bytes([bytes[0], bytes[1]]) as usize,
        u16::from_le_bytes([bytes[2], bytes[3]]) as usize,
    )
}
impl Grid {
    pub(in crate::script::ctf::nav) fn bridges(
        &self,
        input: &mut Input,
        nodes: &mut [Node],
    ) -> Result<Vec<Bridge>, String> {
        for stride in [4, 2] {
            if input.count(stride)? != self.edges.len() {
                return Err("bad navigation metadata count".into());
            }
            input.take(stride * self.edges.len())?;
        }
        let count = input.count(8)?;
        let mut regions = Vec::with_capacity(count);
        let mut visited = vec![false; self.edges.len()];
        for _ in 0..count {
            let level = input.word()?;
            if level > 8 {
                return Err("oversized navigation region".into());
            }
            let side = 1 << level;
            let (x, y) = pair(input.take(4)?);
            let col = (x as i16 as i32)
                .checked_sub(self.offset.0)
                .ok_or("bad region column")? as usize;
            let row = (y as i16 as i32)
                .checked_sub(self.offset.1)
                .ok_or("bad region row")? as usize;
            if col >= self.width
                || row >= self.edges.len() / self.width
                || col + side > self.width
                || row + side > self.edges.len() / self.width
            {
                return Err("region outside grid".into());
            }
            let mut center = V::default();
            for r in row..row + side {
                for c in col..col + side {
                    let i = r * self.width + c;
                    if self.edges[i] == 0 || visited[i] {
                        return Err("bad navigation region".into());
                    }
                    visited[i] = true;
                    center = center + self.point(i);
                }
            }
            regions.push(center * (1. / (side * side) as f32));
        }
        let mut result = Vec::new();
        for _ in 0..input.count(6)? {
            let (a, b) = pair(input.take(6)?);
            if a.max(b) >= count + nodes.len() {
                return Err("invalid bridge endpoint".into());
            }
            if a.min(b) >= count {
                let (a, b) = (a - count, b - count);
                let (start, end) = (nodes[a].center, nodes[b].center);
                nodes[a].bridges.push((b, end));
                nodes[b].bridges.push((a, start));
            }
            if a.min(b) < count && a.max(b) >= count {
                let node = a.max(b) - count;
                let outside = regions[a.min(b)];
                result.push(Bridge { node, outside });
            }
        }
        Ok(result)
    }
}
