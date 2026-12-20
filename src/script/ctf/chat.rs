//! Scheduled AI chat responses and spatial voice playback for offline clients.
use super::*;
#[derive(Clone, Default)]
pub(super) struct Queue {
    slots: Vec<Option<(u32, bool, Vec<Val>)>>,
    pub audio: BTreeMap<u32, String>,
}
impl Queue {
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
    animation: Program,
    play: Program,
    profile: crate::settings::StateSound,
    clips: BTreeMap<String, Vec<u8>>,
}
impl Scripts {
    pub fn new(defs: &Definitions, files: &BTreeMap<String, Vec<u8>>) -> Result<Self, String> {
        let mut clips = BTreeMap::new();
        for (path, bytes) in files {
            if let Some(key) = path
                .strip_prefix("audio/voice/male1/")
                .and_then(|p| p.strip_suffix(".wav"))
                .filter(|k| k.starts_with("gbl."))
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
        Ok(Self {
            profile,
            clips,
            animation: Program::objects(defs, "AIPlayAnimSound", &[])?,
            play: Program::objects(defs, "AIPlay3DSound", &[])?,
        })
    }
    pub fn take(&self, h: &mut Host, eye: V, right: V) -> Option<(&[u8], [f32; 2])> {
        while let Some((body, key)) = h.chat.audio.pop_first() {
            let offset = h.actors.get(body.checked_sub(BODY)? as usize)?.state.center - eye;
            let gain = self.profile.gain(offset.length());
            if gain <= 0. {
                continue;
            }
            let Some(clip) = self.clips.get(&key) else {
                continue;
            };
            return Some((clip, [gain, crate::combat::stereo_pan(offset, right)]));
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
