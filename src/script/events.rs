//! Pending native calls for one simulation owner. Queues can be staged with
//! a callback, then committed or dropped along with its other side effects.
use super::runtime::Val;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Action {
    Move(bool),
    StationSweep,
    ElfStatus,
    FireNextGun,
    ClearWaitRespawn,
    Invincible(bool),
    DynamicUpdate,
    HunterRespawn(u32),
    HunterCount(u32),
    HunterBoundary(u32),
    HunterCamp(u32, bool),
    HunterHoard(bool, u32),
    HunterFade(u32),
    HunterEmitter(u32),
    PickupVisibility(u32, bool),
    HunterDelete(u32),
    HunterYardSale(u32),
    SpamReset,
    SpamTimeout,
    CtfRadio(u32),
    CtfVoice(u8),
    CtfChatTimer(u32, bool),
    MatchWarning(u32),
    MatchClock,
    CtfScores,
    CtfCamp(u32),
    CtfDeleteTurret(u32),
    CtfBoundary(u32),
    CtfTouch(u32),
    CtfFade(u32),
    CtfReturn(u32),
    CtfShow,
    CtfHide,
    CtfBegin,
    CtfEval(u8),
    CarrierHealth,
    ChargeGauge,
    HideGauge,
    FlagTransform,
    AfterGoal(u8),
    GoalCrowd(u8),
    ResetField(u8),
    GoalMessage(u8),
    BonusEffect(u32, u32, u32),
    FlagFade,
    FlagReturn,
    HotPotato(bool),
    PossessionPoints,
    ForceObserver,
    DeployCheck,
    StationEffect,
    Cloak(bool),
    Delete,
    SatchelActivate,
    SatchelArm,
    SatchelDetonate,
    LiquidDamage { amount: f32, kind: f32 },
    MineArm,
    MineCheck,
    MineDeploy,
    MineExplode(bool),
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Events {
    now: u64,
    serial: u32,
    pending: Vec<(u64, u32, Action)>,
}

impl Events {
    pub fn schedule(&mut self, ms: f32, action: Action) -> Result<Val, String> {
        let range = match action {
            // EndCountdown queues warnings at match start, possibly immediately.
            Action::HunterFade(_) => 1. ..=(1u32 << 24) as f32,
            Action::MatchWarning(_) | Action::HunterHoard(..) => 0. ..=(1u32 << 24) as f32,
            Action::DynamicUpdate | Action::BonusEffect(..) => 0. ..=60000.,
            _ => 1. ..=60000.,
        };
        if !range.contains(&ms) || ms.fract() != 0. {
            return Err("invalid schedule delay".into());
        }
        // IDs must remain exactly representable as TorqueScript numbers.
        if self.pending.len() >= 128 || self.serial >= 1 << 24 {
            return Err("schedule limit exceeded".into());
        }
        self.serial += 1;
        let due = self.now + ms as u64;
        let pos = self.pending.partition_point(|e| e.0 <= due);
        self.pending.insert(pos, (due, self.serial, action));
        Ok(Val::Num(self.serial as f32))
    }
    pub fn is_pending(&self, id: &Val) -> Result<bool, String> {
        let handle = id.number()?;
        Ok(self.pending.iter().any(|e| e.1 as f32 == handle))
    }
    pub fn cancel_action(&mut self, action: Action) {
        self.pending.retain(|entry| entry.2 != action)
    }
    pub fn cancel(&mut self, id: &Val) -> Result<Val, String> {
        let id = id.number()?;
        self.pending.retain(|e| e.1 as f32 != id);
        Ok(Val::Empty)
    }
    pub fn now_ms(&self) -> u64 {
        self.now
    }
    pub fn remaining(&self) -> Option<u32> {
        self.pending.first().map(|e| (e.0 - self.now) as u32)
    }
    pub fn last(&self) -> Option<Action> {
        self.pending.last().map(|e| e.2)
    }
    pub fn next(&self) -> Option<Action> {
        self.pending.first().map(|e| e.2)
    }
    pub fn advance(&mut self, elapsed: u32) -> impl Iterator<Item = Action> + '_ {
        self.now += u64::from(elapsed);
        let end = self.pending.partition_point(|e| e.0 <= self.now);
        self.pending.drain(..end).map(|e| e.2)
    }
}

// Keep the handle assigned by the script alongside its staged calls.
#[derive(Clone, Debug, Default)]
pub(crate) struct Recloak {
    pub events: Events,
    pub handle: Option<Val>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn events_keep_deadline_and_insertion_order_across_ticks() {
        let mut events = Events::default();
        let first = events.schedule(25., Action::Move(false)).unwrap();
        let second = events.schedule(9., Action::Move(true)).unwrap();
        assert_ne!(first, second);
        events.schedule(9., Action::Move(false)).unwrap();
        assert_eq!(events.advance(8).count(), 0);
        assert_eq!(events.remaining(), Some(1));
        events.cancel(&first).unwrap();
        events.cancel(&first).unwrap();
        assert_eq!(
            events.advance(24).collect::<Vec<_>>(),
            [Action::Move(true), Action::Move(false)]
        );
        assert_eq!(events.remaining(), None);
        for delay in [0., -1., 1.5, f32::NAN, f32::INFINITY] {
            assert!(events.schedule(delay, Action::Delete).is_err());
        }
    }
}
