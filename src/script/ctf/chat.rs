//! Scheduled AI chat responses and spatial voice playback for offline clients.
use super::*;
#[derive(Clone, Default)]
pub(in crate::script) struct Queue {
    tags: Vec<String>,
    pub radio: Vec<Vec<Val>>,
    slots: Vec<Option<(u32, bool, Vec<Val>)>>,
    pub audio: BTreeMap<u32, String>,
}
impl Queue {
    pub fn take_scheduled(&mut self, slot: u8) -> Option<(&'static str, Vec<Val>)> {
        let (_, animation, args) = self.slots.get_mut(slot as usize)?.take()?;
        Some((
            if animation {
                "AIPlayAnimSound"
            } else {
                "AIPlay3DSound"
            },
            args,
        ))
    }

    pub fn schedule(
        &mut self,
        timers: &mut Events,
        ms: f32,
        client: u32,
        name: &str,
        args: &[Val],
    ) -> Result<Val, String> {
        let animation = match name.to_ascii_lowercase().as_str() {
            "aiplayanimsound" => true,
            "aiplay3dsound" => false,
            _ => return Err(format!("unknown chat schedule {name}")),
        };
        let i = self
            .slots
            .iter()
            .position(Option::is_none)
            .unwrap_or(self.slots.len());
        let handle = timers.schedule(
            ms,
            Action::CtfVoice(i.try_into().map_err(|_| "chat schedule limit")?),
        )?;
        if i == self.slots.len() {
            self.slots.push(None);
        }
        self.slots[i] = Some((client, animation, args.to_vec()));
        Ok(handle)
    }
    pub fn cancel(&mut self, timers: &mut Events, client: u32, body: u32) {
        for (i, slot) in self.slots.iter_mut().enumerate() {
            if matches!(slot,Some((id,..)) if *id==client) {
                *slot = None;
                timers.cancel_action(Action::CtfVoice(i as u8));
            }
        }
        self.audio.remove(&body);
    }
}
pub(super) struct Scripts {
    pub process: Program,
    pub defaults: [Program; 2],
    pub submit: [Program; 2],
    pub timeout: Program,
    pub reset: Program,
    animation: Program,
    play: Program,
    voices: Voices,
}
pub(in crate::script) struct Voices {
    profile: crate::settings::StateSound,
    clips: BTreeMap<String, Vec<u8>>,
}
impl Voices {
    pub fn new(defs: &Definitions, files: &BTreeMap<String, Vec<u8>>) -> Result<Self, String> {
        let mut clips = BTreeMap::new();
        for (path, bytes) in files {
            if let Some(key) = path
                .strip_prefix("audio/voice/male1/")
                .and_then(|p| p.strip_suffix(".wav"))
                .filter(|k| k.starts_with("gbl.") || k.starts_with("avo.deathcry_"))
            {
                clips.insert(
                    key.into(),
                    crate::audio::playable(bytes)
                        .map_err(|e| e.to_string())?
                        .into_owned(),
                );
            }
        }
        let profile = crate::settings::StateSound::from_description(
            defs,
            "AudioClosest3d",
            String::new(),
            0,
            crate::combat::Weapon::Disc,
        )?;
        Ok(Self { profile, clips })
    }
    pub fn mix(&self, key: &str, offset: V, right: V) -> Option<(&[u8], [f32; 2])> {
        let gain = self.profile.gain(offset.length());
        let clip = self.clips.get(key)?;
        (gain > 0.).then_some((clip, [gain, crate::combat::stereo_pan(offset, right)]))
    }
}
impl Scripts {
    pub fn new(defs: &Definitions, files: &BTreeMap<String, Vec<u8>>) -> Result<Self, String> {
        Ok(Self {
            defaults: [
                Program::load(defs, "chatDefaults")?,
                Program::load(defs, "chatLimits")?,
            ],
            submit: [
                Program::load(defs, "serverCmdMessageSent")?,
                Program::load(defs, "serverCmdTeamMessageSent")?,
            ],
            timeout: Program::load(defs, "GameConnection::spamMessageTimeout")?,
            reset: Program::load(defs, "GameConnection::spamReset")?,
            process: Program::objects(defs, "AIProcessMessageTable", &[])?,
            voices: Voices::new(defs, files)?,
            animation: Program::objects(defs, "AIPlayAnimSound", &[])?,
            play: Program::objects(defs, "AIPlay3DSound", &[])?,
        })
    }
    pub fn take(&self, h: &mut Host, eye: V, right: V) -> Option<(&[u8], [f32; 2])> {
        while let Some((body, key)) = h.chat.audio.pop_first() {
            let source = if body == PLAYER {
                h.center
            } else if let Some(actor) = body
                .checked_sub(BODY)
                .and_then(|i| h.actors.get(i as usize))
            {
                actor.state.center
            } else {
                continue;
            };
            let offset = source - eye;
            if let Some(voice) = self.voices.mix(&key, offset, right) {
                return Some(voice);
            }
        }
        None
    }
    pub fn run(&self, h: &mut Host, f: &mut Fields, slot: u8) -> Result<(), String> {
        if let Some((_, animation, args)) = h.chat.slots[slot as usize].take() {
            let script = if animation {
                &self.animation
            } else {
                &self.play
            };
            script.run(h, f, &args)?;
        }
        Ok(())
    }
}

impl Queue {
    pub fn intern(&mut self, tag: &str) -> Val {
        let id = self.tags.iter().position(|s| s == tag).unwrap_or_else(|| {
            self.tags.push(tag.into());
            self.tags.len() - 1
        });
        Text(format!("#{}", id + 1))
    }
    pub fn resolve(&self, tag: &str) -> Result<Val, String> {
        tag.strip_prefix('#')
            .and_then(|n| n.parse::<usize>().ok())
            .and_then(|id| id.checked_sub(1))
            .and_then(|id| self.tags.get(id))
            .cloned()
            .map(Text)
            .ok_or("unknown chat tag".into())
    }
}
pub(super) fn register(defs: &mut Definitions, bytes: &[u8]) -> Result<(), String> {
    let source = String::from_utf8_lossy(bytes);
    let tokens = lex(&source)?;
    let mut t = &tokens[..];
    let mut body = vec!["(", ")", "{"];
    while !t.is_empty() {
        if t[0] == "{" {
            t = &t[body_end(t)? + 1..];
            continue;
        }
        if t.starts_with(&["installChatItem", "("]) && t.get(2).is_some_and(|x| x.starts_with('\''))
        {
            let end = t
                .iter()
                .position(|x| *x == ";")
                .ok_or("short chat declaration")?;
            body.extend(["installChatItem", "(", "addTaggedString", "(", t[2], ")"]);
            body.extend_from_slice(&t[3..=end]);
            t = &t[end + 1..];
        } else {
            t = &t[1..];
        }
    }
    body.push("}");
    defs.register("registerChatItems", &body);
    defs.table_assignments(&source, "initChatIds", |k| {
        matches!(k, "$MinChatItemId" | "$MaxChatItemId")
    })
}
pub(super) fn install(defs: &Definitions, h: &mut Host, f: &mut Fields) -> Result<(), String> {
    for entry in ["initChatIds", "registerChatItems"] {
        Program::objects(defs, entry, &[])?.run_with_budget(h, f, &[], 40000)?;
    }
    Ok(())
}
