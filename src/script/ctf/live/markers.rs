use super::*;
use crate::script::Value;

// Fixed-size snapshot for the native overlay. A zero image means hidden.
#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct Objective {
    pub position: [f32; 3],
    pub image: u32,
    pub color: [u8; 4],
    pub modulated: u32,
    pub distance: u32,
    pub name: [u8; 32],
}

pub(super) struct Style {
    bit: i32,
    image: [u32; 2],
    modulated: bool,
    distance: bool,
    name: bool,
}

impl Style {
    pub(super) fn read(defs: &Definitions, block: &str) -> Result<Self, String> {
        for index in 0..32 {
            let get = |key: &str| {
                defs.survey
                    .optional_field(block, &format!("{key}[{index}]"))
            };
            let enabled = |key| -> Result<bool, String> {
                Ok(match get(key)? {
                    Some(Value::Symbol(v)) => v.eq_ignore_ascii_case("true"),
                    Some(Value::Number(n)) => *n != 0.,
                    _ => false,
                })
            };
            if !enabled("hudRenderAlways")? || !enabled("hudRenderCenter")? {
                continue;
            }
            let image = |key| -> Result<u32, String> {
                let Some(Value::Text(name)) = get(key)? else {
                    return Err(format!("missing {block}.{key}"));
                };
                let path = format!("textures/{name}.png");
                crate::PLAYER_PATHS[..crate::PLAYER_IMAGES]
                    .iter()
                    .position(|p| p.eq_ignore_ascii_case(&path))
                    .map(|i| i as u32)
                    .ok_or(format!("missing objective icon {path}"))
            };
            return Ok(Self {
                bit: 1 << index,
                image: [image("hudImageNameEnemy")?, image("hudImageNameFriendly")?],
                modulated: enabled("hudRenderModulated")?,
                distance: enabled("hudRenderDistance")?,
                name: enabled("hudRenderName")?,
            });
        }
        Err(format!("missing centered HUD image for {block}"))
    }

    fn visible(&self, host: &Host, id: u32, team: u32) -> bool {
        let mask = |key: &str| {
            host.targets
                .get(&id)
                .and_then(|t| t.get(key))
                .and_then(|v| v.bits().ok())
                .unwrap_or_default()
        };
        host.hidden.get(&id) != Some(&true)
            && mask("settargetrendermask") & self.bit != 0
            && mask("settargetalwaysvismask") & (1 << team) != 0
    }
}

impl Live {
    pub(crate) fn objectives(&self, team: u32) -> [Objective; 4] {
        let mut out = [Objective::default(); 4];
        for (slots, flag) in out.as_chunks_mut::<2>().0.iter_mut().zip(&self.flags) {
            let Some(Object(base)) = self.fields.get(flag.id, "waypoint") else {
                continue;
            };
            let V(x, y, z) = flag.position;
            for ((slot, style), (id, position)) in slots
                .iter_mut()
                .zip(&self.scripts.icons)
                .zip([(flag.id, [x, y, z]), (*base, flag.mount.home.position)])
            {
                if !style.visible(&self.host, id, team) {
                    continue;
                }
                let target = &self.host.targets[&id];
                let Some(Num(group)) = target.get("settargetsensorgroup") else {
                    continue;
                };
                let friendly = *group == team as f32;
                let Some((_, _, color)) =
                    self.host.colors.iter().rev().find(|(viewer, mask, _)| {
                        u32::from(*viewer) == team && mask & (1 << *group as u32) != 0
                    })
                else {
                    continue;
                };
                for (channel, value) in slot.color.iter_mut().zip(color.split_whitespace()) {
                    *channel = value.parse().unwrap_or_default();
                }
                slot.position = position;
                slot.image = style.image[friendly as usize];

                slot.modulated = style.modulated.into();
                slot.distance = style.distance.into();
                if style.name {
                    if let Some(Text(label)) = target.get("settargetname") {
                        for (dst, src) in slot.name.iter_mut().take(31).zip(label.bytes()) {
                            *dst = src
                        }
                    }
                }
            }
        }
        out
    }
}
