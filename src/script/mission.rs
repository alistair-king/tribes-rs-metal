use super::load::body_end;
pub(super) fn group<'a>(t: &'a [&'a str], name: &str) -> Result<&'a [&'a str], String> {
    let i = t
        .windows(6)
        .position(|w| {
            w[0] == "new"
                && w[1].eq_ignore_ascii_case("SimGroup")
                && w[3].eq_ignore_ascii_case(name)
                && w[5] == "{"
        })
        .ok_or_else(|| format!("missing group {name}"))?
        + 5;
    Ok(&t[i + 1..i + body_end(&t[i..])?])
}
pub(super) fn field<'a>(t: &'a [&'a str], name: &str) -> Result<&'a str, String> {
    t.windows(3)
        .find(|w| w[0].eq_ignore_ascii_case(name) && w[1] == "=")
        .map(|w| w[2].trim_matches('"'))
        .ok_or_else(|| format!("missing mission field {name}"))
}

#[derive(Clone)]
pub(crate) struct FlagMount {
    node: u32,
    offset: [f32; 3],
    pub home: crate::Shape,
}
impl FlagMount {
    pub fn read(
        defs: &super::Definitions,
        image: &str,
        home: crate::Shape,
    ) -> Result<Self, String> {
        use super::Value;
        let read = |key| defs.survey.field(image, key);
        let Value::Number(n) = read("mountPoint")? else {
            return Err("missing flag mount".into());
        };
        if !(0. ..=31.).contains(n) || n.fract() != 0. {
            return Err("invalid flag mount".into());
        }
        let Value::Text(offset) = read("offset")? else {
            return Err("missing flag offset".into());
        };
        let Value::Text(file) = read("shapeFile")? else {
            return Err("missing flag shape".into());
        };
        if !home.file.eq_ignore_ascii_case(file) {
            return Err("distinct carry model needs a separate mesh".into());
        }
        Ok(Self {
            node: *n as u32,
            home,
            offset: crate::interior::vector(offset).map_err(|_| "invalid flag offset")?,
        })
    }
}
impl FlagMount {
    pub fn pose(
        &self,
        rig: &crate::shape::armour::AimRig,
        view: &crate::movement::ChaseView,
    ) -> Option<[f32; 8]> {
        use crate::shape::{armour::compose_rotation, axis_rotation, rotate};
        let index = *rig.mounts.get(&self.node)?;
        if index >= view.pose.count as usize {
            return None;
        }
        let [a, b, c, d, x, y, z, _] = view.pose.bones[index];
        let bone = [a, b, c, d];
        let yaw = axis_rotation([0., 0., 1.], (-view.body[10]).atan2(view.body[9])).ok()?;
        let q = compose_rotation(yaw, bone).ok()?;
        let local = rotate(bone, self.offset);
        let attachment = rotate(yaw, [x + local[0], y + local[1], z + local[2]]);
        // Cancel the baked home transform before applying the animated mount.
        let [a, b, c, d] = self.home.rotation;
        let q = compose_rotation(q, [-a, -b, -c, d]).ok()?;
        let pivot = rotate(q, self.home.position);
        let [x, y, z] = std::array::from_fn(|i| view.body[i] + attachment[i] - pivot[i]);
        Some([q[0], q[1], q[2], q[3], x, y, z, 1.])
    }
}
pub(crate) fn supports(bytes: &[u8], mode: &str) -> bool {
    String::from_utf8_lossy(&bytes[..bytes.len().min(500)])
        .lines()
        .any(|line| {
            line.split_once('=').is_some_and(|(key, types)| {
                key.trim_start_matches('/')
                    .trim()
                    .eq_ignore_ascii_case("MissionTypes")
                    && types
                        .split_whitespace()
                        .any(|t| t.eq_ignore_ascii_case(mode))
            })
        })
}

pub(super) fn object_bodies<'a>(
    tokens: &'a [&'a str],
    class: &str,
) -> Result<Vec<&'a [&'a str]>, String> {
    let mut bodies = Vec::new();
    for (i, w) in tokens.windows(3).enumerate() {
        if w[0] != "new" || !w[1].eq_ignore_ascii_case(class) || w[2] != "(" {
            continue;
        }
        let t = &tokens[i + 3..];
        let start = t
            .iter()
            .take(3)
            .position(|s| *s == "{")
            .ok_or("missing mission object body")?;
        let t = &t[start..];
        let t = &t[..body_end(t)?];
        bodies.push(t);
    }
    Ok(bodies)
}

pub(super) fn enabled(t: &[&str], mode: &str) -> bool {
    field(t, "missionTypesList").map_or(true, |types| {
        types.is_empty()
            || types
                .split_whitespace()
                .any(|v| v.eq_ignore_ascii_case(mode))
    })
}
