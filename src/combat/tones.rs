//! A local GameConnection receives seeker changes. Its scripts own the
//! handles, while AppKit plays the corresponding non-spatial voices.
use super::{Combat, Weapon};
use crate::{
    script::runtime::{Fields, Native, Val},
    settings::{ClientTone, Seeker},
};

#[derive(Default)]
pub(crate) struct Audio {
    fields: Fields,
    active: Option<usize>,
    pub mask: u32,
}
struct Mixer<'a> {
    profiles: &'a [ClientTone],
    mask: u32,
}
const CONNECTION: u32 = 1;
impl Native for Mixer<'_> {
    fn field(&self, object: &Val, key: &str) -> Result<Val, String> {
        if *object == Val::Object(CONNECTION) {
            Ok(Val::Empty)
        } else {
            Err(format!("unknown client field {key}"))
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (None, "alxplay", [Val::Text(profile), Val::Num(0.), Val::Num(0.), Val::Num(0.)]) => {
                let slot = self
                    .profiles
                    .iter()
                    .position(|s| s.name.eq_ignore_ascii_case(profile))
                    .ok_or_else(|| format!("unknown tone {profile}"))?;
                self.mask |= 1 << slot;
                Ok(Val::Num((slot + 1) as f32))
            }
            (None, "alxstop", [Val::Num(handle)])
                if *handle >= 1.
                    && *handle <= self.profiles.len() as f32
                    && handle.fract() == 0. =>
            {
                self.mask &= !(1 << (*handle as usize - 1));
                Ok(Val::Empty)
            }
            _ => Err(format!("unsupported local audio call {name} {args:?}")),
        }
    }
}
impl Audio {
    fn update(&mut self, r: &Seeker, next: Option<usize>) -> Result<(), String> {
        if next == self.active {
            return Ok(());
        }
        let mut mixer = Mixer {
            profiles: &r.tones,
            mask: self.mask,
        };
        for (stage, state) in [(self.active, "false"), (next, "true")] {
            if let Some(i) = stage {
                r.callbacks[i].run(
                    &mut mixer,
                    &mut self.fields,
                    &[Val::Object(CONNECTION), Val::Text(state.into())],
                )?;
            }
        }
        self.mask = mixer.mask;
        self.active = next;
        Ok(())
    }
}
impl Combat {
    pub(super) fn sync_client_tones(&mut self) {
        let Some(r) = self.settings.seeker.as_ref() else {
            return;
        };
        let t = &mut self.tracking;
        let stage = if self.status.health <= 0.
            || self.unarmed
            || self.status.weapon != Weapon::Missile
            || self.in_station
        {
            None
        } else if t.locked.is_some() {
            Some(1)
        } else if t.searching() {
            Some(0)
        } else {
            None
        };
        if let Err(e) = t.audio.update(r, stage) {
            t.audio = Audio::default();
            if !self.callback_error {
                eprintln!("Seeker audio callback failed {e}");
            }
            self.callback_error = true;
        }
    }
}
