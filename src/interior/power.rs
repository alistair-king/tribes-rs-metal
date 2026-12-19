use super::{invalid, vector, Instance};
use crate::script::{
    function::{Expr, Function, Statement},
    Definitions,
};
use std::io;

// Specialize the supplied InteriorInstance::powerCheck callback for the
// supported power counts. Reject other statements instead of skipping them.
pub(crate) fn alarm_modes(defs: &Definitions) -> Result<u32, String> {
    let tokens = defs
        .functions
        .get("interiorinstance::powercheck")
        .ok_or("missing powerCheck")?;
    let f = Function::parse(&tokens.iter().map(String::as_str).collect::<Vec<_>>())?;
    let err = "unsupported InteriorInstance::powerCheck";
    let [receiver, count] = f.args.as_slice() else {
        return Err(err.into());
    };
    let [Statement::If(Expr::Binary(op, left, right), yes, no), Statement::Eval(Expr::Call(call, args))] =
        f.body.as_slice()
    else {
        return Err(err.into());
    };
    let (Expr::Name(input), Expr::Number(limit), [Expr::Name(mode)]) =
        (&**left, &**right, args.as_slice())
    else {
        return Err(err.into());
    };
    if input != count || call != &format!("{receiver}.setalarmmode") {
        return Err(err.into());
    }
    let branch = |body: &[Statement]| match body {
        [Statement::Assign(name, Expr::Text(value))]
            if name == mode && value.eq_ignore_ascii_case("on") =>
        {
            Ok(true)
        }
        [Statement::Assign(name, Expr::Text(value))]
            if name == mode && value.eq_ignore_ascii_case("off") =>
        {
            Ok(false)
        }
        _ => Err(err.to_string()),
    };
    let (yes, no) = (branch(yes)?, branch(no)?);
    let mut modes = 0;
    for n in 0..=8 {
        let test = match *op {
            ">" => n as f32 > *limit,
            "<" => (n as f32) < *limit,
            _ => return Err(err.into()),
        };
        modes |= u32::from(if test { yes } else { no }) << n;
    }
    Ok(modes)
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
) -> io::Result<Vec<[f32; 4]>> {
    let mut groups = vec![Group::default()];
    let mut stack = vec![0];
    let mut station_groups = Vec::new();
    let mut owners = Vec::new();
    let mut generators = Vec::new();
    let mut shape = None;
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
                if obj.starts_with("StaticShape(") {
                    shape = Some((None, false))
                }
                stack.push(parent);
            }
        } else if line.starts_with('}') {
            if let Some((pos, true)) = shape.take() {
                if generators.len() >= 8 {
                    return Err(invalid("too many power sources"));
                }
                groups[parent].sources |= 1 << generators.len();
                generators.push((
                    parent,
                    vector::<3>(pos.ok_or_else(|| invalid("missing generator position"))?)?,
                ));
            }
            if stack.len() > 1 {
                stack.pop();
            }
        } else if let Some((key, value)) = line.split_once('=') {
            let value = value.trim().trim_end_matches(';').trim_matches('"');
            if key.trim().eq_ignore_ascii_case("providesPower")
                && (value == "1" || value.eq_ignore_ascii_case("true"))
            {
                groups[parent].permanent = true;
            }
            if let Some((pos, generator)) = &mut shape {
                if key.trim().eq_ignore_ascii_case("position") {
                    *pos = Some(value)
                }
                if key.trim().eq_ignore_ascii_case("dataBlock") {
                    if value.eq_ignore_ascii_case("StationInventory") {
                        station_groups.push(parent);
                    }
                    *generator = value.eq_ignore_ascii_case("GeneratorLarge")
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
    station_sources.extend(station_groups.into_iter().map(|id| {
        if groups[id].permanent {
            0
        } else {
            groups[id].sources
        }
    }));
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
    fn child_inherits_late_generator_and_permanent_supply_wins() {
        let text = r#"new SimGroup(Base) {
 new SimGroup(Room) {
 new InteriorInstance() {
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
            angle: 0.,
            power_sources: 0,
        });
        assert_eq!(
            read(text, &mut instances, &mut Vec::new()).unwrap(),
            [[1., 2., 3., 1.], [4., 5., 6., 2.]]
        );
        assert_eq!(instances.map(|i| i.power_sources), [3, 0]);
    }
}
