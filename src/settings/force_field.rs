//! Visual state of mission ForceFieldBare objects. The renderer has no
//! physical-zone group, so power callbacks only drive open/close here.
use super::{Data, Definitions};
use crate::{
    interior::vector,
    script::{
        lex,
        mission::field,
        runtime::{Fields as Variables, Native, Program, Val},
    },
    shape::{mission_rotation, rotate},
    Inventory,
};

#[derive(Default)]
pub struct Fields {
    /// Eight float4 values per instance, matching FieldBox in terrain.metal.
    pub boxes: Vec<[[f32; 4]; 8]>,
    pub tiles: Vec<u8>,
}

#[derive(Default)]
struct Visual(Option<bool>);
impl Native for Visual {
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (None, "parent::gainpower" | "parent::losepower", _) => (),
            (None, "nametoid", [Val::Text(group)])
                if group.eq_ignore_ascii_case("MissionCleanup/PZones") =>
            {
                return Ok(Val::Num(-1.))
            }
            (Some(2), "close" | "open", []) => self.0 = Some(name == "close"),
            _ => return Err(format!("unexpected field callback {id:?}.{name}")),
        }
        Ok(Val::Empty)
    }
}
fn closed(defs: &Definitions, name: &str) -> Result<f32, String> {
    let mut state = Visual::default();
    Program::load(defs, name)?.run(
        &mut state,
        &mut Variables::default(),
        &[Val::Object(1), Val::Object(2)],
    )?;
    state
        .0
        .map(|v| v as u8 as f32)
        .ok_or_else(|| format!("{name} missing field transition"))
}
pub(crate) fn read(inv: &Inventory, text: &str, sources: &[u8]) -> Result<Fields, String> {
    let mut out = Fields::default();
    if sources.is_empty() {
        return Ok(out);
    }
    let mut defs = Definitions::default();
    let path = "scripts/forcefield.cs";
    let script = inv.asset(path).map_err(|e| e.to_string())?;
    defs.survey.add(path, script)?;
    let gain = "ForceFieldBareData::gainPower";
    let lose = "ForceFieldBareData::losePower";
    defs.selected_callbacks(&String::from_utf8_lossy(script), &[gain, lose])?;
    let on = closed(&defs, gain)?;
    let off = closed(&defs, lose)?;
    let mut layers = Vec::new();
    for (s, &mask) in text.split("new ForceFieldBare(").skip(1).zip(sources) {
        let t = lex(s.split_once('}').ok_or("unterminated force field")?.0)?;
        let name = field(&t, "dataBlock")?;
        if !defs.survey.blocks.contains_key(&name.to_ascii_lowercase()) {
            let path = "scripts/singleplayergame.cs";
            defs.survey
                .add(path, inv.asset(path).map_err(|e| e.to_string())?)?;
        }
        let data = Data(&defs, name);
        let vec3 = |s: &str| vector::<3>(s).map_err(|e| e.to_string());
        let [x, y, z] = vec3(field(&t, "position")?)?;
        let q = mission_rotation(field(&t, "rotation")?).map_err(|e| e.to_string())?;
        let scale = vec3(field(&t, "scale")?)?;
        if scale.iter().any(|v| *v <= 0.) {
            return Err("invalid field scale".into());
        }
        let axis = |i: usize, w| {
            let mut v = [0.; 3];
            v[i] = scale[i];
            let [a, b, c] = rotate(q, v);
            [a, b, c, w]
        };
        let [r, g, b] = vec3(data.text("color")?)?;
        let [dr, dg, db] = if defs.survey.optional_field(name, "powerOffColor")?.is_some() {
            vec3(data.text("powerOffColor")?)?
        } else {
            [0.; 3]
        };
        let n = data.number("numFrames", 1., 64.)?;
        if n.fract() != 0. {
            return Err("fractional field frame count".into());
        }
        let images = (0..n as usize)
            .map(|i| data.text(&format!("texture[{i}]")).map(str::to_owned))
            .collect::<Result<Vec<_>, _>>()?;
        let start = if let Some(index) = layers.windows(images.len()).position(|w| w == images) {
            index
        } else {
            let index = layers.len();
            for image in &images {
                let mut tile = vec![0; 256 * 256 * 4];
                inv.decode_texture(&format!("textures/{image}.png"), &mut tile)
                    .map_err(|e| e.to_string())?;
                out.tiles.extend(tile);
            }
            layers.extend(images);
            index
        };
        out.boxes.push([
            [x, y, z, mask as f32],
            axis(0, on),
            axis(1, off),
            axis(2, data.positive("fadeMS")? * 0.001),
            [r, g, b, data.fraction("baseTranslucency")?],
            [dr, dg, db, data.fraction("powerOffTranslucency")?],
            [
                start as f32,
                n as f32,
                data.positive("framesPerSec")?,
                data.number("scrollSpeed", -1e4, 1e4)? as f32,
            ],
            [
                data.positive("umapping")?,
                data.positive("vmapping")?,
                0.,
                0.,
            ],
        ]);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn visual_state_follows_the_selected_power_callback() {
        for (operation, expected) in [("close", 1.), ("open", 0.)] {
            let mut defs = Definitions::default();
            let name = "ForceFieldBareData::gainPower";
            defs.callbacks(&format!("function {name}(%data,%obj) {{ Parent::gainPower(%data,%obj); %obj.{operation}(); }}")).unwrap();
            assert_eq!(closed(&defs, name).unwrap(), expected);
        }
    }

    #[test]
    #[ignore = "requires local installer"]
    fn stock_field_materials_and_transforms() {
        let inv = Inventory::load(std::path::Path::new(crate::INSTALLER)).unwrap();
        let t = inv.terrain("minotaur").unwrap();
        let f = &t.force_fields;
        assert_eq!(f.boxes.len(), 2);
        assert_eq!(f.tiles.len(), 5 * 256 * 256 * 4);
        let a = f.boxes[0];
        assert_eq!(&a[0][..3], &[-279.186, -426.668, 163.189]);
        assert_eq!([a[1][3], a[2][3], a[3][3]], [1., 0., 1.]);
        assert_eq!(a[4], [1., 0.4, 0., 0.3]);
        assert_eq!(a[6], [0., 5., 10., 15.]);
        assert!((a[2][0].hypot(a[2][1]) - 17.8124).abs() < 0.001);
        assert_eq!(a[3][2], 6.11812);
        for (path, bytes) in &inv.resources {
            if !path.ends_with(".mis") {
                continue;
            }
            let text = String::from_utf8_lossy(bytes);
            let count = text.matches("new ForceFieldBare(").count();
            if count > 0 {
                assert_eq!(
                    read(&inv, &text, &vec![0; count])
                        .unwrap_or_else(|e| panic!("{path}: {e}"))
                        .boxes
                        .len(),
                    count
                );
            }
        }
    }
}
