//! Local client and server callbacks for the backpack key. Only the two
//! backpack commands may cross this offline command boundary.
use super::{
    pack::{backpack_slot, ITEMS},
    Definitions, Pack,
};
use crate::script::runtime::{Fields, Native, Program, Val};

const CLIENT: u32 = 1;
const PLAYER: u32 = 2;
const IMAGE: u32 = 3;
const ITEM: u32 = 4;

#[derive(Debug)]
pub(crate) struct Scripts {
    key: Program,
    start: Program,
    end: Program,
    slot: f32,
}

#[derive(Default)]
struct Key {
    command: Option<(String, Val)>,
}
impl Native for Key {
    fn lookup(&self, name: &str) -> Result<Val, String> {
        match name {
            "backpack" => Ok(Val::Text(name.into())),
            _ => Err(format!("unknown backpack key variable {name}")),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        if let (None, "commandtoserver", [Val::Text(command), data]) = (id, name, args) {
            if self.command.is_some() {
                return Err("multiple backpack commands".into());
            }
            self.command = Some((command.to_ascii_lowercase(), data.clone()));
            return Ok(Val::Empty);
        }
        Err(format!("unsupported backpack input {name}"))
    }
}

pub(crate) enum Command {
    Throw,
    Detonate { ms: u32, cue: bool },
}
struct Host {
    slot: f32,
    pack: Option<Pack>,
    trigger: bool,
    requested: Option<bool>,
    satchel: Option<Command>,
    cue: bool,
}
impl Native for Host {
    fn lookup(&self, key: &str) -> Result<Val, String> {
        match key {
            "satchelchargeexplosionsound" | "grenade" | "beacon" => Ok(Val::Text(key.into())),
            _ => Err(format!("unknown backpack variable {key}")),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        match (id, name, args) {
            (Some(i), "onuse", [Object(PLAYER)]) if i == ITEM + Pack::Satchel as u32 => {
                self.satchel = Some(Command::Throw);
                Ok(Empty)
            }
            (Some(PLAYER), "playaudio", [Num(0.), Text(s)])
                if s.eq_ignore_ascii_case("SatchelChargeExplosionSound") =>
            {
                self.cue = true;
                Ok(Empty)
            }
            (None, "schedule", [Num(delay), Object(PLAYER), Text(method), Object(PLAYER)])
                if method.eq_ignore_ascii_case("detonateSatchelCharge")
                    && delay.fract() == 0.
                    && (1. ..=60000.).contains(delay) =>
            {
                self.satchel = Some(Command::Detonate {
                    ms: *delay as u32,
                    cue: self.cue,
                });
                Ok(Num(1.))
            }
            (Some(CLIENT), "getcontrolobject", []) => Ok(Object(PLAYER)),
            (Some(PLAYER), "getobjectmount", []) => Ok(Num(0.)),
            (Some(PLAYER), "getmountedimage", [Num(slot)]) => {
                Ok(if *slot == self.slot && self.pack.is_some() {
                    Object(IMAGE)
                } else {
                    Num(0.)
                })
            }
            (Some(IMAGE), "getid", []) => Ok(Object(IMAGE)),
            (Some(id), "getname", []) if self.pack.is_some_and(|p| id == ITEM + p as u32) => Ok(
                Text(ITEMS[self.pack.ok_or("missing pack")? as usize].into()),
            ),
            (Some(PLAYER), "getimagetrigger", [Num(slot)]) if *slot == self.slot => {
                Ok(Num(u8::from(self.requested.unwrap_or(self.trigger)) as f32))
            }
            (Some(PLAYER), "setimagetrigger", [Num(slot), v])
                if *slot == self.slot && self.pack.is_some() =>
            {
                self.requested = Some(v.truth());
                Ok(Empty)
            }
            _ => Err(format!("unsupported backpack call {id:?}.{name} {args:?}")),
        }
    }
}
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Effect {
    pub trigger: Option<bool>,
    pub deploy: bool,
}
impl Scripts {
    pub(crate) fn read(defs: &Definitions) -> Result<Self, String> {
        // SatchelCharge::onUse runs in the item host, which supplies throw physics.
        let blocks = ITEMS
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != Pack::Satchel as usize)
            .map(|(i, &name)| (ITEM + i as u32, name))
            .collect::<Vec<_>>();
        Ok(Self {
            key: Program::load(defs, "useBackPack")?,
            start: Program::scene(
                defs,
                "ServerCmdStartUseBackpack",
                &blocks,
                &[(PLAYER, "Player")],
            )?,
            end: Program::load(defs, "ServerCmdEndUseBackpack")?,
            slot: backpack_slot(defs)?,
        })
    }
    #[cfg(test)]
    pub fn input(
        &self,
        down: bool,
        pack: Option<Pack>,
        trigger: bool,
        station: bool,
        deploy: bool,
    ) -> Result<Effect, String> {
        self.input_with_charge(down, pack, trigger, station, deploy, None)
            .map(|v| v.0)
    }
    pub fn input_with_charge(
        &self,
        down: bool,
        pack: Option<Pack>,
        trigger: bool,
        station: bool,
        deploy: bool,
        armed: Option<bool>,
    ) -> Result<(Effect, Option<Command>), String> {
        use Val::*;
        let mut key = Key::default();
        self.key.run(
            &mut key,
            &mut Fields::default(),
            &[Num(u8::from(down) as f32)],
        )?;
        let Some((command, data)) = key.command else {
            return Ok((
                Effect {
                    trigger: None,
                    deploy,
                },
                None,
            ));
        };
        let mut host = Host {
            slot: self.slot,
            pack,
            trigger,
            requested: None,
            satchel: None,
            cue: false,
        };
        let mut fields = Fields::default();
        fields.put(CLIENT, "deployPack", Num(u8::from(deploy) as f32));
        fields.put(PLAYER, "client", Object(CLIENT));
        fields.put(PLAYER, "station", if station { Num(1.) } else { Empty });
        fields.put(PLAYER, "inStation", Num(u8::from(station) as f32));
        if let Some(value) = armed {
            fields.put(PLAYER, "thrownChargeId", Object(20));
            fields.put(20, "armed", Num(value as u8 as f32));
        } else {
            fields.put(PLAYER, "thrownChargeId", Num(0.));
        }
        if let Some(kind) = pack {
            let item = ITEM + kind as u32;
            fields.put(IMAGE, "item", Object(item));
            fields.put(item, "image", Object(IMAGE));
            fields.put(PLAYER, &format!("inv[{}]", ITEMS[kind as usize]), Num(1.));
        }
        match command.as_str() {
            "startusebackpack" => {
                self.start
                    .run(&mut host, &mut fields, &[Object(CLIENT), data])?
            }
            "endusebackpack" => self.end.run(&mut host, &mut fields, &[Object(CLIENT)])?,
            _ => return Err(format!("unsupported backpack command {command}")),
        };
        Ok((
            Effect {
                trigger: host.requested,
                deploy: fields.get(CLIENT, "deployPack").is_some_and(Val::truth),
            },
            host.satchel,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn remote_command_respects_script_delay_and_optional_audio() {
        for cue in [false, true] {
            let mut host = Host {
                slot: 0.,
                pack: None,
                trigger: false,
                requested: None,
                satchel: None,
                cue: false,
            };
            let sound = if cue {
                r#"%owner.playAudio(0,SatchelChargeExplosionSound);"#
            } else {
                ""
            };
            Program::test(&format!(
                r#"(%owner){{ {sound} schedule(124,%owner,"detonateSatchelCharge",%owner); }}"#
            ))
            .run(&mut host, &mut Fields::default(), &[Val::Object(PLAYER)])
            .unwrap();
            assert!(matches!(host.satchel,Some(Command::Detonate{ms:124,cue:c})if c==cue));
        }
    }
    #[test]
    #[ignore = "requires local installer"]
    fn controls_player_use_and_pack_onuse_drive_the_trigger() {
        let mut files = std::collections::BTreeMap::new();
        crate::Inventory::visit_scripts(std::path::Path::new(crate::INSTALLER), |name, bytes| {
            if Definitions::selected(name) || name == "scripts/inventory.cs" {
                files.insert(name.to_string(), bytes.to_vec());
            }
        })
        .unwrap();
        let link = |path: &str, before: &str, after: &str| {
            let mut files = files.clone();
            if !path.is_empty() {
                let file = files.get_mut(path).unwrap();
                let source = String::from_utf8(file.clone()).unwrap();
                assert!(source.contains(before));
                *file = source.replace(before, after).into_bytes();
            }
            let mut defs = Definitions::load(&files).unwrap();
            defs.callbacks(std::str::from_utf8(&files["scripts/inventory.cs"]).unwrap())
                .unwrap();
            Scripts::read(&defs).unwrap()
        };
        let stock = link("", "", "");
        for pack in [
            Pack::Ammo,
            Pack::Energy,
            Pack::Repair,
            Pack::Shield,
            Pack::Cloak,
            Pack::Jammer,
            Pack::Motion,
            Pack::Pulse,
            Pack::Inventory,
        ] {
            for current in [false, true] {
                let result = stock.input(true, Some(pack), current, false, true).unwrap();
                assert_eq!(
                    result,
                    Effect {
                        trigger: Some(!current),
                        deploy: false
                    },
                    "{pack:?}"
                );
                assert_eq!(
                    stock
                        .input(false, Some(pack), current, false, false)
                        .unwrap(),
                    Effect {
                        trigger: None,
                        deploy: true
                    }
                );
                assert_eq!(
                    stock.input(true, Some(pack), current, true, true).unwrap(),
                    Effect::default()
                );
            }
        }
        assert_eq!(
            stock.input(true, None, false, false, false).unwrap(),
            Effect::default()
        );
        let shield = Some(Pack::Shield);
        let forced = link(
            "scripts/pack.cs",
            "!%obj.getImageTrigger($BackpackSlot)",
            "false",
        );
        assert_eq!(
            forced
                .input(true, shield, false, false, false)
                .unwrap()
                .trigger,
            Some(false)
        );
        let failed = link(
            "scripts/pack.cs",
            "!%obj.getImageTrigger($BackpackSlot));",
            "true); %obj.unsupported();",
        );
        assert!(failed.input(true, shield, false, false, false).is_err());
        let controls = "scripts/controldefaults.cs";
        let no_release = link(
            controls,
            "%client.deployPack = true;",
            "%client.deployPack = false;",
        );
        assert!(
            !no_release
                .input(false, shield, false, false, false)
                .unwrap()
                .deploy
        );
        let reroute = link(controls, "'startUseBackpack'", "'endUseBackpack'");
        assert_eq!(
            reroute.input(true, shield, false, false, false).unwrap(),
            Effect {
                trigger: None,
                deploy: true
            }
        );
    }
}
