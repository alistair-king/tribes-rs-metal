//! Stage the client request and server-side scriptKill call, then submit
//! the resulting sourceless hit to the normal armour damage callback.
use super::*;

pub(super) struct RespawnCommand {
    key: Program,
    server: Program,
}
impl RespawnCommand {
    pub(super) fn new(defs: &Definitions) -> Result<Self, String> {
        Ok(Self {
            key: Program::load(defs, "suicide")?,
            server: Program::scene(defs, "serverCmdSuicide", &[], &[(PLAYER, "Player")])?,
        })
    }
}
#[derive(Default)]
struct Request {
    sent: bool,
    pos: V,
    damage: Option<(V, f32, f32)>,
    invincible: Option<bool>,
}
impl Native for Request {
    fn call(&mut self, id: Option<u32>, method: &str, args: &[Val]) -> Result<Val, String> {
        match (id, method, args) {
            (None, "commandtoserver", [Text(cmd)]) if cmd.eq_ignore_ascii_case("suicide") => {
                self.sent = true
            }
            (None, "isobject", [v]) => return Ok(Num(matches!(v, Object(PLAYER)) as u8 as f32)),
            (Some(PLAYER), "getposition", []) => return Ok(Vector(self.pos)),
            (Some(PLAYER), "setinvincible", [flag]) => self.invincible = Some(flag.truth()),
            (Some(PLAYER), "getdatablock", []) => return Ok(Object(ARMOUR)),
            (
                Some(ARMOUR),
                "damageobject",
                [Object(PLAYER), Num(0.), Vector(pos), Num(amount), Num(kind)],
            ) if amount.is_finite() && *amount > 0. => self.damage = Some((*pos, *amount, *kind)),
            _ => {
                return Err(format!(
                    "unsupported scriptKill request {id:?} {method} {args:?}"
                ))
            }
        }
        Ok(Empty)
    }
}
impl Live {
    pub(crate) fn request_respawn(&self, c: &mut Combat, pos: V) -> Result<(), String> {
        let scripts = &self.scripts.respawn_command;
        let mut host = Request {
            pos,
            ..Default::default()
        };
        let mut fields = Fields::default();
        scripts.key.run(&mut host, &mut fields, &[Num(1.)])?;
        if !host.sent {
            return Ok(());
        }
        fields.put(
            CLIENT,
            "player",
            if c.status.health > 0. {
                Object(PLAYER)
            } else {
                Empty
            },
        );
        fields.put(PLAYER, "client", Object(CLIENT));
        for key in ["$MatchStarted", "$DamageType::Suicide"] {
            fields.global(key, self.fields.global_value(key).cloned().unwrap_or(Empty));
        }
        scripts
            .server
            .run(&mut host, &mut fields, &[Object(CLIENT)])?;
        if let Some(value) = host.invincible {
            c.match_state.invincible = value;
        }
        if let Some((point, amount, kind)) = host.damage {
            c.sourceless_damage(point, amount, kind, c.damage_flash);
            if c.callback_error {
                return Err("scriptKill damage failed".into());
            }
        }
        Ok(())
    }
}
