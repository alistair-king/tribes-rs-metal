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
        Search::new(start, self).find(self, end, to, true)
    }
}

// Single-goal steering uses A*. For a script polling many items, retain
// Dijkstra's frontier until the next destination is settled.
#[derive(Clone, Default)]
pub(super) struct Search {
    start: usize,
    dist: Vec<u32>,
    prev: Vec<u8>,
    settled: Vec<bool>,
    queue: BinaryHeap<Reverse<(u32, u32, usize)>>,
}
impl Search {
    fn new(start: usize, g: &Grid) -> Self {
        let mut search = Self::default();
        search.reset(start, g);
        search
    }
    fn reset(&mut self, start: usize, g: &Grid) {
        self.start = start;
        self.dist.clear();
        self.dist.resize(g.edges.len(), u32::MAX);
        self.prev.clear();
        self.prev.resize(g.edges.len(), 0);
        self.settled.clear();
        self.settled.resize(g.edges.len(), false);
        self.queue.clear();
        self.dist[start] = 0;
        self.queue.push(Reverse((0, 0, start)));
    }
    pub(super) fn route(&mut self, g: &Grid, from: V, to: V) -> Option<Vec<V>> {
        let start = g.vertex(from)?;
        let end = g.vertex(to)?;
        if self.dist.len() != g.edges.len() || self.start != start {
            self.reset(start, g);
        }
        self.find(g, end, to, false)
    }
    fn find(&mut self, g: &Grid, end: usize, to: V, single: bool) -> Option<Vec<V>> {
        while !self.settled[end] {
            let Reverse((_, cost, i)) = self.queue.pop()?;
            if cost != self.dist[i] {
                continue;
            }
            self.settled[i] = true;
            if single && i == end {
                break;
            }
            for (k, &(dx, dy)) in DIR.iter().enumerate() {
                if g.edges[i] & (1 << k) == 0 {
                    continue;
                }
                let j = i.wrapping_add_signed(dy * g.width as isize + dx);
                // A steep descent can be a poor climb on the return journey.
                let climb = g.heights[j] - g.heights[i] > g.spacing;
                let next = cost
                    + if climb { 1000 } else { 0 }
                    + if g.steep[j] { 100 } else { 0 }
                    + if dx == 0 || dy == 0 { 10 } else { 14 };
                if next < self.dist[j] {
                    self.dist[j] = next;
                    self.prev[j] = 1 << k;
                    let estimate = if single { g.heuristic(j, end) } else { 0 };
                    self.queue.push(Reverse((next + estimate, next, j)));
                } else if !single && next == self.dist[j] {
                    self.prev[j] |= 1 << k;
                }
            }
        }
        let mut path = vec![to];
        let mut j = end;
        while j != self.start {
            // Equal-cost grid routes may have different lengths in 3D.
            // Keep all optimal incoming edges and choose the predecessor
            // that single-goal A* would pop first for this destination.
            let mut choices = self.prev[j];
            let mut best = None;
            while choices != 0 {
                let (dx, dy) = DIR[choices.trailing_zeros() as usize];
                choices &= choices - 1;
                let i = j.wrapping_add_signed(-(dy * g.width as isize + dx));
                let key = (self.dist[i] + g.heuristic(i, end), self.dist[i], i);
                if best.is_none_or(|b| key < b) {
                    best = Some(key);
                }
            }
            j = best?.2;
            if j != self.start {
                path.push(g.point(j));
            }
        }
        path.reverse();
        Some(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reused_frontier_matches_single_goal_ties() {
        let width = 7;
        let n = width * width;
        let mut g = Grid {
            width,
            offset: (0, 0),
            origin: V::default(),
            spacing: 8.,
            edges: vec![0; n],
            heights: (0..n).map(|i| (i % 5) as f32).collect(),
            steep: vec![false; n],
        };
        for (i, edge) in g.edges.iter_mut().enumerate() {
            for (k, (dx, dy)) in DIR.into_iter().enumerate() {
                if (i % width).wrapping_add_signed(dx) < width
                    && (i / width).wrapping_add_signed(dy) < width
                {
                    *edge |= 1 << k;
                }
            }
        }
        let mut search = Search::default();
        for start in 0..n {
            for j in 0..n {
                let end = (j * 17) % n;
                let (a, b) = (g.point(start), g.point(end));
                assert_eq!(search.route(&g, a, b), g.route(a, b), "{start} to {end}");
            }
        }
    }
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
        let mut search = Search::default();
        for x in [0., 8., 16., 0.] {
            let from = V::default();
            let end = V(x, 0., 0.);
            assert_eq!(search.route(&grid, from, end), grid.route(from, end));
        }
        let reverse = V(16., 0., 0.);
        assert_eq!(
            search.route(&grid, reverse, V::default()),
            grid.route(reverse, V::default())
        );
        *data.last_mut().unwrap() = 2;
        assert!(read(&data).is_err());
        *data.last_mut().unwrap() = 38;
        assert!(read(&data).is_err());
        data.pop();
        assert!(read(&data).is_err());
    }
}
