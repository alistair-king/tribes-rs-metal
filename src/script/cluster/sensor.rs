//! Bind the two PlayGui sensor bitmaps to the installed GameConnection callbacks.
use super::*;
use crate::script::{
    runtime::{Fields, Native, Program, Val, Val::*},
    Definitions,
};
const CONNECTION: u32 = 1;
const FRONT: u32 = 2;
const BACK: u32 = 3;
const OBJECTS: &[(&str, u32, &str)] = &[
    ("ServerConnection", CONNECTION, "GameConnection"),
    ("sensorHud", FRONT, "SensorHud HudPulsingBitmap"),
    ("sensorHudBack", BACK, "HudPulsingBitmap"),
];
#[derive(Default)]
struct Visibility {
    front: bool,
    back: bool,
}
impl Native for Visibility {
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (Some(FRONT), "setvisible", [v]) => self.front = v.truth(),
            (Some(BACK), "setvisible", [v]) => self.back = v.truth(),
            _ => return Err(format!("unsupported sensor call {id:?} {name}")),
        }
        Ok(Empty)
    }
}
pub(super) struct Sensor {
    programs: [Program; 2],
    fields: Fields,
    visible: Visibility,
    inputs: [bool; 2],
    color: [u8; 3],
}
impl Sensor {
    pub fn read(source: &str, gui: &[&str]) -> Result<Self, String> {
        let names = [
            "GameConnection::sensorPing",
            "GameConnection::sensorJammed",
            "SensorHud::update",
        ];
        let mut defs = Definitions::default();
        defs.selected_callbacks(source, &names)?;
        let mut fields = Fields::default();
        let front = gui_fields(gui, "HudPulsingBitmap", "sensorHud")?;
        for key in ["pingColor", "jamColor", "color"] {
            rgb(front(key)?)?;
            fields.put(FRONT, key, Text(front(key)?.into()));
        }
        let mut visible = Visibility::default();
        for key in ["ping", "jam"] {
            fields.put(FRONT, key, Num(unit(front(key)?)?));
        }
        Program::objects(&defs, names[2], OBJECTS)?.run(
            &mut visible,
            &mut fields,
            &[Object(FRONT)],
        )?;
        let mut s = Self {
            programs: [
                Program::objects(&defs, names[0], OBJECTS)?,
                Program::objects(&defs, names[1], OBJECTS)?,
            ],
            fields,
            visible,
            inputs: [front("ping")? == "1", front("jam")? == "1"],
            color: rgb(front("color")?)?,
        };
        s.update([false, false])?;
        Ok(s)
    }
    pub fn update(&mut self, inputs: [bool; 2]) -> Result<(), String> {
        if inputs == self.inputs {
            return Ok(());
        }
        for (i, value) in inputs.into_iter().enumerate() {
            if self.inputs[i] != value {
                self.programs[i].run(
                    &mut self.visible,
                    &mut self.fields,
                    &[Object(CONNECTION), Num(value as u8 as f32)],
                )?;
                self.inputs[i] = value;
            }
        }
        if self.visible.front {
            self.color = rgb(&self
                .fields
                .get(FRONT, "color")
                .ok_or("missing sensor tint")?
                .text()?)?;
        }
        Ok(())
    }
    pub fn layers(&self) -> (bool, Option<[u8; 3]>) {
        (self.visible.back, self.visible.front.then_some(self.color))
    }
}

#[test]
#[ignore = "local installer"]
fn modified_sensor_callback_changes_the_overlay() {
    let inv = crate::Inventory::load(std::path::Path::new(crate::INSTALLER)).unwrap();
    let gui = String::from_utf8_lossy(inv.asset("gui/playgui.gui").unwrap());
    let tokens = crate::script::lex(&gui).unwrap();
    let script = String::from_utf8_lossy(inv.asset("scripts/hud.cs").unwrap());
    let altered = script
        .replace(
            "%this.color = %this.jamColor;",
            "%this.color = %this.pingColor;",
        )
        .replace(
            "sensorHudBack.setVisible(false);",
            "sensorHudBack.setVisible(true);",
        );
    let mut sensor = Sensor::read(&altered, &tokens).unwrap();
    sensor.update([false, true]).unwrap();
    assert_eq!(sensor.layers(), (true, Some([255, 22, 22])));
}

// HudPulsingBitmap folds elapsed time at the integer half-period.
pub(super) fn pulse(ms: u32, rate: u32) -> f32 {
    if rate < 2 {
        return 1.;
    }
    let phase = (ms % rate) as f32 / (rate / 2) as f32;
    1. - (phase - 1.).abs()
}

#[test]
fn bitmap_pulse_fades_out_at_the_wrap() {
    assert_eq!(
        [0, 125, 500, 875, 1000].map(|ms| pulse(ms, 1000)),
        [0., 0.25, 1., 0.25, 0.]
    );
    assert_eq!(pulse(3, 5), 0.5);
}
