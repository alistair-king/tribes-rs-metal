//! How a carried shape moves: the sequence that a state names, the flash of a
//! shot, a barrel that spins, and what always runs.
use super::State;
use crate::engine::model::Model;
use std::rc::Rc;

/// The sequences of a state.
#[derive(Default)]
pub(super) struct Moves {
    sequence: Option<usize>,
    /// Which parts show while it flashes. The sequence itself then stands still
    /// at a random moment, so that no two flashes look the same.
    flash: Option<usize>,
    backward: bool,
}
impl Moves {
    /// A name, or `#` and a number from a server.
    pub fn new(shape: Option<&Rc<Model>>, name: &str, flashes: bool, backward: bool) -> Self {
        let Some(shape) = shape.filter(|_| !name.is_empty()) else {
            return Self::default();
        };
        let sequence = match name.strip_prefix('#') {
            Some(number) => number.parse().ok(),
            None => shape.find_sequence(name),
        };
        let sequence = sequence.filter(|i| *i < shape.sequences.len());
        let flash = sequence.filter(|_| flashes);
        let flash = flash.and_then(|i| shape.find_flash(i));
        Self {
            sequence,
            flash,
            backward,
        }
    }
}

#[derive(Clone, Copy)]
struct Thread {
    sequence: usize,
    /// From 0 to 1.
    at: f32,
    /// Of its usual speed.
    pace: f32,
}
#[derive(Default)]
pub(super) struct Motion {
    shape: Option<Rc<Model>>,
    ambient: Option<Thread>,
    spin: Option<Thread>,
    action: Option<Thread>,
    flash: Option<Thread>,
}
impl Motion {
    pub fn new(shape: Option<Rc<Model>>) -> Self {
        let always = |name| {
            let sequence = shape.as_ref()?.find_sequence(name)?;
            Some(Thread {
                sequence,
                at: 0.,
                pace: 1.,
            })
        };
        Self {
            ambient: always("ambient"),
            spin: always("spin"),
            shape,
            ..Self::default()
        }
    }
    /// The image changes to a state. `again` if it was in it already.
    pub fn enter(&mut self, state: &State, again: bool, random: f32) {
        let Some(shape) = self.shape.clone() else {
            return;
        };
        let moves = &state.moves;
        if again {
            if let (Some(action), Some(flash)) = (&mut self.action, &mut self.flash) {
                if moves.flash.is_some() {
                    (action.at, flash.at) = (random, 0.);
                }
            }
            return;
        }
        if let Some(action) = &mut self.action {
            if shape.sequences[action.sequence].cyclic {
                (action.at, action.pace) = (0., 0.);
            }
        }
        if let Some(flash) = &mut self.flash {
            (flash.at, flash.pace) = (0., 0.);
        }
        match &*state.spin {
            "Stop" => self.turn(0.),
            "FullSpeed" => self.turn(1.),
            _ => {}
        }
        let Some(sequence) = moves.sequence else {
            return;
        };
        // As long as the state lasts.
        let length = shape.sequences[sequence].duration;
        let pace = if state.time > 0. {
            length / state.time
        } else {
            1.
        };
        self.action = Some(match (moves.flash, moves.backward) {
            (Some(_), _) => Thread {
                sequence,
                at: random,
                pace: 0.,
            },
            (None, true) => Thread {
                sequence,
                at: 1.,
                pace: -pace,
            },
            (None, false) => Thread {
                sequence,
                at: 0.,
                pace,
            },
        });
        if let Some(sequence) = moves.flash {
            self.flash = Some(Thread {
                sequence,
                at: 0.,
                pace,
            });
        }
    }
    fn turn(&mut self, pace: f32) {
        if let Some(spin) = &mut self.spin {
            spin.pace = pace;
        }
    }
    /// `left` is how long the state still lasts.
    pub fn advance(&mut self, state: &State, left: f32, seconds: f32) {
        let share = (left / state.time.max(1e-3)).clamp(0., 1.);
        match &*state.spin {
            "SpinUp" => self.turn(1. - share),
            "SpinDown" => self.turn(share),
            _ => {}
        }
        let Some(shape) = &self.shape else {
            return;
        };
        let threads = [
            &mut self.ambient,
            &mut self.spin,
            &mut self.action,
            &mut self.flash,
        ];
        for thread in threads.into_iter().flatten() {
            let sequence = &shape.sequences[thread.sequence];
            let at = thread.at + thread.pace * seconds / sequence.duration.max(1e-3);
            thread.at = if sequence.cyclic {
                at.rem_euclid(1.)
            } else {
                at.clamp(0., 1.)
            };
        }
    }
    /// Sequences and where they are.
    pub fn running(&self) -> Vec<(usize, f32)> {
        let threads = [self.ambient, self.spin, self.action, self.flash];
        let threads = threads.into_iter().flatten();
        threads.map(|t| (t.sequence, t.at)).collect()
    }
}
