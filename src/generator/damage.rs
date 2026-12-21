//! Bridge the per-object script state to the power bank and explosion queue.
use super::{Bank, Generator, V};
use crate::settings::static_damage::{Change, Condition, State};

impl Bank {
    pub(crate) fn condition(&self, bit: u8) -> Condition {
        if self.destroyed & bit != 0 {
            Condition::Destroyed
        } else if self.disabled & bit != 0 {
            Condition::Disabled
        } else {
            Condition::Enabled
        }
    }

    pub(super) fn change(
        &mut self,
        g: &Generator,
        bit: u8,
        center: V,
        change: Change,
        time: u32,
    ) -> Result<f32, String> {
        let index = bit.trailing_zeros() as usize;
        let old = self.states[index];
        let condition = self.condition(bit);
        let state = State {
            damage: old.damage,
            energy: g.energy - old.spent,
            condition,
            blast: old.pending,
        };
        // The practice range has no team assignment for mission generators.
        let next = g.rules.update(state, center, None, change, time)?;
        self.disabled &= !bit;
        self.destroyed &= !bit;
        if next.condition != Condition::Enabled {
            self.disabled |= bit;
        }
        if next.condition == Condition::Destroyed {
            self.destroyed |= bit;
        }
        self.states[index] = super::State {
            damage: next.damage,
            spent: if next.condition == Condition::Enabled {
                g.energy - next.energy
            } else {
                g.energy
            },
            pending: next.blast,
        };
        self.recent = bit;
        self.timer = 2.;
        Ok(1. - next.damage / g.maximum)
    }
}
