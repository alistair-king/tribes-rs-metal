//! The server's side of a game with players elsewhere.
mod control;
mod fields;
mod guest;
mod host;
mod news;
mod objects;
mod tape;

pub(super) use guest::{Guest, Sent};
pub(super) use host::{open_port, register};
pub(super) use news::painted;
pub(super) use objects::{packed, Teller};

use super::{Sim, DATABLOCKS};
use crate::{
    engine::vm::Objects,
    network::{
        greeting::PROTOCOL,
        wire::{self, Built},
    },
};
use std::collections::HashMap;

/// The original numbers datablocks from here.
const FIRST_DATABLOCK: u32 = 3;
/// Their numbers have 11 bits.
const DATABLOCK_COUNT: usize = 2048 - FIRST_DATABLOCK as usize;

pub(super) fn datablock_number(class: &str) -> u32 {
    wire::class_number(wire::List::Datablocks, PROTOCOL, class)
}

impl Sim {
    /// Every datablock with the number that messages use for it.
    pub(super) fn numbered_datablocks(&self) -> Vec<(u32, u32)> {
        let group = self.find(DATABLOCKS).expect("a built-in group");
        let sent = |id: &u32| {
            let class = &self.class(*id).name;
            wire::known_class(wire::List::Datablocks, PROTOCOL, class).is_some()
        };
        let ids = self.objects[&group].members.iter().copied().filter(sent);
        (FIRST_DATABLOCK..).zip(ids.take(DATABLOCK_COUNT)).collect()
    }
    /// Everything in the game that messages can describe.
    pub(super) fn sent_objects(&self) -> Vec<u32> {
        let sent = |id: &u32| {
            let class = &self.class(*id).name;
            // Clients never hear of triggers.
            &**class != "Trigger"
                && wire::known_class(wire::List::Objects, PROTOCOL, class).is_some()
        };
        let all = self.objects.iter();
        let mut ids: Vec<_> = all
            .filter(|(_, o)| o.registered)
            .map(|(id, _)| *id)
            .filter(sent)
            .collect();
        ids.sort_unstable();
        ids
    }
    /// The message that describes a datablock.
    pub(super) fn describe_datablock(&self, id: u32, numbers: &HashMap<u32, u32>) -> Built {
        let class = wire::known_class(wire::List::Datablocks, PROTOCOL, &self.class(id).name);
        let class = class.expect("a known class").1;
        let number = |id: u32| numbers.get(&id).copied();
        wire::build(PROTOCOL, class, true, &|ask| {
            self.field_value(id, ask, &number)
        })
    }
}
