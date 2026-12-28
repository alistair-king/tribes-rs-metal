//! How players hold their back, head and hands while they look up and down.
//! Follows the original program, see `docs/original-executable.md`.
use super::collision::minus;
use crate::{
    matrix::{self, Transform, Vector},
    model::Model,
};

/// Nodes of the shape: the lower end of the back, and the middle of the body.
const BACK: &str = "lowerback";
const MIDDLE: &str = "dummyalways root";
/// The back has its own x axis ahead.
const UPRIGHT: f32 = std::f32::consts::FRAC_PI_2;
/// Which part of `looks` a radian up is, with straight ahead in the middle.
const LOOK: f32 = 0.651_088_4;
/// The nodes that count without a picture.
const HANDS: &str = "dummy hand";
const EYES: &str = "dummy eye";
/// How many angles to remember.
const ANGLES: usize = 17;

/// The animation for looking up and down, and where in it an angle is.
pub(super) fn looks(model: &Model, is_crouching: bool, pitch: f32) -> Option<(usize, f32)> {
    let crouches = is_crouching.then(|| model.find_sequence("crouch looks"));
    let found = crouches.flatten().or_else(|| model.find_sequence("looks"));
    found.map(|i| (i, (0.5 - pitch * LOOK).clamp(0., 1.)))
}
/// The back stands upright while the player looks somewhere, whatever the hips
/// do. For the player inside it also stays in the middle.
pub(super) fn straighten(model: &Model, nodes: &mut [Transform], is_inside: bool) {
    let mut names = model.nodes.iter().map(|node| &node.name);
    let middle = names.position(|name| name.starts_with(MIDDLE));
    let middle = middle.map(|i| [0., 0., nodes[i].position[2]]);
    let hips = nodes.to_vec();
    let mut changes: Vec<Option<Transform>> = vec![None; nodes.len()];
    for (i, node) in model.nodes.iter().enumerate() {
        let Some(parent) = node.parent else { continue };
        changes[i] = changes[parent];
        if node.name.starts_with(BACK) {
            let hip = hips[parent];
            let upright = matrix::from_euler([0., 0., UPRIGHT]);
            let rotation = matrix::multiply(upright, matrix::transpose(hip.rotation));
            let position = middle.filter(|_| is_inside).unwrap_or(hip.position);
            changes[i] = Some(Transform {
                position: minus(position, matrix::apply(rotation, hip.position)),
                rotation,
            });
        }
        if let Some(change) = changes[i] {
            nodes[i] = change.then(nodes[i]);
        }
    }
}

/// Where the hand and the eyes are at each angle.
#[derive(Clone)]
pub(super) struct Posture([[Vector; 2]; ANGLES]);
impl Posture {
    /// Standing or crouching. Only players have one.
    pub fn of(model: &Model, is_crouching: bool) -> Option<Self> {
        let find = |start: &str| {
            let mut names = model.nodes.iter().map(|node| &node.name);
            names.position(|name| name.starts_with(start))
        };
        let nodes = [find(HANDS)?, find(EYES)?];
        let (looks, _) = looks(model, is_crouching, 0.)?;
        let body = if is_crouching { "crouch root" } else { "root" };
        let body = model.find_sequence(body)?;
        Some(Self(std::array::from_fn(|i| {
            let part = i as f32 / (ANGLES - 1) as f32;
            let mut pose = model.pose(&[(body, 1.), (looks, part)]).nodes;
            straighten(model, &mut pose, true);
            nodes.map(|node| pose[node].position)
        })))
    }
    fn at(&self, pitch: f32, which: usize) -> Vector {
        let at = (0.5 - pitch * LOOK).clamp(0., 1.) * (ANGLES - 1) as f32;
        let i = (at as usize).min(ANGLES - 2);
        let [a, b] = [i, i + 1].map(|i| self.0[i][which]);
        matrix::add(a, minus(b, a).map(|n| n * (at - i as f32)))
    }
    pub fn hand(&self, pitch: f32) -> Vector {
        self.at(pitch, 0)
    }
    pub fn eye(&self, pitch: f32) -> Vector {
        self.at(pitch, 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::first::tests;

    /// Upright and looking ahead, the hand points ahead, whatever the hips do.
    #[test]
    #[ignore = "requires the first game"]
    fn hands_point_where_players_look() {
        let shapes = &tests::volumes()["entities.vol"];
        for armor in ["larmor", "marmor", "harmor", "lfemale", "mfemale"] {
            let model = Model::read(&shapes[&format!("{armor}.dts")]).unwrap();
            let hand = model.nodes.iter();
            let hand = { hand }
                .position(|node| node.name.starts_with(HANDS))
                .unwrap();
            let run = model.find_sequence("run").unwrap();
            for part in [0., 0.4, 0.8] {
                let mut pose = model.pose(&[(run, part), looks(&model, false, 0.).unwrap()]);
                straighten(&model, &mut pose.nodes, true);
                let ahead = matrix::apply(pose.nodes[hand].rotation, [0., 1., 0.]);
                // The arm of one armor is drawn 9 degrees off.
                assert!(ahead[1] > 0.98, "{armor}: {ahead:?}");
            }
            let stands = Posture::of(&model, false).unwrap();
            assert!(stands.hand(0.5)[2] > stands.hand(-0.5)[2] + 0.2, "{armor}");
            // Only light armor crouches.
            let crouches = Posture::of(&model, true);
            assert_eq!(crouches.is_some(), armor.starts_with('l'), "{armor}");
            if let Some(crouches) = crouches {
                assert!(stands.eye(0.)[2] > crouches.eye(0.)[2] + 0.2, "{armor}");
            }
        }
    }
}
