//! A player who walks through a mission of the first game.
use super::{
    collision::Solids,
    player::{Armor, Move, Player, TICK},
    world::{self, World},
};
use crate::{
    matrix::{self, Vector},
    model::Model,
    vm::{Creation, Objects, Vm},
};
use std::io;

/// What a new player wears in the scripts of the game.
const ARMOR: &str = "larmor";
/// The node of the shape where the eyes are, followed by a number.
pub(super) const EYES: &str = "dummy eye";
/// After a longer pause, the player doesn't catch up.
const MOST_TICKS: f32 = 10.;

pub(super) struct Walker {
    pub player: Player,
    armor: Armor,
    pub solids: Solids,
    gravity: Vector,
    /// From the feet to the eyes.
    pub eyes: f32,
    /// Where the player was one tick earlier, and the time since the last one
    /// in ticks.
    before: Vector,
    part: f32,
}
impl Walker {
    pub fn new(vm: &mut Vm<World>, start: Vector) -> io::Result<Self> {
        let solids = Solids::load(vm)?;
        let missing = |what: &str| crate::invalid(&format!("the game has no {what}"));
        let data = vm.host.find(ARMOR).ok_or_else(|| missing(ARMOR))?;
        let armor = Armor::read(&vm.host, data);
        let file = format!("{}.dts", vm.host.text(data, "shapeFile"));
        let shape = Model::read(&vm.files.read(&file)?)?;
        let mut nodes = shape.nodes.iter();
        let eyes = nodes.position(|node| node.name.starts_with(EYES));
        let eyes = eyes.ok_or_else(|| missing(EYES))?;

        let mut player = Player::new(start, &armor);
        // The scripts decide how fast energy comes back.
        let request = Creation {
            class: "Player",
            name: "",
            parent: None,
            args: &[],
            datablock: false,
        };
        if let Some(id) = World::create(vm, &request) {
            World::set_field(vm, id, "datablock", "", ARMOR);
            vm.call_method(id, "onAdd", &[]);
            player.recharge = vm.host.number(id, world::RECHARGE);
        }
        let land = vm.host.all(&["SimTerrain"]).next();
        let gravity = land.map_or([0.; 3], |id| vm.host.floats(id, "contGravity"));
        Ok(Self {
            player,
            armor,
            solids,
            gravity,
            eyes: shape.pose(&[]).nodes[eyes].position[2],
            before: start,
            part: 0.,
        })
    }
    /// Stand somewhere else.
    pub fn place(&mut self, feet: Vector) {
        self.player.position = feet;
        self.player.velocity = [0.; 3];
        self.before = feet;
    }
    /// Move for a while and look where `turned` says, to the left and up.
    /// Returns where the eyes are.
    pub fn walk(&mut self, seconds: f32, wish: &Move, turned: [f32; 2]) -> Vector {
        self.part = (self.part + seconds / TICK).min(MOST_TICKS);
        while self.part >= 1. {
            self.part -= 1.;
            self.before = self.player.position;
            let turn = std::array::from_fn(|i| turned[i] - self.player.turned[i]);
            let wish = Move { turn, ..*wish };
            let (armor, solids) = (&self.armor, &self.solids);
            self.player.tick(&wish, armor, solids, self.gravity);
        }
        let now = self.player.position;
        let feet: Vector =
            std::array::from_fn(|i| self.before[i] + (now[i] - self.before[i]) * self.part);
        matrix::add(feet, [0., 0., self.eyes])
    }
}
