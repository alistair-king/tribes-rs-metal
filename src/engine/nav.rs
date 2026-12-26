//! Ways through a mission for computer players, from the `.nav` file beside
//! each terrain. Rooms and square patches of terrain are flat cells. A door
//! joins two cells that touch. A leap joins cells with a gap or a step
//! between them.
use crate::collision::V;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap, HashSet},
};

const VERSION: u32 = 8;
/// More than any mission has of anything.
const MOST: usize = 200_000;
/// Points along one side of the terrain, which repeats.
const TERRAIN: usize = 256;
/// Neighbours by bit of a point's links.
const AROUND: [(isize, isize); 8] = [
    (-1, -1),
    (0, -1),
    (-1, 0),
    (1, -1),
    (-1, 1),
    (1, 0),
    (0, 1),
    (1, 1),
];
/// Bits of a leap.
const JETS: u8 = 1;
/// It changes a border between two patches instead of adding a leap.
const BORDER: u8 = 4;
const ONE_WAY: u8 = 8;
/// Heights to clear are in eighths of a metre.
const HEIGHT_STEP: f32 = 0.125;
/// How far to look for the nearest cell.
const REACH: f32 = 12.;
/// A leap up by less than this is a step.
const STEP: f32 = 0.5;
/// A gap this wide is more than a step.
const PIT: f32 = 2.;
/// Half the width of a wide player.
const SHOULDER: f32 = 0.8;
/// Passes that straighten a path.
const PASSES: usize = 24;
/// Metres from the middle of a cell to the places that are tried in it.
const SPREAD: [f32; 2] = [2., 8.];
/// Searches worth keeping.
const KEPT: usize = 24;
const NO_CELL: u32 = u32::MAX;

struct Input<'a>(&'a [u8]);
impl<'a> Input<'a> {
    fn take(&mut self, count: usize, size: usize) -> Result<&'a [u8], String> {
        let bytes = count.checked_mul(size).filter(|_| count <= MOST);
        let parts = bytes.and_then(|n| self.0.split_at_checked(n));
        let (taken, rest) = parts.ok_or("the file is cut short")?;
        self.0 = rest;
        Ok(taken)
    }
    fn word(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(1, 4)?.try_into().unwrap()))
    }
    fn number(&mut self) -> Result<f32, String> {
        let n = f32::from_bits(self.word()?);
        if n.abs() < 1e6 {
            Ok(n)
        } else {
            Err("a coordinate is out of range".into())
        }
    }
    fn point(&mut self) -> Result<V, String> {
        Ok(V(self.number()?, self.number()?, self.number()?))
    }
    /// A list with its length in front.
    fn list(&mut self, size: usize) -> Result<&'a [u8], String> {
        let count = self.word()? as usize;
        self.take(count, size)
    }
    fn expect(&mut self, count: usize) -> Result<(), String> {
        if self.word()? as usize == count {
            Ok(())
        } else {
            Err("two lists differ in length".into())
        }
    }
}
fn half(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

struct Room {
    /// On the floor.
    center: V,
    /// A normal that points outside and an offset. The floor is one too.
    walls: Vec<(V, f32)>,
}

impl Room {
    /// The walls without floor and ceiling.
    fn sides(&self) -> impl Iterator<Item = (V, f32)> + '_ {
        let sides = self.walls.iter().copied();
        sides.filter(|(normal, _)| normal.2.abs() < 0.9)
    }
    /// The nearest point on the floor, not too close to a wall.
    fn clamp(&self, p: V) -> V {
        let mut place = V(p.0, p.1, self.center.2);
        for _ in 0..PASSES {
            for (normal, offset) in self.sides() {
                // Narrow rooms leave less space.
                let room = -(self.center.dot(normal) + offset);
                let out = place.dot(normal) + offset + SHOULDER.min(room);
                if out > 0. {
                    place = place - normal * out;
                }
            }
        }
        V(place.0, place.1, self.center.2)
    }
}
/// Squares of terrain that one can walk straight across.
struct Patch {
    low: (usize, usize),
    /// Points along one side.
    side: usize,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Link {
    /// Through anywhere between two points.
    Door { ends: [V; 2], jets: bool },
    /// From one point to another, `over` something this high.
    Leap { ends: [V; 2], jets: bool, over: f32 },
}
struct Edge {
    to: u32,
    link: Link,
}
/// One point of a path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Way {
    pub point: V,
    /// Fly here from the point before.
    pub jets: bool,
    /// Rise this far above the higher end first.
    pub over: f32,
}

pub(super) struct Graph {
    rooms: Vec<Room>,
    patches: Vec<Patch>,
    edges: Vec<Vec<Edge>>,
    /// The patch of each point of the grid.
    owner: Vec<u32>,
    heights: Vec<f32>,
    width: usize,
    origin: V,
    spacing: f32,
}

/// The nearest point on a line between two points.
fn nearest(p: V, [a, b]: [V; 2]) -> V {
    let along = b - a;
    let part = (p - a).dot(along) / along.dot(along).max(1e-9);
    a + along * part.clamp(0., 1.)
}
fn flat(p: V) -> V {
    V(p.0, p.1, 0.)
}
/// Metres that a leap is worth. The original counts the energy for it.
fn effort(from: V, to: V) -> f32 {
    let rise = (to.2 - from.2).max(0.);
    flat(to - from).length() * 1.28 + 2. + rise
}

impl Graph {
    /// Patches come before rooms in the numbering of cells, as in the file.
    pub fn read(bytes: &[u8], spacing: f32, terrain: &[f32]) -> Result<Self, String> {
        if terrain.len() != TERRAIN * TERRAIN {
            return Err("the terrain has no heights".into());
        }
        let mut input = Input(bytes);
        if input.word()? != VERSION {
            return Err("this version is unknown".into());
        }
        input.take(7, 4)?;
        let mut doors = Vec::new();
        for _ in 0..input.word()? {
            input.take(2, 4)?;
            let from = input.word()?;
            input.take(2, 4)?;
            let to = input.word()?;
            let ends = [input.point()?, input.point()?];
            input.point()?;
            doors.push((from, to, ends));
        }
        let mut rooms = Vec::new();
        for _ in 0..input.word()? {
            input.take(2, 4)?;
            let center = input.point()?;
            rooms.push(Room {
                center,
                walls: Vec::new(),
            });
        }
        let volumes = input.list(8)?;
        let mut planes = Vec::new();
        for _ in 0..input.word()? {
            planes.push((input.point()?, input.number()?));
        }
        for (room, volume) in rooms.iter_mut().zip(volumes.as_chunks::<8>().0) {
            let at = |i: usize| u32::from_le_bytes(volume[i..i + 4].try_into().unwrap()) as usize;
            let walls = planes.get(at(4)..at(4).saturating_add(at(0)));
            room.walls = walls.ok_or("a room has unknown walls")?.to_vec();
        }
        if input.word()? != 0 {
            return Err("an unknown part is present".into());
        }

        let count = input.word()? as usize;
        let origin = input.point()?;
        let mut corner = || input.word().map(|word| word as i32);
        let (left, bottom, width, height) = (corner()?, corner()?, corner()?, corner()?);
        input.take(2, 4)?;
        let width = width as usize;
        if width == 0 || width.checked_mul(height as usize) != Some(count) || count > MOST {
            return Err("the grid has a wrong size".into());
        }
        let row = |i: usize| {
            let wrap = |start: i32, by: usize| (start as isize + by as isize) as usize % TERRAIN;
            wrap(left, i % width) + TERRAIN * wrap(bottom, i / width)
        };
        let heights: Vec<f32> = (0..count).map(|i| terrain[row(i)]).collect();
        input.expect(count)?;
        input.take(count, 1)?;
        input.expect(count)?;
        let links = input.take(count, 1)?;
        for size in [4, 2] {
            input.expect(count)?;
            input.take(count, size)?;
        }
        let mut graph = Self {
            rooms,
            patches: Vec::new(),
            edges: Vec::new(),
            owner: vec![NO_CELL; count],
            heights,
            width,
            origin: origin + V(left as f32, bottom as f32, 0.) * spacing,
            spacing,
        };
        for bytes in input.list(8)?.as_chunks::<8>().0 {
            let level = u32::from_le_bytes(bytes[..4].try_into().unwrap());
            let place = |at: usize, first: i32| i32::from(half(bytes, at) as i16) - first;
            let (x, y) = (place(4, left) as usize, place(6, bottom) as usize);
            let side = 1usize << level.min(8);
            if x.saturating_add(side) > width || y.saturating_add(side) > height as usize {
                return Err("a patch lies outside the grid".into());
            }
            for i in 0..side * side {
                let at = (y + i / side) * width + x + i % side;
                graph.owner[at] = graph.patches.len() as u32;
            }
            graph.patches.push(Patch { low: (x, y), side });
        }
        let first = graph.patches.len() as u32;
        let cells = graph.patches.len() + graph.rooms.len();
        graph.edges.resize_with(cells, Vec::new);
        for (a, b, ends) in doors {
            let link = Link::Door { ends, jets: false };
            let (a, b) = (a.saturating_add(first), b.saturating_add(first));
            if a.max(b) as usize >= cells {
                return Err("a door leads nowhere".into());
            }
            graph.edges[a as usize].push(Edge { to: b, link });
            graph.edges[b as usize].push(Edge { to: a, link });
        }
        graph.join_patches(links);
        for leap in input.list(6)?.as_chunks::<6>().0 {
            let (a, b) = (u32::from(half(leap, 0)), u32::from(half(leap, 2)));
            if a.max(b) as usize >= cells {
                return Err("a leap leads nowhere".into());
            }
            graph.add_leap(a, b, f32::from(leap[4]) * HEIGHT_STEP, leap[5]);
        }
        Ok(graph)
    }
    fn at(&self, x: usize, y: usize) -> V {
        let place = self.origin + V(x as f32, y as f32, 0.) * self.spacing;
        V(place.0, place.1, self.heights[y * self.width + x])
    }
    /// Doors between patches with linked points.
    fn join_patches(&mut self, links: &[u8]) {
        let mut sides: BTreeMap<(u32, u32), Vec<(bool, V)>> = BTreeMap::new();
        for (i, links) in links.iter().enumerate() {
            for (bit, (dx, dy)) in AROUND.into_iter().enumerate() {
                let (x, y) = (i % self.width, i / self.width);
                let (other, up) = (x.wrapping_add_signed(dx), y.wrapping_add_signed(dy));
                let there = up.wrapping_mul(self.width).wrapping_add(other);
                let outside = other >= self.width || there >= self.owner.len();
                if links & 1 << bit == 0 || outside {
                    continue;
                }
                let pair = (self.owner[i], self.owner[there]);
                if pair.0 != pair.1 && pair.0.max(pair.1) != NO_CELL {
                    let middle = (self.at(x, y) + self.at(other, up)) * 0.5;
                    let found = sides.entry(pair).or_default();
                    found.push((dx == 0 || dy == 0, middle));
                }
            }
        }
        for ((from, to), points) in sides {
            // A corner only counts for patches that meet nowhere else.
            let straight = points.iter().any(|(straight, _)| *straight);
            let points = points.iter().filter(|(s, _)| *s == straight);
            let points: Vec<V> = points.map(|(_, point)| *point).collect();
            let order = |a: &&V, b: &&V| (a.0 + a.1).total_cmp(&(b.0 + b.1));
            let low = *points.iter().min_by(order).expect("a point");
            let high = *points.iter().max_by(order).expect("a point");
            let link = Link::Door {
                ends: [low, high],
                jets: false,
            };
            self.edges[from as usize].push(Edge { to, link });
        }
    }
    /// The first cell is never the lower one.
    fn add_leap(&mut self, a: u32, b: u32, over: f32, kind: u8) {
        if kind & BORDER != 0 {
            for (from, to, blocked) in [(a, b, false), (b, a, kind & ONE_WAY != 0)] {
                let edges = &mut self.edges[from as usize];
                edges.retain(|edge| edge.to != to || !blocked);
                for edge in edges.iter_mut().filter(|edge| edge.to == to) {
                    if let Link::Door { jets, .. } = &mut edge.link {
                        *jets = true;
                    }
                }
            }
            return;
        }
        let near = |from: u32, to: u32| self.clamp(from, self.center(to));
        let mut start = near(a, b);
        let mut end = self.clamp(b, start);
        if flat(end - start).length() < SHOULDER {
            // One above the other.
            (start, end) = (self.center(a), self.center(b));
        }
        for (from, to, ends) in [(a, b, [start, end]), (b, a, [end, start])] {
            let rise = ends[1].2 - ends[0].2;
            // Rooms on one level with a pit between them.
            let pit = self.is_indoor(a)
                && self.is_indoor(b)
                && rise > -STEP
                && flat(ends[1] - ends[0]).length() > PIT;
            let jets = kind & JETS != 0 || over > 0. || rise > STEP || pit;
            let link = Link::Leap { ends, jets, over };
            self.edges[from as usize].push(Edge { to, link });
        }
    }

    pub fn center(&self, cell: u32) -> V {
        let Some(patch) = self.patches.get(cell as usize) else {
            return self.rooms[cell as usize - self.patches.len()].center;
        };
        let middle = (patch.side - 1) as f32 * 0.5;
        let place = V(
            self.origin.0 + (patch.low.0 as f32 + middle) * self.spacing,
            self.origin.1 + (patch.low.1 as f32 + middle) * self.spacing,
            0.,
        );
        V(place.0, place.1, self.height(place))
    }
    /// The point of a cell nearest to another.
    fn clamp(&self, cell: u32, p: V) -> V {
        let Some(patch) = self.patches.get(cell as usize) else {
            return self.rooms[cell as usize - self.patches.len()].clamp(p);
        };
        let within = |at: f32, origin: f32, low: usize| {
            let low = origin + low as f32 * self.spacing;
            at.clamp(low, low + (patch.side - 1) as f32 * self.spacing)
        };
        let place = V(
            within(p.0, self.origin.0, patch.low.0),
            within(p.1, self.origin.1, patch.low.1),
            0.,
        );
        V(place.0, place.1, self.height(place))
    }
    /// Places all over a cell, its middle first.
    pub fn places(&self, cell: u32) -> Vec<V> {
        let middle = self.center(cell);
        let mut places = vec![middle];
        for far in SPREAD {
            for (x, y) in AROUND {
                let place = self.clamp(cell, middle + V(x as f32, y as f32, 0.) * far);
                if places.iter().all(|other| (*other - place).length() > 0.5) {
                    places.push(place);
                }
            }
        }
        places
    }
    pub fn is_indoor(&self, cell: u32) -> bool {
        cell as usize >= self.patches.len()
    }
    pub fn cells(&self) -> u32 {
        self.edges.len() as u32
    }
    /// The nearest point of the grid.
    fn square(&self, p: V) -> Option<(usize, usize)> {
        let at = (p - self.origin) * (1. / self.spacing);
        let (x, y) = (at.0.round(), at.1.round());
        let rows = self.owner.len() / self.width;
        let inside = x >= 0. && y >= 0. && x < self.width as f32 && y < rows as f32;
        inside.then_some((x as usize, y as usize))
    }
    /// How high the terrain is, between the points around.
    fn height(&self, p: V) -> f32 {
        let at = (p - self.origin) * (1. / self.spacing);
        let rows = self.owner.len() / self.width;
        let x = at.0.clamp(0., (self.width - 1) as f32);
        let y = at.1.clamp(0., (rows - 1) as f32);
        let (left, low) = (x.floor(), y.floor());
        let (i, j) = (left as usize, low as usize);
        let get =
            |x: usize, y: usize| self.heights[y.min(rows - 1) * self.width + x.min(self.width - 1)];
        let mix = |a: f32, b: f32, part: f32| a + (b - a) * part;
        mix(
            mix(get(i, j), get(i + 1, j), x - left),
            mix(get(i, j + 1), get(i + 1, j + 1), x - left),
            y - low,
        )
    }
    /// The cell that a place is in or above, or the nearest one within reach.
    pub fn locate(&self, p: V) -> Option<u32> {
        let mut best: Option<(f32, u32)> = None;
        // A cell far below counts less than one that is a step aside.
        let mut offer = |aside: f32, floor: f32, cell: u32| {
            let below = (floor - p.2).max(0.);
            let far = aside * 2. + (p.2 - floor).max(0.) + below * 3.;
            if aside + below < REACH && best.is_none_or(|(old, _)| far < old) {
                best = Some((far, cell));
            }
        };
        for (i, room) in self.rooms.iter().enumerate() {
            let aside = room.sides().map(|(normal, offset)| p.dot(normal) + offset);
            let cell = (self.patches.len() + i) as u32;
            offer(aside.fold(0., f32::max), room.center.2, cell);
        }
        if let Some((x, y)) = self.square(p) {
            let around = (REACH / self.spacing).ceil() as usize;
            let rows = self.owner.len() / self.width;
            for j in y.saturating_sub(around)..(y + around + 1).min(rows) {
                for i in x.saturating_sub(around)..(x + around + 1).min(self.width) {
                    let owner = self.owner[j * self.width + i];
                    if owner != NO_CELL {
                        let gap = flat(self.at(i, j) - p).length();
                        let here = (i, j) == (x, y);
                        let height = if here {
                            self.height(p)
                        } else {
                            self.at(i, j).2
                        };
                        offer(if here { 0. } else { gap }, height, owner);
                    }
                }
            }
        }
        best.map(|(_, cell)| cell)
    }
    /// Doors that a box covers, as pairs of cells.
    pub fn doors_in(&self, [low, high]: [V; 2]) -> Vec<(u32, u32)> {
        let inside = |p: V| {
            let within = |p: f32, low: f32, high: f32| (low..=high).contains(&p);
            within(p.0, low.0, high.0) && within(p.1, low.1, high.1) && within(p.2, low.2, high.2)
        };
        let mut found = Vec::new();
        for (from, edges) in self.edges.iter().enumerate() {
            for edge in edges {
                let (Link::Door { ends: [a, b], .. } | Link::Leap { ends: [a, b], .. }) = edge.link;
                let steps = 8;
                if (0..=steps).any(|i| inside(a + (b - a) * (i as f32 / steps as f32))) {
                    found.push((from as u32, edge.to));
                }
            }
        }
        found
    }
}

/// Everything reachable from one place, found as far as it was asked for.
struct Search {
    from: V,
    start: u32,
    blocked: Vec<u32>,
    cost: Vec<f32>,
    length: Vec<f32>,
    entry: Vec<V>,
    /// Cell before, and which of its links leads here.
    before: Vec<(u32, u32)>,
    done: Vec<bool>,
    queue: BinaryHeap<Reverse<(u32, u32)>>,
}
/// Recent searches. Bots ask about many places from the same spot.
#[derive(Default)]
pub(super) struct Searches(Vec<Search>);

/// Doors that something closes, each under the number of what closes it.
#[derive(Default)]
pub(super) struct Gates {
    doors: Vec<(u32, HashSet<(u32, u32)>)>,
}
impl Gates {
    pub fn add(&mut self, gate: u32, doors: Vec<(u32, u32)>) {
        self.doors.push((gate, doors.into_iter().collect()));
    }
    pub fn ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.doors.iter().map(|(gate, _)| *gate)
    }
    fn stop(&self, closed: &[u32], pair: (u32, u32)) -> bool {
        let mut doors = self.doors.iter();
        doors.any(|(gate, doors)| closed.contains(gate) && doors.contains(&pair))
    }
}

impl Search {
    fn new(graph: &Graph, from: V, start: u32, blocked: &[u32]) -> Self {
        let cells = graph.edges.len();
        let mut search = Self {
            from,
            start,
            blocked: blocked.to_vec(),
            cost: vec![f32::INFINITY; cells],
            length: vec![0.; cells],
            entry: vec![from; cells],
            before: vec![(NO_CELL, 0); cells],
            done: vec![false; cells],
            queue: BinaryHeap::new(),
        };
        search.cost[start as usize] = 0.;
        search.queue.push(Reverse((0, start)));
        search
    }
    /// Continue until the best way to a cell is known.
    fn reach(&mut self, graph: &Graph, gates: &Gates, end: u32) -> bool {
        while !self.done[end as usize] {
            let Some(Reverse((_, cell))) = self.queue.pop() else {
                return false;
            };
            let i = cell as usize;
            if std::mem::replace(&mut self.done[i], true) {
                continue;
            }
            let here = self.entry[i];
            for (number, edge) in graph.edges[i].iter().enumerate() {
                let to = edge.to as usize;
                if self.done[to] || gates.stop(&self.blocked, (cell, edge.to)) {
                    continue;
                }
                let (entry, length, extra) = match edge.link {
                    Link::Door { ends, jets } => {
                        let door = nearest(here, ends);
                        let way = (door - here).length();
                        let climb = (door.2 - here.2).max(0.);
                        (door, way, if jets { way + climb + 2. } else { climb * 0.5 })
                    }
                    Link::Leap { ends, jets, over } => {
                        let walk = (ends[0] - here).length();
                        let gap = (ends[1] - ends[0]).length();
                        let extra = if jets {
                            effort(ends[0], ends[1]) + over - gap
                        } else {
                            0.
                        };
                        (ends[1], walk + gap, extra)
                    }
                };
                let cost = self.cost[i] + length + extra.max(0.);
                if cost < self.cost[to] {
                    self.cost[to] = cost;
                    self.length[to] = self.length[i] + length;
                    self.entry[to] = entry;
                    self.before[to] = (cell, number as u32);
                    // Costs are not negative, so their bits sort like them.
                    self.queue.push(Reverse((cost.to_bits(), edge.to)));
                }
            }
        }
        true
    }
}

impl Searches {
    fn find(&mut self, graph: &Graph, from: V, blocked: &[u32]) -> Option<&mut Search> {
        let start = graph.locate(from)?;
        let close =
            |s: &Search| s.start == start && (s.from - from).length() < 2. && s.blocked == *blocked;
        let found = self.0.iter().position(close);
        let search = match found {
            Some(i) => self.0.remove(i),
            None => Search::new(graph, from, start, blocked),
        };
        self.0.insert(0, search);
        self.0.truncate(KEPT);
        self.0.first_mut()
    }
    /// How far it is to walk, or nothing if there is no way.
    pub fn distance(
        &mut self,
        graph: &Graph,
        gates: &Gates,
        blocked: &[u32],
        [from, to]: [V; 2],
    ) -> Option<f32> {
        let end = graph.locate(to)?;
        let search = self.find(graph, from, blocked)?;
        let last = |s: &Search| s.length[end as usize] + (to - s.entry[end as usize]).length();
        search
            .reach(graph, gates, end)
            .then(|| last(search).max((to - from).length()))
    }
    /// The links on the way to a place, each with the cells that it joins.
    pub fn route(
        &mut self,
        graph: &Graph,
        gates: &Gates,
        blocked: &[u32],
        [from, to]: [V; 2],
    ) -> Option<Vec<([u32; 2], Link)>> {
        let end = graph.locate(to)?;
        let search = self.find(graph, from, blocked)?;
        if !search.reach(graph, gates, end) {
            return None;
        }
        let mut links = Vec::new();
        let mut cell = end;
        while cell != search.start {
            let (before, number) = search.before[cell as usize];
            links.push((
                [before, cell],
                graph.edges[before as usize][number as usize].link,
            ));
            cell = before;
        }
        links.reverse();
        Some(links)
    }
}

/// The part of a door that leaves room for the shoulders.
fn inner([a, b]: [V; 2]) -> [V; 2] {
    let width = (b - a).length();
    let edge = (b - a) * (SHOULDER.min(width * 0.5) / width.max(1e-3));
    [a + edge, b - edge]
}
/// A path to a place, which is its last point. A tight one cuts corners like a
/// string, the other goes through the middle of every door.
pub(super) fn straighten(from: V, to: V, links: &[Link], tight: bool) -> Vec<Way> {
    let passes = if tight { PASSES } else { 0 };
    let mut doors = Vec::new();
    for link in links {
        match *link {
            Link::Door { ends, jets } => doors.push((inner(ends), jets, 0.)),
            Link::Leap { ends, jets, over } => {
                doors.push(([ends[0]; 2], false, 0.));
                doors.push(([ends[1]; 2], jets, over));
            }
        }
    }
    let middle = |ends: [V; 2]| (ends[0] + ends[1]) * 0.5;
    let mut points: Vec<V> = doors.iter().map(|door| middle(door.0)).collect();
    for _ in 0..passes {
        for i in 0..points.len() {
            let before = if i == 0 { from } else { points[i - 1] };
            let after = points.get(i + 1).copied().unwrap_or(to);
            let [a, b] = doors[i].0;
            // Where the straight line passes, by how far each end is from it.
            let line = flat(after - before);
            let side = |p: V| line.0 * (p.1 - before.1) - line.1 * (p.0 - before.0);
            let (from_a, from_b) = (side(a), side(b));
            points[i] = if from_a * from_b < 0. {
                a + (b - a) * (from_a / (from_a - from_b))
            } else {
                nearest((before + after) * 0.5, [a, b])
            };
        }
    }
    let ways = points.iter().zip(&doors);
    let mut path: Vec<Way> = ways
        .map(|(point, (_, jets, over))| Way {
            point: *point,
            jets: *jets,
            over: *over,
        })
        .collect();
    path.push(Way {
        point: to,
        jets: false,
        over: 0.,
    });
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_files_are_refused() {
        let heights = vec![0.; TERRAIN * TERRAIN];
        let mut bytes = vec![0; 60];
        assert!(Graph::read(&bytes, 8., &heights).is_err());
        bytes[0] = 8;
        for length in [3, 31, 36, 60] {
            assert!(Graph::read(&bytes[..length], 8., &heights).is_err());
        }
        bytes[32] = 255;
        assert!(Graph::read(&bytes, 8., &heights).is_err());
    }
    #[test]
    fn paths_are_pulled_tight() {
        let door = |x: f32| Link::Door {
            ends: [V(x, -5., 0.), V(x, 5., 0.)],
            jets: false,
        };
        let path = straighten(V(0., 0., 0.), V(30., 3., 0.), &[door(10.), door(20.)], true);
        assert_eq!(path.len(), 3);
        assert!((path[0].point.1 - 1.).abs() < 0.1 && (path[1].point.1 - 2.).abs() < 0.1);
        let narrow = Link::Door {
            ends: [V(10., 4., 0.), V(10., 5., 0.)],
            jets: false,
        };
        let path = straighten(V(0., 0., 0.), V(20., 0., 0.), &[narrow], true);
        // Too narrow for the shoulders, so through its middle.
        assert!((path[0].point - V(10., 4.5, 0.)).length() < 0.01);
    }
}
