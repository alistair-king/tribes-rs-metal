//! Engine bindings for station callbacks. Stage transform and movement
//! requests until the entry callback accepts this player.
use crate::script::events::{Action, Events};
use crate::{
    collision::V,
    script::{
        runtime::{Fields, Native, Program, Val},
        Definitions,
    },
};
use std::sync::Arc;
const DATA: u32 = 1;
const STATION: u32 = 2;
use super::service::{PLAYER, TRIGGER};

pub(crate) fn sound(defs: &Definitions, class: &str) -> Result<String, String> {
    let code = Program::load(defs, &format!("{class}::getSound"))?;
    match code.run(
        &mut (),
        &mut Fields::default(),
        &[Val::Object(DATA), Val::Num(1.)],
    )? {
        Some(Val::Text(name)) => Ok(name),
        _ => Err(format!("invalid activation sound for {class}")),
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Entry(Arc<Program>);
pub(super) struct Move {
    pub position: V,
    pub events: Events,
}
impl Entry {
    pub(crate) fn load(defs: &Definitions, class: &str, ready: f32) -> Result<Self, String> {
        let code = Self(Arc::new(Program::load(
            defs,
            &format!("{class}::setPlayersPosition"),
        )?));
        let action = code
            .enter(V::default(), V::default(), V::default())?
            .ok_or("station rejects stationary player")?;
        if (action.events.remaining().unwrap() as f32) / 1000. < ready {
            return Err("station releases before service".into());
        }
        Ok(code)
    }
    pub(super) fn enter(
        &self,
        position: V,
        velocity: V,
        origin: V,
    ) -> Result<Option<Move>, String> {
        let mut fields = Fields::default();
        // Only dispatched on a new trigger overlap.
        fields.put(STATION, "triggeredBy", Val::Empty);
        fields.put(TRIGGER, "position", vector(origin));
        let mut host = Host::new(position, velocity, origin);
        let result = self
            .0
            .run(
                &mut host,
                &mut fields,
                &[DATA, STATION, TRIGGER, PLAYER].map(Val::Object),
            )?
            .ok_or("missing station result")?;
        if !result.truth() {
            return Ok(None);
        }
        host.finish().map(Some)
    }
}
impl Host {
    pub(super) fn new(position: V, velocity: V, origin: V) -> Self {
        Self {
            position,
            velocity,
            origin,
            locked: false,
            events: Events::default(),
        }
    }
    pub(super) fn finish(self) -> Result<Move, String> {
        if self.events.next() != Some(Action::Move(false))
            || self.events.last() != Some(Action::Move(false))
            || !self.locked
            || self.velocity != V::default()
        {
            return Err("unsupported station move".into());
        }
        Ok(Move {
            position: self.position,
            events: self.events,
        })
    }
}
pub(super) struct Host {
    position: V,
    velocity: V,
    origin: V,
    locked: bool,
    events: Events,
}
fn vector(V(x, y, z): V) -> Val {
    Val::Text(format!("{x} {y} {z}"))
}
// The offline viewer still owns camera rotation. Supply identity for the
// rotation words copied by both scripts and apply only the translation.
fn transform(V(x, y, z): V) -> Val {
    Val::Text(format!("{x} {y} {z} 0 0 1 0"))
}
impl Native for Host {
    fn call(&mut self, receiver: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (receiver, name, args) {
            (Some(PLAYER), "getvelocity", []) => Ok(vector(self.velocity)),
            (Some(PLAYER), "gettransform", []) => Ok(transform(self.position)),
            (Some(STATION), "gettransform", []) => Ok(transform(self.origin)),
            (Some(PLAYER), "setvelocity", [Val::Text(s)]) => {
                let [x, y, z] = crate::interior::vector(s).map_err(|_| "invalid velocity")?;
                self.velocity = V(x, y, z);
                Ok(Val::Empty)
            }
            (Some(PLAYER), "settransform", [Val::Text(s)]) => {
                let [x, y, z, _, _, _, _] =
                    crate::interior::vector(s).map_err(|_| "invalid transform")?;
                self.position = V(x, y, z);
                Ok(Val::Empty)
            }
            (Some(PLAYER), "setmovestate", [v]) => {
                self.locked = v.truth();
                Ok(Val::Empty)
            }
            (None, "cancel", [id]) => self.events.cancel(id),
            (Some(PLAYER), "schedule", [Val::Num(ms), Val::Text(method), v])
                if method.eq_ignore_ascii_case("setMoveState") =>
            {
                self.events.schedule(*ms, Action::Move(v.truth()))
            }
            _ => Err(format!("unsupported station call {name}")),
        }
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires the local base game installer"]
fn original_and_modified_entry_rules_execute_in_the_same_binary() {
    let mut files = std::collections::BTreeMap::new();
    crate::Inventory::visit_scripts(std::path::Path::new(crate::INSTALLER), |file, data| {
        if Definitions::selected(file) {
            files.insert(file.to_owned(), data.to_vec());
        }
    })
    .unwrap();
    let load = |files: &_| {
        Entry::load(&Definitions::load(files).unwrap(), "StationInventory", 0.03).unwrap()
    };
    let stock = load(&files);
    let check = |code: &Entry, speed| {
        code.enter(V(1., 2., 3.), V(speed, 0., 90.), V(12., -3., 10.))
            .unwrap()
    };
    let step = check(&stock, 12.).unwrap();
    assert_eq!(step.position, V(12., -3., 10.8));
    assert_eq!(step.events.remaining(), Some(1600));
    assert!(check(&stock, 22.).is_none());

    // Change the condition's structure and introduce a helper unknown to Rust.
    // Keep the rest of the stock file byte-for-byte intact.
    let file = files.get_mut("scripts/station.cs").unwrap();
    let replace = |file: &mut Vec<u8>, old: &[u8], new: &[u8]| {
        let marker = b"function StationInventory::setPlayersPosition";
        let start = file
            .windows(marker.len())
            .position(|w| w == marker)
            .unwrap();
        let offset = start
            + file[start..]
                .windows(old.len())
                .position(|w| w == old)
                .unwrap();
        file.splice(offset..offset + old.len(), new.iter().copied());
    };
    replace(file, b"VectorLen(%vel) < 22", b"canEnterNow(%vel, 5)");
    replace(
        file,
        b"%colObj.schedule(1600",
        br#"%old = %colObj.schedule(100,"setMoveState",false);
%new = %colObj.schedule(300+125,"setMoveState",false);
cancel(%old);
%colObj.schedule(900"#,
    );
    file.extend_from_slice(
        b"\nfunction canEnterNow(%velocity,%limit){return VectorLen(%velocity) <= %limit * 2;}\n",
    );
    let edited = load(&files);
    assert!(check(&edited, 12.).is_none());
    assert_eq!(check(&edited, 10.).unwrap().events.remaining(), Some(425));
    assert_eq!(check(&stock, 10.).unwrap().events.remaining(), Some(1600));
}
