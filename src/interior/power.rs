use super::{invalid, vector, Instance};
use crate::script::{
    runtime::{Fields, Native, Program, Val},
    Definitions,
};
use std::io;

#[derive(Default)]
struct Interior {
    alarm: Option<bool>,
}

pub(crate) fn alarm_mode(mode: &str) -> Result<bool, String> {
    if mode.eq_ignore_ascii_case("on") {
        Ok(true)
    } else if mode.eq_ignore_ascii_case("off") {
        Ok(false)
    } else {
        Err(format!("invalid interior alarm mode {mode}"))
    }
}

impl Native for Interior {
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (Some(1), "setalarmmode", [Val::Text(mode)]) => {
                self.alarm = Some(alarm_mode(mode)?);
                Ok(Val::Empty)
            }
            _ => Err(format!("unsupported interior call {id:?}.{name}")),
        }
    }
}

// The free-camera preview indexes this table by the number of active generator bits.
// Run the script once for each possible count with independent object state.
pub(crate) fn alarm_modes(defs: &Definitions) -> Result<u32, String> {
    let program = Program::load(defs, "InteriorInstance::powerCheck")?;
    let mut modes = 0;
    for count in 0..=u8::BITS {
        let mut interior = Interior::default();
        program.run(
            &mut interior,
            &mut Fields::default(),
            &[Val::Object(1), Val::Num(count as f32)],
        )?;
        let alarm = interior
            .alarm
            .ok_or_else(|| format!("powerCheck did not set alarm for {count} sources"))?;
        modes |= u32::from(alarm) << count;
    }
    Ok(modes)
}

#[derive(Clone, Copy, Default)]
pub(crate) struct SupplyGroup {
    pub permanent: bool,
    pub sources: u8,
}

#[derive(Default, Clone)]
pub(crate) struct Layout {
    pub groups: Vec<(usize, SupplyGroup)>,
    pub stations: Vec<usize>,
    pub sensors: Vec<([f32; 3], usize, bool)>,
    pub turrets: Vec<([f32; 3], usize)>,
    pub interiors: Vec<usize>,
    pub field_sources: Vec<u8>,
}
impl Layout {
    pub fn path(&self, index: usize) -> Vec<SupplyGroup> {
        let mut id = self.stations[index];
        let mut path = Vec::new();
        loop {
            let (parent, g) = self.groups[id];
            path.push(g);
            if id == 0 {
                break;
            }
            id = parent;
        }
        path.reverse();
        path
    }
}

#[derive(Default)]
struct Group {
    parent: usize,
    permanent: bool,
    sources: u8,
}

// Mission objects are line-oriented in the supported exports. Resolve parent
// power after collecting all siblings, including generators listed last.
pub(crate) fn read(
    text: &str,
    instances: &mut [Instance],
    station_sources: &mut Vec<u8>,
    layout: &mut Layout,
) -> io::Result<Vec<[f32; 4]>> {
    let mut groups = vec![Group::default()];
    let mut stack = vec![0];
    let mut station_groups = Vec::new();
    let mut owners = Vec::new();
    let mut fields = Vec::new();
    let mut generators = Vec::new();
    let mut shape = None;
    let mut turret = false;
    for line in text.lines().map(str::trim) {
        let parent = *stack.last().unwrap();
        if let Some(obj) = line.strip_prefix("new ") {
            if obj.starts_with("SimGroup(") {
                stack.push(groups.len());
                groups.push(Group {
                    parent,
                    ..Group::default()
                });
            } else {
                if obj.starts_with("InteriorInstance(") {
                    owners.push(parent)
                }
                if obj.starts_with("ForceFieldBare(") {
                    fields.push(parent);
                }
                turret = obj.starts_with("Turret(");
                if obj.starts_with("StaticShape(") {
                    shape = Some((None, None::<&str>))
                }
                stack.push(parent);
            }
        } else if line.starts_with('}') {
            turret = false;
            if let Some((pos, Some(block))) = shape.take() {
                if block.eq_ignore_ascii_case("SensorLargePulse")
                    || block.eq_ignore_ascii_case("SensorMediumPulse")
                {
                    layout.sensors.push((
                        vector(pos.ok_or_else(|| invalid("missing sensor position"))?)?,
                        parent,
                        block.eq_ignore_ascii_case("SensorLargePulse"),
                    ));
                }
                if block.eq_ignore_ascii_case("GeneratorLarge") {
                    if generators.len() >= 8 {
                        return Err(invalid("too many power sources"));
                    }
                    groups[parent].sources |= 1 << generators.len();
                    generators.push((
                        parent,
                        vector::<3>(pos.ok_or_else(|| invalid("missing generator position"))?)?,
                    ));
                }
            }
            if stack.len() > 1 {
                stack.pop();
            }
        } else if let Some((key, value)) = line.split_once('=') {
            let value = value.trim().trim_end_matches(';').trim_matches('"');
            if turret && key.trim().eq_ignore_ascii_case("position") {
                layout.turrets.push((vector(value)?, parent));
            }
            if key.trim().eq_ignore_ascii_case("providesPower")
                && (value == "1" || value.eq_ignore_ascii_case("true"))
            {
                groups[parent].permanent = true;
            }
            if let Some((pos, block)) = &mut shape {
                if key.trim().eq_ignore_ascii_case("position") {
                    *pos = Some(value)
                }
                if key.trim().eq_ignore_ascii_case("dataBlock") {
                    if value.eq_ignore_ascii_case("StationInventory") {
                        station_groups.push(parent);
                    }
                    *block = Some(value)
                }
            }
        }
    }
    if owners.len() != instances.len() || stack.len() != 1 {
        return Err(invalid("inconsistent mission power groups"));
    }
    let banks = generators
        .into_iter()
        .map(|(group, [x, y, z])| [x, y, z, groups[group].sources as f32])
        .collect();
    // Keep one identity per mission group, even when sibling masks match.
    layout.groups = groups
        .iter()
        .map(|g| {
            (
                g.parent,
                SupplyGroup {
                    permanent: g.permanent,
                    sources: g.sources,
                },
            )
        })
        .collect();
    layout.stations = station_groups.clone();
    layout.interiors = owners.clone();
    for i in 1..groups.len() {
        let p = groups[i].parent;
        groups[i].sources |= groups[p].sources;
        groups[i].permanent |= groups[p].permanent;
    }
    for (instance, id) in instances.iter_mut().zip(owners) {
        if !groups[id].permanent {
            instance.power_sources = groups[id].sources
        }
    }
    let sources = |id: usize| {
        if groups[id].permanent {
            0
        } else {
            groups[id].sources
        }
    };
    station_sources.extend(station_groups.into_iter().map(sources));
    layout.field_sources = fields.into_iter().map(sources).collect();
    Ok(banks)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn callback_threshold_and_mode_come_from_script() {
        let mut defs = Definitions::default();
        let source =
            r#"(%this,%count) { if (%count > 1) %m="Off"; else %m="On"; %this.setAlarmMode(%m); }"#;
        for (text, expected) in [(source.to_owned(), 3), (source.replace(">", "<"), 510)] {
            defs.functions.insert(
                "interiorinstance::powercheck".into(),
                crate::script::lex(&text)
                    .unwrap()
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
            );
            assert_eq!(alarm_modes(&defs).unwrap(), expected);
        }
    }
    #[test]
    fn alarm_callback_can_use_helpers_and_must_set_a_valid_mode() {
        let run = |body: &str| {
            let mut defs = Definitions::default();
            defs.callbacks(&format!(
                r#"
                function mode(%n) {{return (%n & 1) ? "On":"Off";}}
                function InteriorInstance::powerCheck(%this,%n) {{ {body} }}
            "#
            ))
            .unwrap();
            alarm_modes(&defs)
        };
        assert_eq!(run("%this.setAlarmMode(mode(%n++));").unwrap(), 0b101010101);
        assert!(run("if(%n<8) %this.setAlarmMode(mode(%n));").is_err());
        assert!(run(r#"%this.setAlarmMode("unknown");"#).is_err());
        assert!(run("%this.unsupported();").is_err());
    }
    #[test]
    fn child_inherits_late_generator_and_permanent_supply_wins() {
        let text = r#"new SimGroup(Base) {
 new SimGroup(Room) {
 new InteriorInstance() {
 };
 new ForceFieldBare() {
 };
 new StaticShape() {
 dataBlock = "GeneratorLarge";
 position = "1 2 3";
 };
 };
 new SimGroup(Tower) {
 providesPower = "1";
 new InteriorInstance() {
 };
 new ForceFieldBare() {
 };
 };
 new StaticShape() {
 position = "4 5 6";
 dataBlock = "GeneratorLarge";
 };
};"#;
        let mut instances: [Instance; 2] = std::array::from_fn(|_| Instance {
            file: String::new(),
            audio_environment: None,
            audio_profile: None,
            position: [0.; 3],
            scale: [1.; 3],
            rotation: [0., 0., 0., 1.],
            power_sources: 0,
        });
        let mut layout = Layout::default();
        assert_eq!(
            read(text, &mut instances, &mut Vec::new(), &mut layout).unwrap(),
            [[1., 2., 3., 1.], [4., 5., 6., 2.]]
        );
        assert_eq!(instances.map(|i| i.power_sources), [3, 0]);
        assert_eq!(layout.field_sources, [3, 0]);
    }
}
