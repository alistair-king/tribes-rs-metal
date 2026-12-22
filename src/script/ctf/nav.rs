//! Interior connectivity from the prefix of supplied version 8 terrain navigation files.
//! Indoor portals, terrain adjacency and short links between them.
mod grid;
use super::*;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

struct Input<'a>(&'a [u8]);
impl<'a> Input<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let (s, rest) = self.0.split_at_checked(n).ok_or("short navigation file")?;
        self.0 = rest;
        Ok(s)
    }
    fn word(&mut self) -> Result<usize, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()) as usize)
    }
    fn count(&mut self, stride: usize) -> Result<usize, String> {
        let n = self.word()?;
        if n > 100_000 || n > self.0.len() / stride {
            return Err("invalid navigation count".into());
        }
        Ok(n)
    }
    fn number(&mut self) -> Result<f32, String> {
        let n = f32::from_bits(self.word()? as u32);
        if n.is_finite() && n.abs() < 1e6 {
            Ok(n)
        } else {
            Err("invalid navigation coordinate".into())
        }
    }
    fn point(&mut self) -> Result<V, String> {
        Ok(V(self.number()?, self.number()?, self.number()?))
    }
}
struct Node {
    center: V,
    links: Vec<(usize, V)>,
    bridges: Vec<(usize, V)>,
}
pub(in crate::script) struct Graph {
    nodes: Vec<Node>,
    grid: grid::Grid,
    bridges: Vec<grid::Bridge>,
}
// A missing route can also be a gap in our partial navigation decoder.
// Keep direct travel as the fallback for those endpoints.
pub(in crate::script) fn path_distance(graph: Option<&Graph>, feet: V, target: V) -> f32 {
    let path = graph.and_then(|g| g.route(feet, target));
    length(path, feet, target)
}
fn length(path: Option<Vec<V>>, feet: V, target: V) -> f32 {
    let mut last = feet;
    path.map_or_else(
        || (target - feet).length(),
        |points| {
            points
                .into_iter()
                .map(|p| {
                    let length = (p - last).length();
                    last = p;
                    length
                })
                .sum()
        },
    )
}
#[derive(Clone, Default)]
pub(in crate::script) struct Distances(grid::Search);
impl Distances {
    pub fn distance(
        &mut self,
        graph: Option<&Graph>,
        feet: V,
        target: V,
        direct_fallback: bool,
    ) -> f32 {
        let path = graph.and_then(|g| g.plan(feet, target, Some(&mut self.0), |_, _| true));
        if path.is_none() && !direct_fallback {
            return -1.;
        }
        length(path, feet, target)
    }
}
impl Graph {
    pub fn read(bytes: &[u8], spacing: f32, heights: &[f32]) -> Result<Self, String> {
        let mut input = Input(bytes);
        if input.word()? != 8 {
            return Err("unknown navigation version".into());
        }
        input.take(28)?;
        let count = input.count(60)?;
        let mut links = Vec::with_capacity(count);
        for _ in 0..count {
            input.take(8)?;
            let a = input.word()?;
            input.take(8)?;
            let b = input.word()?;
            let portal = (input.point()? + input.point()?) * 0.5;
            input.point()?;
            links.push((a, b, portal));
        }
        let count = input.count(20)?;
        let mut nodes = Vec::with_capacity(count);
        for _ in 0..count {
            input.take(8)?;
            nodes.push(Node {
                center: input.point()?,
                links: vec![],
                bridges: vec![],
            });
        }
        for (a, b, portal) in links {
            if a >= count || b >= count {
                return Err("bad navigation link".into());
            }
            nodes[a].links.push((b, portal));
            nodes[b].links.push((a, portal));
        }
        let grid = grid::Grid::read(&mut input, count, spacing, heights)?;
        let bridges = grid.bridges(&mut input, &mut nodes)?;
        Ok(Self {
            nodes,
            grid,
            bridges,
        })
    }
    // Inspect the indoor end of the proposed route, in travel order.
    // The nearest portal can be separated from the landing by a wall.
    pub(in crate::script) fn pad_entry(
        &self,
        feet: V,
        pad: V,
        mut clear: impl FnMut(V, V) -> bool,
    ) -> bool {
        if self.grid.vertex(pad).is_some() || self.interior(feet, pad).is_some() {
            return true;
        }
        let Some(mut path) = self.approach(pad, feet, true, |_, _| true) else {
            return true;
        };
        path.pop();
        path.reverse();
        path.windows(2).all(|p| {
            let delta = p[1] - p[0];
            delta.length() > 4. || delta.2.abs() > 2. || clear(p[0], p[1])
        })
    }
    // Rank the mapped transitions between terrain and interior floors.
    pub(in crate::script) fn jet_crossing(
        &self,
        feet: V,
        goal: V,
        exiting: bool,
        mut can_fly: impl FnMut(V, V) -> bool,
    ) -> Option<(V, V)> {
        let mut options = self
            .bridges
            .iter()
            .filter_map(|bridge| {
                let inside = self.nodes[bridge.node].center;
                let (start, end) = if exiting {
                    (inside, bridge.outside)
                } else {
                    (bridge.outside, inside)
                };
                let walk = (feet - start).length();
                let remaining = (goal - end).length();
                let height = (feet.2 - start.2).abs();
                if exiting {
                    if walk > 40. || height > 6. || end.2 > start.2 - 4. {
                        return None;
                    }
                } else if walk > 60. || remaining > 50. || end.2 < goal.2 - 6. || height > 8. {
                    return None;
                }
                Some((walk + (end - start).length() + remaining, start, end))
            })
            .collect::<Vec<_>>();
        options.sort_by_key(|item| item.0.to_bits());
        options.into_iter().take(64).find_map(|(_, start, end)| {
            (can_fly(start, end) && (exiting || self.indoor_path(end, goal, true).is_some()))
                .then_some((start, end))
        })
    }
    pub(in crate::script) fn nearby(&self, feet: V, goal: V) -> Vec<V> {
        let mut nodes = self
            .nodes
            .iter()
            .map(|n| n.center)
            .filter(|p| {
                let delta = *p - feet;
                (0.6..12.).contains(&delta.length()) && delta.2.abs() < 3.
            })
            .collect::<Vec<_>>();
        nodes.sort_by_key(|p| ((*p - feet).length() + (*p - goal).length()).to_bits());
        nodes
    }
    fn nearest(&self, p: V, extended: bool) -> Option<usize> {
        self.nodes
            .iter()
            .enumerate()
            .filter_map(|(i, n)| {
                let d = (p - n.center).length();
                (d <= 10.
                    && (p.2 - n.center.2).abs() < 3.
                    && (!n.links.is_empty() || extended && !n.bridges.is_empty()))
                .then_some((d.to_bits(), i))
            })
            .min()
            .map(|(_, i)| i)
    }
    // Prefer short, level exits. When a portal-only route fails on arrival,
    // also consider a jet approach close to the destination deck. The
    // clearance probe runs in the direction the actor will actually travel.
    fn approach(
        &self,
        inside: V,
        outside: V,
        arriving: bool,
        mut usable: impl FnMut(V, V) -> bool,
    ) -> Option<Vec<V>> {
        let mut candidates = self
            .bridges
            .iter()
            .filter_map(|bridge| {
                let a = self.nodes[bridge.node].center;
                let b = bridge.outside;
                let span = (a - b).length();
                if (a - inside).length() > 80. || span > 25. || (a.2 - b.2).abs() > 12. {
                    return None;
                }
                let cost =
                    (a - inside).length() + span + (b - outside).length() + 2. * (a.2 - b.2).abs();
                Some((cost, a, b))
            })
            .collect::<Vec<_>>();
        for extended in [false, true] {
            if extended && arriving {
                for (cost, a, _) in &mut candidates {
                    *cost += (a.2 - inside.2).abs() * 4.;
                }
            }
            candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
            for &(_, a, b) in candidates
                .iter()
                .filter(|(_, a, b)| extended && arriving || (a.2 - b.2).abs() <= 2.)
                .take(12)
            {
                if let Some(mut path) = self.indoor_path(inside, a, extended) {
                    if !usable(a, b) {
                        continue;
                    }
                    path.push(b);
                    return Some(path);
                }
            }
        }
        None
    }

    pub fn route(&self, from: V, to: V) -> Option<Vec<V>> {
        self.plan(from, to, None, |_, _| true)
    }
    fn plan(
        &self,
        from: V,
        to: V,
        search: Option<&mut grid::Search>,
        mut usable: impl FnMut(V, V) -> bool,
    ) -> Option<Vec<V>> {
        if let Some(path) = self.interior(from, to).or_else(|| {
            // A descent through an open gap can be impossible to reverse under
            // a ceiling. Fall back to the outdoor entrances on a failed climb.
            self.indoor_path(from, to, true).filter(|path| {
                path.windows(2)
                    .all(|p| p[1].2 - p[0].2 <= 4. || usable(p[0], p[1]))
            })
        }) {
            return Some(path);
        }
        let mut path = if self.grid.vertex(from).is_some() {
            vec![]
        } else {
            self.approach(from, to, false, &mut usable)?
        };
        let mut arrival = if self.grid.vertex(to).is_some() {
            vec![]
        } else {
            self.approach(to, from, true, |a, b| usable(b, a))?
        };
        let enter = arrival.pop().unwrap_or(to);
        let leave = path.last().copied().unwrap_or(from);
        path.extend(match search {
            Some(s) => s.route(&self.grid, leave, enter)?,
            None => self.grid.route(leave, enter)?,
        });
        if !arrival.is_empty() {
            path.extend(arrival.into_iter().rev());
            path.push(to);
        }
        Some(path)
    }
    // Costs are nonnegative and finite, so their IEEE bit ordering is monotonic.
    fn interior(&self, from: V, to: V) -> Option<Vec<V>> {
        self.indoor_path(from, to, false)
    }
    fn indoor_path(&self, from: V, to: V, extended: bool) -> Option<Vec<V>> {
        let start = self.nearest(from, extended)?;
        let end = self.nearest(to, extended)?;
        let mut dist = vec![f32::INFINITY; self.nodes.len()];
        let mut prev: Vec<Option<(usize, V, bool)>> = vec![None; self.nodes.len()];
        let mut pending = BinaryHeap::new();
        dist[start] = 0.;
        pending.push(Reverse((0, start)));
        while let Some(Reverse((bits, i))) = pending.pop() {
            if dist[i].to_bits() != bits {
                continue;
            }
            if i == end {
                let mut path = vec![to];
                let mut cursor = i;
                while let Some((parent, portal, bridge)) = prev[cursor] {
                    path.push(portal);
                    if bridge {
                        path.push(self.nodes[parent].center);
                    }
                    cursor = parent;
                }
                path.reverse();
                return Some(path);
            }
            let node = &self.nodes[i];
            // Prefer authored portal crossings. Extra links have no portal,
            // so visit both centres (also on reversed approaches) and
            // charge twice their span as a heuristic for jumping.
            let extra: &[_] = if extended { &node.bridges } else { &[] };
            for (k, &(j, portal)) in node.links.iter().chain(extra).enumerate() {
                let cost = dist[i]
                    + (node.center - portal).length()
                    + (portal - self.nodes[j].center).length()
                    + if k >= node.links.len() {
                        (node.center - portal).length()
                    } else {
                        0.
                    };
                if cost < dist[j] {
                    dist[j] = cost;
                    prev[j] = Some((i, portal, k >= node.links.len()));
                    pending.push(Reverse((cost.to_bits(), j)));
                }
            }
        }
        None
    }
}

#[derive(Clone, Default)]
pub(in crate::script) struct Route {
    destination: Option<V>,
    origin: V,
    points: Vec<V>,
}
impl Route {
    pub fn steer(
        &mut self,
        g: &Graph,
        actor: crate::targets::Actor,
        goal: (V, f32),
        world: &crate::collision::World,
        damage: &crate::targets::Damage,
    ) -> (V, f32) {
        let feet = actor.center - V(0., 0., actor.half.2);
        // Retry when entering an interior after a direct approach or a displacement.
        if self.destination != Some(goal.0)
            || (self.points.is_empty()
                && (feet - self.origin).length() > 8.
                && (feet - goal.0).length() > 10.)
            || (feet - self.origin).length() > 8.
                && self
                    .points
                    .last()
                    .is_some_and(|p| (*p - feet).length() > 25.)
        {
            self.origin = feet;
            self.destination = Some(goal.0);
            let mut remaining = 14;
            self.points = g
                .plan(feet, goal.0, None, |a, b| {
                    if remaining == 0 {
                        return false;
                    }
                    remaining -= 1;
                    crate::targets::can_cross(world, damage, actor.armour, a, b)
                })
                .unwrap_or_default();
            self.points.pop();
            self.points.reverse();
        }
        while let Some(p) = self.points.last() {
            let delta = *p - feet;
            if delta.0.hypot(delta.1)
                > if g.grid.vertex(*p).is_some() {
                    1.0
                } else {
                    0.4
                }
            {
                return (*p, 0.2);
            }
            self.points.pop();
        }
        goal
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn truncated_and_invalid_graphs() {
        let mut bytes = vec![0; 36];
        bytes[0] = 8;
        assert!(Graph::read(&bytes, 8., &[]).is_err());
        bytes[32] = 1;
        bytes.resize(100, 0);
        assert!(Graph::read(&bytes, 8., &[]).is_err());
        bytes[96] = 1;
        bytes.resize(120, 0);
        bytes[44] = 1;
        assert!(Graph::read(&bytes, 8., &[]).is_err());
        bytes[44] = 0;
        bytes[108..112].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(Graph::read(&bytes, 8., &[]).is_err());
    }
    #[ignore = "requires local installer"]
    #[test]
    fn ctf_nav() {
        let (inv, settings) = crate::Inventory::load_game(Path::new(crate::INSTALLER)).unwrap();
        let t = inv.terrain("katabatic").unwrap();
        let g = Graph::read(&inv.resources["terrains/katabatic.nav"], 8., &t.heights).unwrap();
        assert_eq!(g.nodes.len(), 2307);
        assert_eq!(g.bridges.len(), 5020);
        assert_eq!(g.nodes.iter().map(|n| n.links.len()).sum::<usize>(), 5184);
        let a = V(323.373, -173.553, 96.6452);
        let b = V(-578.317, 384.576, 90.1702);
        assert!(g.interior(a, b).is_none());
        assert!(g.route(a, b).unwrap().len() > 100);
        let start = g.nodes[1759].center;
        let path = g.route(start, a).unwrap();
        assert!(path.len() > 2);
        assert_eq!(path.last(), Some(&a));

        let mut mesh = inv.interiors(&t.instances).unwrap();
        inv.append_shapes(&mut mesh, &t.fixtures).unwrap();
        let world = crate::collision::World::new(&t, &mesh, &settings.ground);
        let ground = |x| world.cast(V(-96., x, 400.), V(0., 0., -500.)).unwrap();
        let begin = ground(0.);
        let finish = ground(96.);
        let path = g.route(begin, finish).unwrap();
        assert!(path.iter().any(|p| p.0 != -96.), "{path:?}");
        let mut route = Route::default();
        let mut range = crate::targets::Range::default();
        assert!(range.place(
            &world,
            &settings.damage,
            begin + V(0., 0., 5.),
            V(0., 0., -1.),
            0
        ));
        for _ in 0..3 {
            range.cycle_practice(true);
        }
        for _ in 0..1900 {
            let actor = range.roster().next().unwrap();
            let point = route.steer(&g, actor, (finish, 0.25), &world, &settings.damage);
            range.follow_goals(|_| Some(point));
            range.tick(&world, 0.008);
        }
        let end = range.roster().next().unwrap().center;
        assert!(
            (end.0 - finish.0).hypot(end.1 - finish.1) < 0.3,
            "{begin:?} to {finish:?} ended {end:?} path {path:?}"
        );
        let rigs = std::sync::Arc::new(inv.armour(&settings).unwrap().map(|a| a.aim));
        for (start, team, home, full) in [
            (start, 1, a, true),
            (g.nodes[675].center, 2, b, true),
            (V(296., -136., 95.84375), 2, b, false),
            (V(-544., 384., 88.34375), 1, a, false),
        ] {
            let mut live = t.ctf.clone().unwrap();
            let mut c = crate::combat::Combat::new(Default::default(), settings.clone());
            c.range.rigs = Some(rigs.clone());
            assert!(c.range.place_on_team(
                &world,
                &c.settings.damage,
                start + V(0., 0., 4.2),
                V(0., 0., -1.),
                0,
                team
            ));
            for _ in 0..3 {
                c.range.cycle_practice(true);
            }
            let mut goals = vec![];
            let mut radio = false;

            for _ in 0..if full { 32000 } else { 2200 } {
                if let Some(n) = live
                    .tick(&c, &world, (a + b) * 0.5, V::default(), false, 8)
                    .unwrap()
                {
                    if n.line.contains("I'll go for the enemy flag.") {
                        assert_eq!(n.sound.as_deref(), Some("voice/male1/slf.att.flag.wav"));
                        radio = true;
                    }
                }
                let goal = live.steer(0, &world, &settings.damage);
                if goals.last() != Some(&goal) {
                    goals.push(goal);
                }
                if live.goal(0) == Some((home, 0.25)) {
                    break;
                }
                c.range.follow_goals(|_| goal);
                c.range.tick(&world, 0.008);
            }
            assert_ne!(goals[0], Some((if team == 2 { a } else { b }, 0.25)));
            assert!(goals.len() > 2, "{goals:?}");
            assert_eq!(
                live.goal(0),
                Some((home, 0.25)),
                "{:?} last {:?}",
                goals.last(),
                c.range.roster().next().unwrap().center
            );
            if full {
                assert_eq!(radio, team == 1);
                let mut jets = false;
                let mut released = false;
                let mut expired = false;
                for _ in 0..32000 {
                    let goal = live.steer(0, &world, &settings.damage);
                    c.range.follow_goals(|_| goal);
                    c.range.tick(&world, 0.008);
                    if !expired && (c.range.jetting(0) || jets) {
                        let frame = c.range.render(settings.jets.as_deref());
                        let plume = frame.jets[0][0];
                        if c.range.jetting(0) {
                            assert!(frame.poses[0].count > 0);
                            let [x, y, z, count] = plume[0];
                            assert!(count > 0. && plume[1][3] > 0.);
                            let center = c.range.roster().next().unwrap().center;
                            assert!((V(x, y, z) - center).length() < 2.);
                            assert_eq!(plume[2][3], 0.);
                            jets |= c.range.energy_fraction(0) < 0.99;
                        } else if plume[0][3] > 0. {
                            assert!(plume[2][3] > 0.);
                            released = true;
                        } else {
                            expired = true;
                        }
                    }
                    live.tick(&c, &world, (a + b) * 0.5, V::default(), false, 8)
                        .unwrap();
                    if live.captured(team) {
                        break;
                    }
                }
                assert!(jets && released && expired);
                assert!(
                    live.captured(team),
                    "team {team} at {:?} goal {:?}",
                    c.range.roster().next().unwrap().center,
                    live.steer(0, &world, &settings.damage)
                );
            }
        }
    }
}
