//! Eight-neighbour outdoor connectivity in terrain vertex coordinates.
use super::*;
mod bridges;
pub(super) use bridges::Bridge;

const DIR: [(isize, isize); 8] = [
    (-1, -1),
    (0, -1),
    (-1, 0),
    (1, -1),
    (-1, 1),
    (1, 0),
    (0, 1),
    (1, 1),
];
pub(super) struct Grid {
    offset: (i32, i32),
    width: usize,
    origin: V,
    spacing: f32,
    edges: Vec<u8>,
    heights: Vec<f32>,
    steep: Vec<bool>,
}
impl Grid {
    pub(super) fn read(
        input: &mut Input,
        nodes: usize,
        spacing: f32,
        terrain: &[f32],
    ) -> Result<Self, String> {
        if input.count(8)? != nodes {
            return Err("bad navigation volume count".into());
        }
        input.take(nodes * 8)?;
        let planes = input.count(16)?;
        input.take(16 * planes)?;
        if input.word()? != 0 {
            return Err("unexpected navigation section".into());
        }
        let n = input.count(2)?;
        let mut origin = input.point()?;
        let x = input.word()? as i32;
        let y = input.word()? as i32;
        let width = input.word()?;
        let height = input.word()?;
        if n == 0 || width.checked_mul(height) != Some(n) || !spacing.is_finite() || spacing <= 0. {
            return Err("bad navigation grid".into());
        }
        if input.word()? as i32 != x.saturating_add(width as i32 - 1)
            || input.word()? as i32 != y.saturating_add(height as i32 - 1)
        {
            return Err("bad navigation extent".into());
        }
        origin = origin + V(x as f32, y as f32, 0.) * spacing;
        if input.word()? != n {
            return Err("bad navigation attributes".into());
        }
        input.take(n)?;
        if input.word()? != n {
            return Err("bad navigation adjacency".into());
        }
        let edges = input.take(n)?.to_vec();
        if terrain.len() != 65536 {
            return Err("missing terrain elevations".into());
        }
        let height_at =
            |col: i32, row: i32| terrain[(col & 255) as usize + 256 * (row & 255) as usize];
        let mut heights = Vec::with_capacity(n);
        let mut steep = Vec::with_capacity(n);
        for i in 0..n {
            let col = (x & 255) + (i % width) as i32;
            let row = (y & 255) + (i / width) as i32;
            let z = height_at(col, row);
            heights.push(z);
            let neighbours = [(1, 0), (0, 1), (-1, 1), (-1, 0), (0, -1), (1, -1), (1, 0)];
            let mut grade = false;
            for pair in neighbours.windows(2) {
                let [(ax, ay), (bx, by)] = [pair[0], pair[1]];
                let a = V(
                    ax as f32 * spacing,
                    ay as f32 * spacing,
                    height_at(col + ax, row + ay) - z,
                );
                let b = V(
                    bx as f32 * spacing,
                    by as f32 * spacing,
                    height_at(col + bx, row + by) - z,
                );
                let normal = a.cross(b);
                grade |= normal.2 < 0.75 * normal.length();
            }
            steep.push(grade);
        }
        let grid = Self {
            offset: (x, y),
            heights,
            steep,
            width,
            origin,
            spacing,
            edges,
        };
        for i in 0..n {
            for (k, &(dx, dy)) in DIR.iter().enumerate() {
                if grid.edges[i] & (1 << k) == 0 {
                    continue;
                }
                let col = (i % width).wrapping_add_signed(dx);
                let j = i.wrapping_add_signed(dy * width as isize + dx);
                if col >= width || j >= n || grid.edges[j] & (128 >> k) == 0 {
                    return Err("invalid outdoor edge".into());
                }
            }
        }
        Ok(grid)
    }
    fn point(&self, i: usize) -> V {
        self.origin
            + V(
                (i % self.width) as f32 * self.spacing,
                (i / self.width) as f32 * self.spacing,
                self.heights[i],
            )
    }
    pub(super) fn vertex(&self, p: V) -> Option<usize> {
        let d = (p - self.origin) * (1. / self.spacing);
        let x = d.0.round();
        let y = d.1.round();
        if !(0.0..self.width as f32).contains(&x)
            || !(0.0..(self.edges.len() / self.width) as f32).contains(&y)
        {
            return None;
        }
        let i = y as usize * self.width + x as usize;
        (self.edges[i] != 0).then_some(i)
    }
    fn heuristic(&self, i: usize, j: usize) -> u32 {
        let x = (i % self.width).abs_diff(j % self.width) as u32;
        let y = (i / self.width).abs_diff(j / self.width) as u32;
        10 * x.max(y) + 4 * x.min(y)
    }
    pub(super) fn route(&self, from: V, to: V) -> Option<Vec<V>> {
        let start = self.vertex(from)?;
        let end = self.vertex(to)?;
        let mut dist = vec![u32::MAX; self.edges.len()];
        let mut prev = vec![start; self.edges.len()];
        let mut queue = BinaryHeap::new();
        dist[start] = 0;
        queue.push(Reverse((self.heuristic(start, end), 0, start)));
        while let Some(Reverse((_, cost, i))) = queue.pop() {
            if cost != dist[i] {
                continue;
            }
            if i == end {
                let mut path = vec![to];
                let mut j = end;
                while prev[j] != start {
                    j = prev[j];
                    path.push(self.point(j));
                }
                path.reverse();
                return Some(path);
            }
            for (k, &(dx, dy)) in DIR.iter().enumerate() {
                if self.edges[i] & (1 << k) == 0 {
                    continue;
                }
                let j = i.wrapping_add_signed(dy * self.width as isize + dx);
                // A steep descent can be a poor climb on the return journey.
                let climb = self.heights[j] - self.heights[i] > self.spacing;
                let next = cost
                    + if climb { 1000 } else { 0 }
                    + if self.steep[j] { 100 } else { 0 }
                    + if dx == 0 || dy == 0 { 10 } else { 14 };
                if next < dist[j] {
                    dist[j] = next;
                    prev[j] = i;
                    queue.push(Reverse((next + self.heuristic(j, end), next, j)));
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn outdoor_adjacency_bounds_and_detours() {
        let mut data = Vec::new();
        for word in [0u32, 0, 0, 6, 0, 0, 0, 0, 0, 3, 2, 2, 1, 6] {
            data.extend(word.to_le_bytes())
        }
        data.extend([0; 6]);
        data.extend(6u32.to_le_bytes());
        data.extend([64, 0, 64, 34, 36, 6]);
        let heights = vec![0.; 65536];
        let read = |b: &[u8]| Grid::read(&mut Input(b), 0, 8., &heights);
        let grid = read(&data).unwrap();
        assert_eq!(
            grid.route(V::default(), V(16., 0., 0.)).unwrap(),
            vec![V(0., 8., 0.), V(8., 8., 0.), V(16., 8., 0.), V(16., 0., 0.)]
        );
        assert!(grid.route(V::default(), V(8., 0., 0.)).is_none());
        assert!(grid.route(V(-8., 0., 0.), V::default()).is_none());
        *data.last_mut().unwrap() = 2;
        assert!(read(&data).is_err());
        *data.last_mut().unwrap() = 38;
        assert!(read(&data).is_err());
        data.pop();
        assert!(read(&data).is_err());
    }
}
