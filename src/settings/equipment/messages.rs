//! Offline ServerMessage transport. Scripts register and dispatch callbacks,
//! split the audio tag, enforce the duration limit and append the HUD line.
use super::{Definitions, Fields, Native, Preview, Program, Val};

const HUD: u32 = 10;
const SOURCE: u32 = 11;
const INVENTORY: u32 = 12;
const VEHICLE: u32 = 13;
const BACKPACK: u32 = 14;
#[derive(Default)]
struct Dialogs {
    inventory: bool,
    clear_icon: bool,
    hide_pack: bool,
}
type Clips = std::collections::BTreeMap<String, crate::audio::MessageClip>;

#[derive(Default, Clone, Debug, PartialEq)]
pub(crate) struct Notice {
    pub line: String,
    color_index: usize,
    breaks: Vec<(usize, usize)>,
    pub sound: Option<String>,
    pub pitch: Option<f32>,
}
impl Notice {
    // Preserve the flat string used by diagnostics and the colour of each
    // server packet delivered in the same frame.
    pub fn append(&mut self, other: Self) {
        if !other.line.is_empty() {
            if self.line.is_empty() {
                self.color_index = other.color_index;
            } else {
                self.line.push(' ');
                self.breaks.push((self.line.len(), other.color_index));
            }
            let offset = self.line.len();
            self.line.push_str(&other.line);
            self.breaks
                .extend(other.breaks.into_iter().map(|(i, c)| (offset + i, c)));
        }
        if self.sound.is_none() {
            self.sound = other.sound;
            self.pitch = other.pitch;
        }
    }
    pub fn rows(&self) -> impl Iterator<Item = (&str, usize)> {
        let starts = std::iter::once((0, self.color_index)).chain(self.breaks.iter().copied());
        let ends = self
            .breaks
            .iter()
            .map(|(i, _)| i - 1)
            .chain(std::iter::once(self.line.len()));
        starts.zip(ends).map(|((i, c), j)| (&self.line[i..j], c))
    }
}
#[derive(Debug)]
pub(super) struct Feedback {
    send: Program,
    radio: Program,
    chat: Program,
    receive: Program,
    registered: Fields,
    clips: std::sync::Arc<Clips>,
}
impl super::Scripts {
    pub fn death_messages(
        &self,
        packets: &[Vec<Val>],
        open: bool,
        visibility: &mut super::Visibility,
        icon: &mut u32,
    ) -> Result<bool, String> {
        let mut dialogs = Dialogs {
            inventory: open,
            ..Default::default()
        };
        for args in packets {
            self.feedback
                .deliver(args, &mut None, &mut Notice::default(), &mut dialogs)?;
        }
        if dialogs.clear_icon {
            *icon = 0
        }
        if dialogs.hide_pack {
            visibility.backpack(false, false)
        }
        Ok(open && !dialogs.inventory)
    }
    pub fn client_notice(&self, messages: &[Vec<Val>]) -> Result<Notice, String> {
        let mut notice = Notice::default();
        for args in messages {
            self.feedback
                .deliver(args, &mut None, &mut notice, &mut Dialogs::default())?;
        }
        Ok(notice)
    }
    pub fn chat_notice(&self, packet: &[Val]) -> Result<Notice, String> {
        let [sender, voice, pitch, Val::Text(template), params @ ..] = packet else {
            return Err("invalid chat command".into());
        };
        let message = expand(template, params)?;
        let mut host = Host {
            clips: Some(&self.feedback.clips),
            ..Default::default()
        };
        let mut fields = self.feedback.registered.clone();
        let id = sender.number()? as u32;
        fields.global(&format!("$PlayerList[{id}]"), Val::Object(id));
        fields.put(id, "chatMuted", Val::Num(0.));
        self.feedback.chat.forward(
            &mut host,
            &mut fields,
            &[
                sender.clone(),
                Val::Text(voice.text()?),
                pitch.clone(),
                Val::Text(message),
            ],
        )?;
        Ok(host.notice)
    }
    pub fn radio_notice(&self, packet: &[Val]) -> Result<Notice, String> {
        let [sender, Val::Text(template), name, message, keys, voice, pitch] = packet else {
            return Err("invalid radio command".into());
        };
        let mut host = Host {
            clips: Some(&self.feedback.clips),
            ..Default::default()
        };
        let expanded = expand(template, &[name.clone(), message.clone()])?;
        let mut fields = self.feedback.registered.clone();
        let id = sender.number()? as u32;
        fields.global(&format!("$PlayerList[{id}]"), Val::Object(id));
        fields.put(id, "chatMuted", Val::Num(0.));
        self.feedback.radio.forward(
            &mut host,
            &mut fields,
            &[
                sender.clone(),
                Val::Text(expanded),
                name.clone(),
                message.clone(),
                keys.clone(),
                voice.clone(),
                pitch.clone(),
            ],
        )?;
        Ok(host.notice)
    }
    pub fn message_clip(&self, name: &str) -> Option<&[u8]> {
        self.feedback.clips.get(name)?.samples()
    }
}
fn duration_ms(wav: &[u8]) -> Option<f32> {
    if wav.len() < 44
        || &wav[..4] != b"RIFF"
        || &wav[8..16] != b"WAVEfmt "
        || wav[20..22] != [1, 0]
        || &wav[36..40] != b"data"
    {
        return None;
    }
    let rate = u32::from_le_bytes(wav[28..32].try_into().ok()?);
    let bytes = u32::from_le_bytes(wav[40..44].try_into().ok()?);
    if rate == 0 || bytes == 0 || bytes as usize > wav.len() - 44 {
        return None;
    }
    Some(1000. * bytes as f32 / rate as f32)
}
impl Feedback {
    pub(super) fn read(defs: &Definitions, inv: &crate::Inventory) -> Result<Self, String> {
        let mut registered = Fields::default();
        defs.register_messages(&mut Host::default(), &mut registered)?;
        if defs.functions.contains_key("voicebindingpreferences") {
            Program::load(defs, "voiceBindingPreferences")?.run(
                &mut Host {
                    custom_binds: inv.resources.contains_key("prefs/customvoicebinds.cs"),
                    ..Default::default()
                },
                &mut registered,
                &[],
            )?;
        }
        Ok(Self {
            registered,
            clips: inv.message_audio.clone(),
            send: Program::load(defs, "messageClient")?,
            radio: Program::load(defs, "clientCmdCannedChatMessage")?,
            chat: Program::load(defs, "clientCmdChatMessage")?,
            receive: Program::with_callbacks(
                defs,
                "clientCmdServerMessage",
                &[("deploySensor", HUD, "HudPulsingBitmap")],
                &[
                    "defaultMessageCallback",
                    "clientDeploySensorRed",
                    "clientDeploySensorGrn",
                    "clientDeploySensorOff",
                    "clientPackIconOff",
                    "closeHud",
                ],
            )?,
        })
    }
    pub(super) fn dispatch(&self, preview: &mut Preview, args: &[Val]) -> Result<(), String> {
        self.deliver(
            args,
            &mut preview.color,
            &mut preview.notice,
            &mut Dialogs::default(),
        )
    }
    fn deliver(
        &self,
        args: &[Val],
        color: &mut Option<[f32; 3]>,
        notice: &mut Notice,
        dialogs: &mut Dialogs,
    ) -> Result<(), String> {
        // Object IDs belong to the calling scene. Only transport a command
        // addressed to the same client that received messageClient.
        let Some(Val::Object(client)) = args.first() else {
            return Err("missing message client".into());
        };
        let mut host = Host {
            client: *client,
            clips: Some(&self.clips),
            color: *color,
            ..Default::default()
        };
        self.send.forward(&mut host, &mut Fields::default(), args)?;
        if let Some(packet) = host.packet.take() {
            let mut fields = self.registered.clone();
            fields.global("$Hud[inventoryScreen]", Val::Object(INVENTORY));
            fields.global("$Hud[vehicleHud]", Val::Object(VEHICLE));
            fields.put(
                INVENTORY,
                "pushed",
                Val::Num(u8::from(dialogs.inventory).into()),
            );
            fields.put(VEHICLE, "pushed", Val::Num(0.));
            self.receive.forward(&mut host, &mut fields, &packet)?;
            if host.pop_inventory {
                dialogs.inventory = false
            }
            dialogs.clear_icon |= host.clear_icon;
            dialogs.hide_pack |= host.hide_pack;
            *color = host.color;
            if !host.notice.line.is_empty() || host.notice.sound.is_some() {
                *notice = host.notice;
            }
        }
        Ok(())
    }
}

// Substitute positional command arguments once. Inserted strings cannot
// introduce another substitution or grow past the interpreter text limit.
fn expand(text: &str, args: &[Val]) -> Result<String, String> {
    let mut result = String::new();
    let mut rest = text;
    while let Some((prefix, suffix)) = rest.split_once('%') {
        result.push_str(prefix);
        let n = suffix.bytes().take_while(u8::is_ascii_digit).count();
        if n == 0 {
            result.push('%');
        } else {
            let index = suffix[..n]
                .parse::<usize>()
                .map_err(|_| "invalid message index")?;
            if let Some(value) = index.checked_sub(1).and_then(|i| args.get(i)) {
                result.push_str(&value.text()?);
            }
        }
        if result.len() > 4096 {
            return Err("message too long".into());
        }
        rest = &suffix[n..];
    }
    result.push_str(rest);
    if result.len() > 4096 {
        return Err("message too long".into());
    }
    Ok(result)
}

#[derive(Default)]
struct Host<'a> {
    custom_binds: bool,
    client: u32,
    packet: Option<Vec<Val>>,
    pop_inventory: bool,
    clear_icon: bool,
    hide_pack: bool,
    clips: Option<&'a Clips>,
    created: Option<String>,
    notice: Notice,
    color: Option<[f32; 3]>,
}
impl Native for Host<'_> {
    fn lookup(&self, name: &str) -> Result<Val, String> {
        match name {
            k if k.starts_with("$clientchathandle[") || k == "$defaultvoicebinds" => Ok(Val::Empty),
            k if k.starts_with("$msgcb[") => Ok(Val::Empty),
            "backpackframe" => Ok(Val::Object(BACKPACK)),
            "clientpackiconoff" | "closehud" => Ok(Val::Text(name.into())),
            k if k.starts_with("clientdeploysensor")
                || matches!(k, "defaultmessagecallback" | "audiochat") =>
            {
                Ok(Val::Text(k.into()))
            }
            _ => Err(format!("unknown message variable {name}")),
        }
    }
    fn call_method(
        &mut self,
        id: u32,
        name: &str,
        args: &[Val],
        fields: &mut Fields,
    ) -> Result<Val, String> {
        match (id, name, args) {
            (INVENTORY, "setvisible", [v]) if !v.truth() => Ok(Val::Empty),
            (HUD, "setvisible", [v]) => {
                self.color = if v.truth() {
                    let rgb = fields
                        .get(HUD, "color")
                        .ok_or("missing deployment color")?
                        .text()?;
                    Some(crate::interior::vector(&rgb).map_err(|_| "invalid deployment color")?)
                } else {
                    None
                };
                Ok(Val::Empty)
            }
            _ => Err(format!("unsupported deployment HUD call {name}")),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        match (id, name, args) {
            (
                None,
                "commandtoclient",
                [Object(client), Text(cmd), tag, Text(template), params @ ..],
            ) if *client == self.client && cmd.eq_ignore_ascii_case("ServerMessage") => {
                let mut packet = vec![tag.clone(), Text(expand(template, params)?)];
                packet.extend_from_slice(params);
                self.packet = Some(packet);
            }
            (None, "canvas.popdialog", [Object(INVENTORY)]) => self.pop_inventory = true,
            (None, "backpackicon.setbitmap", [Text(v)]) if v.is_empty() => self.clear_icon = true,
            (None, "backpackframe.setvisible", [v]) if !v.truth() => self.hide_pack = true,
            (None, "backpacktext.setvalue", [Text(v)]) if v.is_empty() => {}
            (None, "backpacktext.setvisible", [v]) if !v.truth() => {}

            (None, "isfile", [Text(path)])
                if path.eq_ignore_ascii_case("prefs/customVoiceBinds.cs") =>
            {
                return Ok(Num(self.custom_binds as u8 as f32))
            }
            (None, "detag", [Text(text)]) => return Ok(Text(text.clone())),
            (None, "alxgetwavelen", [Text(path)]) => {
                let length = self
                    .clips
                    .and_then(|bank| bank.get(&path.to_ascii_lowercase()))
                    .and_then(|clip| duration_ms(clip.samples()?));
                // Missing or unsupported clips must not suppress the text.
                return Ok(Num(length.unwrap_or(f32::MAX)));
            }
            (None, "alxcreatesource", [Text(profile), Text(path)])
                if profile.eq_ignore_ascii_case("AudioChat") =>
            {
                let key = path.to_ascii_lowercase();
                if self.clips.is_some_and(|bank| bank.contains_key(&key)) {
                    self.created = Some(key);
                    return Ok(Object(SOURCE));
                }
                return Ok(Num(0.));
            }
            (None, "alxsourcef", [Object(SOURCE), Text(key), value])
                if key.eq_ignore_ascii_case("AL_PITCH") =>
            {
                self.notice.pitch = Some(value.number()?)
            }
            (None, "alxplay", [Object(SOURCE)]) => self.notice.sound = self.created.take(),
            (None, "alxplay", [Num(0.)]) => {}
            (None, "error", [Text(_)]) => {}
            // Queue the line until the receiving client drains the notice.
            (None, "addmessagehudline", [Text(line)]) => {
                let text = line
                    .strip_prefix("\\c")
                    .and_then(|s| s.strip_prefix(|c: char| c.is_ascii_digit()))
                    .unwrap_or(line);
                self.notice.color_index = if text.len() != line.len() && !text.is_empty() {
                    (line.as_bytes()[2] - b'0') as usize
                } else {
                    0
                };
                self.notice.line = text.into();
            }
            _ => return Err(format!("unsupported message call {name} {args:?}")),
        }
        Ok(Empty)
    }
}

#[cfg(test)]
mod tests {
    use super::super::CLIENT;
    use super::*;
    #[test]
    #[ignore = "requires local installer"]
    fn original_message_callbacks_keep_text_when_sound_is_unavailable_or_too_long() {
        use Val::*;
        let mut files = std::collections::BTreeMap::new();
        let inv = crate::Inventory::scan(std::path::Path::new(crate::INSTALLER), &mut |name, b| {
            if matches!(
                name,
                "scripts/client.cs" | "scripts/message.cs" | "scripts/hud.cs"
            ) {
                files.insert(name.to_string(), b.to_vec());
            }
        })
        .unwrap();
        let send = |feedback: &Feedback, sound: &str| {
            let mut preview = Preview::default();
            feedback
                .dispatch(
                    &mut preview,
                    &[
                        Object(CLIENT),
                        Text("Test".into()),
                        Text(r"\c2Test %1.%2".into()),
                        Text("text".into()),
                        Text(sound.into()),
                    ],
                )
                .unwrap();
            assert_eq!(preview.notice.line, "Test text.");
            assert_eq!(preview.notice.color_index, 2);
            preview.notice.sound
        };
        let stock = Feedback::read(&Definitions::messages(&files).unwrap(), &inv).unwrap();
        let sound = "~wfx/misc/misc.error.wav";
        assert_eq!(send(&stock, sound).as_deref(), Some(&sound[2..]));
        for clip in [
            "fx/powered/nexus_deny.wav",
            "fx/misc/nexus_cap.wav",
            "fx/misc/hunters_horde.wav",
            "fx/misc/hunters_greed.wav",
            "voice/announcer/ann.gameover.wav",
        ] {
            assert_eq!(send(&stock, &format!("~w{clip}")).as_deref(), Some(clip));
        }
        assert_eq!(send(&stock, "~wfx/misc/missing.wav"), None);
        assert_eq!(send(&stock, ""), None);
        let source = files.get_mut("scripts/message.cs").unwrap();
        *source = String::from_utf8(source.clone())
            .unwrap()
            .replace(
                "$MaxMessageWavLength = 5200;",
                "$MaxMessageWavLength = 100;",
            )
            .into_bytes();
        let short = Feedback::read(&Definitions::messages(&files).unwrap(), &inv).unwrap();
        assert_eq!(send(&short, sound), None);
    }
    #[test]
    fn simultaneous_notices_keep_their_colours() {
        let mut notice = Notice::default();
        for (text, color) in [("Taken", 2), ("Returned", 3), ("Scored", 0)] {
            notice.append(Notice {
                line: text.into(),
                color_index: color,
                ..Default::default()
            });
        }
        assert_eq!(notice.line, "Taken Returned Scored");
        assert_eq!(
            notice.rows().collect::<Vec<_>>(),
            [("Taken", 2), ("Returned", 3), ("Scored", 0)]
        );
    }
    #[test]
    fn substitution_is_bounded_and_single_pass() {
        let mut args = vec![Val::Text("%2".into()), Val::Text("sound".into())];
        args.resize(10, Val::Empty);
        args[9] = Val::Text("end".into());
        assert_eq!(expand("50% %1 %2 %10", &args).unwrap(), "50% %2 sound end");
        assert!(expand("%1%1", &[Val::Text("a".repeat(2049))]).is_err());
    }
}
