//! Per-human console input state. Action mapping belongs to the client,
//! sampling to the move clock, and delivery to the connection.
pub(super) mod respawn;
pub(super) mod weapon;
use super::{
    runtime::{Fields, Native, Program, Val},
    Definitions,
};
use crate::network::Sample;
use std::collections::BTreeMap;

pub(super) fn keyboard_binding(bindings: &[&str], name: &str) -> Result<u8, String> {
    Ok(bindings
        .windows(10)
        .rev()
        .find(|w| {
            w[..6] == ["moveMap", ".", "bind", "(", "keyboard", ","]
                && w[7] == ","
                && w[8].eq_ignore_ascii_case(name)
                && w[9] == ")"
        })
        .map(|w| w[6].trim_matches('"'))
        .filter(|s| s.len() == 1)
        .ok_or("missing keyboard binding")?
        .as_bytes()[0])
}

pub struct Bindings(BTreeMap<String, Program>);
impl Bindings {
    pub fn from_script(source: &str) -> Result<Self, String> {
        let mut defs = Definitions::default();
        let names = [
            "moveleft",
            "moveright",
            "moveforward",
            "movebackward",
            "moveup",
            "movedown",
            "turnLeft",
            "turnRight",
            "panUp",
            "panDown",
            "yaw",
            "pitch",
            "toggleFreeLook",
            "mouseFire",
            "altTrigger",
            "jump",
            "mouseJet",
            "throwGrenade",
            "placeMine",
        ];
        defs.selected_callbacks(source, &["getMouseAdjustAmount"])?;
        defs.selected_callbacks(source, &names)?;
        let mut callbacks = BTreeMap::new();
        for name in names {
            callbacks.insert(name.to_ascii_lowercase(), Program::load(&defs, name)?);
        }
        Ok(Self(callbacks))
    }
}

#[derive(Default)]
struct Commands(Vec<String>);
impl Native for Commands {
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (None, "commandtoserver", [Val::Text(command)]) => {
                self.0.push(command.clone());
                Ok(Val::Empty)
            }
            _ => Err(format!("unknown input call {name}")),
        }
    }
}

pub struct Controls(Fields);
const COUNTERS: [&str; 6] = [
    "$mvTriggerCount0",
    "$mvTriggerCount1",
    "$mvTriggerCount2",
    "$mvTriggerCount3",
    "$mvTriggerCount4",
    "$mvTriggerCount5",
];
const ANGLES: [&str; 3] = ["$mvYaw", "$mvPitch", "$mvRoll"];
impl Controls {
    pub fn new(keyboard_turn_speed: f32) -> Self {
        let mut state = Self(Fields::default());
        state.0.global(
            "$pref::Input::KeyboardTurnSpeed",
            Val::Num(keyboard_turn_speed),
        );
        for key in COUNTERS.into_iter().chain(ANGLES) {
            state.0.global(key, Val::Num(0.))
        }
        state
    }
    /// Return outgoing commands separately from the move stream.
    pub fn event(
        &mut self,
        bindings: &Bindings,
        name: &str,
        value: f32,
        fov: f32,
    ) -> Result<Vec<String>, String> {
        if !value.is_finite() || !fov.is_finite() {
            return Err("invalid control value".into());
        }
        let callback = bindings
            .0
            .get(&name.to_ascii_lowercase())
            .ok_or_else(|| format!("unknown control {name}"))?;
        self.0.global("$cameraFov", Val::Num(fov));
        let mut commands = Commands::default();
        callback.run(&mut commands, &mut self.0, &[Val::Num(value)])?;
        Ok(commands.0)
    }
    pub fn sample(&self) -> Result<(Sample, [u32; 6]), String> {
        let get = |name: &str| self.0.global_value(name).map_or(Ok(0.), Val::number);
        let mut counts = [0; 6];
        for (out, key) in counts.iter_mut().zip(COUNTERS) {
            *out = get(key)? as u32;
        }
        let sample = Sample {
            axes: [
                get("$mvRightAction")? - get("$mvLeftAction")?,
                get("$mvForwardAction")? - get("$mvBackwardAction")?,
                get("$mvUpAction")? - get("$mvDownAction")?,
            ],
            rotation: [
                get("$mvYaw")? + (get("$mvYawLeftSpeed")? - get("$mvYawRightSpeed")?),
                get("$mvPitch")? + (get("$mvPitchUpSpeed")? - get("$mvPitchDownSpeed")?),
                get("$mvRoll")? + (get("$mvRollRightSpeed")? - get("$mvRollLeftSpeed")?),
            ],
            free_look: get("$mvFreeLook")? != 0.,
            triggers: [false; 6],
        };
        Ok((sample, counts))
    }
    /// Call only after accepting a sample. Held keys persist.
    pub fn consume_motion(&mut self) {
        for key in ANGLES {
            self.0.global(key, Val::Num(0.))
        }
    }
}

#[test]
#[ignore = "local installer"]
fn human_inputs() {
    use crate::network::{MoveQueue, MoveReceiver};
    let mut source = String::new();
    crate::Inventory::visit_scripts(std::path::Path::new(crate::INSTALLER), |path, bytes| {
        if path == "scripts/controldefaults.cs" {
            source = bytes.iter().copied().map(char::from).collect();
        }
    })
    .unwrap();
    let bindings = Bindings::from_script(&source).unwrap();
    let mut a = Controls::new(0.125);
    let mut b = Controls::new(0.125);
    for (name, val) in [
        ("moveForward", 1.),
        ("mouseFire", 1.),
        ("mouseFire", 0.),
        ("yaw", 10.),
        ("pitch", -5.),
        ("toggleFreeLook", 1.),
    ] {
        a.event(&bindings, name, val, 90.).unwrap();
    }
    b.event(&bindings, "moveBackward", 1., 45.).unwrap();
    b.event(&bindings, "yaw", 10., 45.).unwrap();
    b.event(&bindings, "mouseJet", 1., 45.).unwrap();
    b.event(&bindings, "jump", 1., 45.).unwrap();
    assert_eq!(
        b.event(&bindings, "throwGrenade", 1., 45.).unwrap()[0].to_lowercase(),
        "startthrowcount"
    );
    let mut keyboard = Controls::new(0.125);
    keyboard.event(&bindings, "turnRight", 1., 90.).unwrap();
    keyboard.event(&bindings, "panUp", 1., 90.).unwrap();
    assert_eq!(keyboard.sample().unwrap().0.rotation, [0.125, -0.125, 0.]);
    let mut bytes = [0; 64];
    for (player, forward, flags, angle) in [
        (&mut a, 1., [true, false, false, false, false, false], 0.1),
        (&mut b, -1., [false, false, true, true, true, false], 0.05),
    ] {
        let mut q = MoveQueue::default();
        let mut peer = MoveReceiver::default();
        for tick in 0..2 {
            let (s, c) = player.sample().unwrap();
            let m = q.collect(s, c).unwrap();
            player.consume_motion();
            q.write_moves(&mut bytes, 5).unwrap();
            let (moves, _) = peer.receive(&bytes, 5).unwrap();
            assert_eq!(moves, [m]);
            let decoded = moves[0].expand();
            assert_eq!(decoded.axes, [0., forward, 0.]);
            assert_eq!(decoded.free_look, forward > 0.);
            assert_eq!(
                decoded.triggers,
                if tick == 1 && forward > 0. {
                    [false; 6]
                } else {
                    flags
                }
            );
            assert!((decoded.rotation[0] - if tick == 0 { angle } else { 0. }).abs() < 0.0001);
        }
    }
}
