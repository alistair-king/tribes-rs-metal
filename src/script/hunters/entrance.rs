//! Recover walkable paths between authored entrance markers and the objective
//! when the mission lacks an authored navigation graph.
use crate::collision::{World, UP, V};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
};

// Weighted search on a two-metre grid. Keep separate heights per cell so
// an overhang and the hall beneath it do not collapse into one waypoint.
// Permit one-way drops and stop on open ground with room for a jet climb.
fn path(world: &World, entrance: V, nexus: V, exit: bool) -> Option<Vec<V>> {
    let start = world.cast(entrance + UP * 3., UP * -24.)?;
    let mut nodes = vec![(start, 0., 0)];
    let mut queue = BinaryHeap::from([Reverse((0u32, 0usize))]);
    let mut seen = HashMap::new();
    let key = |p: V| {
        (
            (p.0 * 0.5).round() as i32,
            (p.1 * 0.5).round() as i32,
            (p.2 * 0.5).round() as i32,
        )
    };
    while let Some(Reverse((_, i))) = queue.pop() {
        let (p, d, _) = nodes[i];
        if (exit && (p - nexus).length() < 12. && world.cast(p + UP, UP * 25.).is_none())
            || (!exit
                && (p.0 - nexus.0).hypot(p.1 - nexus.1) < 20.
                && p.2 < nexus.2
                && world.cast(p + UP, UP * (nexus.2 - p.2)).is_none())
        {
            let mut route = vec![];
            let mut j = i;
            loop {
                route.push(nodes[j].0);
                if j == 0 {
                    break;
                }
                j = nodes[j].2;
            }
            route.reverse();
            return Some(route);
        }
        if nodes.len() > 12000 {
            break;
        }
        for (x, y) in [
            (2., 0.),
            (-2., 0.),
            (0., 2.),
            (0., -2.),
            (2., 2.),
            (-2., 2.),
            (-2., -2.),
            (2., -2.),
        ] {
            let q = p + V(x, y, 0.);
            let Some((to, n)) = world.cast_normal(q + UP * 1.8, UP * -45.) else {
                continue;
            };
            if n.2 < 0.65 {
                continue;
            }
            let step = to - p;
            let cost = d + step.length();
            let k = key(to);
            if seen.get(&k).is_some_and(|&old| old <= cost) {
                continue;
            }
            if world.cast(p + UP, V(x, y, step.2.max(0.))).is_some()
                || world.cast(to + UP * 0.1, UP * 2.).is_some()
            {
                continue;
            }
            seen.insert(k, cost);
            let score = cost + 2. * (nexus - to).length() + 4. * (to.2 - nexus.2).max(0.);
            queue.push(Reverse((score.to_bits(), nodes.len())));
            nodes.push((to, cost, i));
        }
    }
    None
}
pub(super) fn routes(world: &World, markers: &[V], nexus: V) -> Vec<Vec<V>> {
    let mut paths: Vec<_> = markers
        .iter()
        .take(8)
        .filter_map(|&p| path(world, p, nexus, false))
        .collect();
    let mut approaches = Vec::new();
    for inside in &paths {
        let entry = inside[0];
        // The marker may be inside a tower. Trace out to open sky, then
        // reverse the path only as far as the first one-way drop. There
        // can be a lower corridor from that level to the same objective.
        for axis in [V(0., 1., 0.), V(1., 0., 0.), V(0., -1., 0.), V(-1., 0., 0.)] {
            if (entry - nexus).dot(axis) < 0. {
                continue;
            }
            let Some(surface) = world.cast(entry + axis * 44. + UP * 20., UP * (-80.)) else {
                continue;
            };
            let Some(mut approach) = path(world, entry, surface, true) else {
                continue;
            };
            approach.reverse();
            if let Some(i) = approach
                .windows(2)
                .position(|pair| pair[1].2 - pair[0].2 > 3.)
            {
                approach.truncate(i + 1);
                let Some(lower) = path(world, approach[i], nexus, false) else {
                    continue;
                };
                approach.extend(lower);
            } else {
                approach.extend_from_slice(inside);
            }
            approaches.push(approach);
        }
    }
    paths.extend(approaches);
    paths
}
#[derive(Default)]
pub(super) struct Descent(Option<(usize, usize)>);
impl Descent {
    pub fn next(&mut self, routes: &[Vec<V>], feet: V, nexus: V) -> Option<V> {
        if self.0.is_none() && feet.2 > nexus.2 + 4. {
            let (idx, route) = routes
                .iter()
                .enumerate()
                .min_by_key(|(_, r)| (r[0] - feet).length().to_bits())?;
            let start = route
                .iter()
                .enumerate()
                .filter(|(_, p)| (**p - feet).length() < 5.)
                .map(|(i, _)| i)
                .next_back()
                .unwrap_or(0);
            self.0 = Some((idx, start));
        }
        let (idx, i) = self.0.as_mut()?;
        let route = &routes[*idx];
        while let Some(&p) = route.get(*i) {
            let d = p - feet;
            if d.0.hypot(d.1) > 1. || d.2.abs() > 2. {
                return Some(p);
            }
            *i += 1;
        }
        None
    }
}
