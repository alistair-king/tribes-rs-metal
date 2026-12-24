//! Recorded chat, CTF flag sounds, team scores and deployment feedback. Read only the known
//! envelopes and pass data to the installed client callbacks, never eval it.
use super::{Protocol, Reader};
use crate::{
    script::runtime::Val,
    settings::{equipment::Scripts, Settings},
    Inventory,
};
use std::{collections::BTreeMap, sync::Arc};

pub(super) type Assets<'a> = Option<(&'a Inventory, &'a Settings)>;

pub struct Call {
    pub tick: usize,
    pub sender: u32,
    pub pitch: f32,
    pub path: String,
    pub audio: Arc<[u8]>,
}

// Leaf indices are byte values. Equal weights retain the first two slots
// encountered. The parent takes the lower slot, the last node fills the gap.
pub(super) struct Codebook(Vec<[usize; 2]>);
impl Codebook {
    pub(super) fn build(freq: &[u32]) -> Option<Self> {
        if freq.len() != 256 {
            return None;
        }
        let mut nodes: Vec<_> = freq
            .iter()
            .enumerate()
            .map(|(i, n)| {
                (
                    u64::from(*n) + 1 + u64::from((i as u8).is_ascii_alphanumeric()),
                    i,
                )
            })
            .collect();
        let mut tree = Vec::with_capacity(255);
        while nodes.len() > 1 {
            let a = (0..nodes.len()).min_by_key(|&i| nodes[i].0)?;
            let b = (0..nodes.len())
                .filter(|i| *i != a)
                .min_by_key(|&i| nodes[i].0)?;
            tree.push([nodes[a].1, nodes[b].1]);
            nodes[a.min(b)] = (nodes[a].0 + nodes[b].0, 255 + tree.len());
            nodes.swap_remove(a.max(b));
        }
        Some(Self(tree))
    }
    pub(super) fn string(&self, r: &mut Reader<'_>) -> Option<String> {
        let compressed = r.get(1)? != 0;
        let len = r.get(8)? as usize;
        let mut text = String::with_capacity(len);
        for _ in 0..len {
            let mut node = if compressed { 510 } else { r.get(8)? as usize };
            while node >= 256 {
                node = self.0[node - 256][r.get(1)? as usize];
            }
            text.push(char::from(node as u8));
        }
        Some(text)
    }
}

// Both objective notifications and scoreboard refreshes carry absolute
// totals. Collapse repeats and both sides of a refresh into one seek key.
#[derive(Default)]
pub(super) struct Scores(Vec<(usize, [u16; 2])>);
impl Scores {
    fn update(&mut self, tick: usize, team: usize, value: u16) {
        let mut pair = self.0.last().map_or([0; 2], |key| key.1);
        if !self.0.is_empty() && pair[team] == value {
            return;
        }
        pair[team] = value;
        if let Some(last) = self.0.last_mut().filter(|k| k.0 == tick) {
            last.1 = pair;
        } else {
            self.0.push((tick, pair))
        }
    }
    pub(super) fn at(&self, tick: usize) -> Option<[u16; 2]> {
        if self.0.is_empty() {
            return None;
        }
        let end = self.0.partition_point(|key| key.0 <= tick);
        Some(self.0[..end].last().map_or([0; 2], |key| key.1))
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub(crate) enum FlagState {
    #[default]
    Home,
    Away,
    Dropped,
    Carried(usize),
}
#[derive(Default)]
pub(crate) struct Flags(pub(super) [Vec<(usize, FlagState)>; 2]);
impl Flags {
    pub(crate) fn at(&self, team: usize, tick: usize) -> FlagState {
        let keys = &self.0[team];
        keys[..keys.partition_point(|(t, _)| *t <= tick)]
            .last()
            .map(|k| k.1)
            .unwrap_or_default()
    }
}
pub(super) struct Decoder<'a> {
    pub(super) names: Vec<(usize, super::teams::Name)>,
    pub(super) flags: Flags,
    book: Codebook,
    tags: BTreeMap<u32, String>,
    width: usize,
    marker: Option<u32>,
    typed: Option<u32>,
    server: Option<u32>,
    pub(super) message_sounds: Vec<(usize, String)>,
    pub(super) scores: Scores,
    objective_seen: [bool; 2],
    pub(super) lines: Vec<(usize, String, usize)>,
    ui: &'a Scripts,
    clips: BTreeMap<String, Arc<[u8]>>,
}
impl<'a> Decoder<'a> {
    pub fn new(
        protocol: Protocol,
        snapshot: &[u8],
        book: Codebook,
        settings: &'a Settings,
    ) -> Option<Self> {
        let mut tags = BTreeMap::new();
        let mut r = Reader {
            bytes: snapshot,
            pos: 0,
        };
        let width = if protocol == Protocol::Timestamped {
            16
        } else {
            10
        };
        // The older protocol lists explicit handles. Compact snapshots
        // enumerate the connection's 1024 string slots, including holes.
        for index in 0..1024 {
            if r.get(1)? == 0 {
                if width == 16 {
                    break;
                }
                continue;
            }
            let id = if width == 16 { r.get(width)? } else { index };
            tags.insert(id, book.string(&mut r)?);
        }
        let command = |name: &str, count: u32| {
            tags.iter()
                .find(|(_, s)| s.as_str() == name)
                .map(|(id, _)| count | (2 << 5) | (id << 7))
        };
        let marker = command("CannedChatMessage", 8);
        let typed = command("ChatMessage", 7);
        let server = command("ServerMessage", 0);
        if marker.is_none() && typed.is_none() && server.is_none() {
            return None;
        }
        Some(Self {
            book,
            names: vec![],
            flags: Flags::default(),
            tags,
            width,
            marker,
            typed,
            server,
            message_sounds: Vec::new(),
            scores: Default::default(),
            objective_seen: [false; 2],
            lines: Vec::new(),
            ui: settings.equipment.as_deref()?,
            clips: BTreeMap::new(),
        })
    }
    fn tag(&self, r: &mut Reader<'_>) -> Option<String> {
        if r.get(2)? != 2 {
            return None;
        }
        self.tags.get(&r.get(self.width)?).cloned()
    }
    fn text(&self, r: &mut Reader<'_>) -> Option<String> {
        if r.get(3)? != 1 {
            return None;
        }
        self.book.string(r)
    }
    fn pitch(&self, r: &mut Reader<'_>) -> Option<f32> {
        Some(match r.get(2)? {
            // The common unit pitch is a compact integer. Fractional
            // pitches arrive as console strings, sometimes Huffman encoded.
            3 if r.get(9)? == 6 => 1.,
            1 if r.get(1)? == 0 => self
                .book
                .string(r)?
                .parse::<f32>()
                .ok()
                .filter(|p| p.is_finite())?,
            _ => return None,
        })
    }
    fn name(&self, r: &mut Reader<'_>, sender: u32) -> Option<String> {
        if r.get(2)? != 2 {
            return None;
        }
        let id = r.get(self.width)?;
        // Strip clan/name formatting bytes, keeping the printable label.
        let name: String = self
            .tags
            .get(&id)
            .into_iter()
            .flat_map(|v| v.chars())
            .filter(|c| !c.is_control())
            .collect();
        Some(if name.is_empty() {
            format!("Player {sender}")
        } else {
            name
        })
    }
    fn template(&self, r: &mut Reader<'_>) -> Option<String> {
        let tag = self.tag(r)?;
        // Torque's encoded colour bytes in the two stock chat templates.
        Some(match tag.as_str() {
            "\x05%1: %2" => r"\c3%1: %2".into(),
            "\x06%1: %2" => r"\c4%1: %2".into(),
            _ => tag,
        })
    }
    fn chat(&mut self, r: &mut Reader<'_>, tick: usize) -> Option<()> {
        use Val::{Num, Text};
        if r.get(4)? != 3 {
            return None;
        }
        let sender = r.get(if self.width == 16 { 16 } else { 32 })?;
        let voice = self.tag(r)?;
        let pitch = self.pitch(r)?;
        let template = self.template(r)?;
        if !template.contains("%1") || !template.contains("%2") {
            return None;
        }
        let name = self.name(r, sender)?;
        let message = self.text(r)?;
        // Typed text must never request a sound file or run as script.
        let message = message
            .split("~w")
            .next()?
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>();
        if message.trim().is_empty() {
            return None;
        }
        let notice = self
            .ui
            .chat_notice(&[
                Num(sender as f32),
                Text(voice),
                Num(pitch),
                Text(template),
                Text(name),
                Text(message),
            ])
            .ok()?;
        self.lines
            .extend(notice.rows().map(|(s, c)| (tick, s.to_owned(), c)));
        Some(())
    }
    fn call(&mut self, r: &mut Reader<'_>, tick: usize) -> Option<Call> {
        if r.get(4)? != 3 {
            return None;
        }
        let sender = r.get(if self.width == 16 { 16 } else { 32 })?;
        let template = self.template(r)?;
        let name = self.name(r, sender)?;
        let message = self.text(r)?;
        let keys = self.text(r)?;
        let voice = self.tag(r)?;
        let pitch = self.pitch(r)?;
        // Restrict audio lookup to a single stock bank and a clip basename.
        let (_, sound) = message.split_once("~w")?;
        if !keys.starts_with('V')
            || !keys.bytes().all(|b| b.is_ascii_uppercase())
            || !voice.bytes().all(|b| b.is_ascii_alphanumeric())
            || !sound
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_'))
        {
            return None;
        }
        use Val::{Num, Text};
        let notice = self
            .ui
            .radio_notice(&[
                Num(sender as f32),
                Text(template),
                Text(name),
                Text(message),
                Text(keys),
                Text(voice),
                Num(pitch),
            ])
            .ok()?;
        self.lines
            .extend(notice.rows().map(|(s, c)| (tick, s.to_owned(), c)));
        let path = notice.sound?;
        let audio = if let Some(clip) = self.clips.get(&path) {
            Arc::clone(clip)
        } else {
            let clip: Arc<[u8]> = Arc::from(self.ui.message_clip(&path)?);
            self.clips.insert(path.clone(), clip.clone());
            clip
        };
        Some(Call {
            tick,
            sender,
            path,
            pitch: notice.pitch.unwrap_or(1.),
            audio,
        })
    }
    // A packet may define a previously unseen string handle immediately before
    // the command. Only resolve the requested IDs in this packet, without
    // treating unrelated bit patterns as changes to the global tag table.
    fn event_tag(&self, r: &mut Reader<'_>, start: usize) -> Option<(u32, String)> {
        if r.get(2)? != 2 {
            return None;
        }
        let id = r.get(self.width)?;
        if let Some(text) = self.tags.get(&id) {
            return Some((id, text.clone()));
        }
        let (key, bits) = if self.width == 16 {
            (0x18 | (id << 8), 25)
        } else {
            (0x1c | (id << 8) | (1 << 18), 20)
        };
        // Only six bits before the handle are stable. Observed prefixes
        // span 0x18..=0x1b (timestamped) and 0x1c..=0x1f (compact).
        let mask = ((1 << bits) - 1) & !3;
        for (i, window) in r.bytes[..start.div_ceil(8)].windows(4).enumerate().rev() {
            let word = u32::from_le_bytes(window.try_into().unwrap());
            for shift in 0..8 {
                if (word >> shift) & mask != key {
                    continue;
                }
                let mut field = Reader {
                    bytes: r.bytes,
                    pos: i * 8 + shift + bits,
                };
                if let Some(text) = self.book.string(&mut field) {
                    if field.pos <= start {
                        return Some((id, text));
                    }
                }
            }
        }
        None
    }
    // The integer type prefix has already been consumed.
    fn unsigned(r: &mut Reader<'_>) -> Option<u32> {
        if r.get(1)? != 0 {
            return None;
        }
        if r.get(1)? == 1 {
            return r.get(7);
        }
        if r.get(1)? != 1 {
            return None;
        }
        r.get(15).filter(|&n| n >= 128)
    }
    fn score(&mut self, r: &mut Reader<'_>, start: usize, tick: usize) -> Option<()> {
        let (id, name) = self.event_tag(r, start)?;
        if !matches!(name.as_str(), "MsgTeamScoreIs" | "MsgTeamScore") || r.get(2)? != 0 {
            return None;
        }
        // Empty message, positive integer team and nonnegative integer score.
        // Short values have seven data bits. The next size has fifteen.
        if r.get(4)? != 0b1011 {
            return None;
        }
        let team = match r.get(7)? {
            1 => 0,
            2 => 1,
            _ => return None,
        };
        if r.get(2)? != 3 {
            return None;
        }
        let score = Self::unsigned(r)?;
        // The scoreboard sends 0-0 during debrief. Once objective updates
        // begin, only the objective stream drives that row of the HUD.
        if name == "MsgTeamScoreIs" {
            self.objective_seen[team] = true;
        } else if self.objective_seen[team] {
            return Some(());
        }
        self.tags.insert(id, name);
        self.scores.update(tick, team, score as u16);
        Some(())
    }
    fn flag(&mut self, r: &mut Reader<'_>, start: usize, tick: usize, count: u32) -> Option<()> {
        let (id, name) = self.event_tag(r, start)?;
        let base = match name.as_str() {
            "MsgCTFFlagTaken" | "MsgCTFFlagCapped" => 7,
            "MsgCTFFlagDropped" | "MsgCTFFlagReturned" => 6,
            _ => return None,
        };
        let (key, msg) = self.event_tag(r, start)?;
        let (color, text) = match msg.as_bytes().first()? {
            4 => (2, &msg[1..]),
            // The mission boundary warning uses the other message colour.
            3 if name == "MsgCTFFlagDropped" => (1, &msg[1..]),
            _ => return None,
        };
        let (_, clip) = text.split_once("~w")?;
        if !(base..=base + 1).contains(&count)
            || !matches!(
                (name.as_str(), clip),
                (
                    "MsgCTFFlagTaken",
                    "fx/misc/flag_snatch.wav" | "fx/misc/flag_taken.wav"
                ) | (
                    "MsgCTFFlagCapped",
                    "fx/misc/flag_capture.wav" | "fx/misc/flag_lost.wav"
                ) | ("MsgCTFFlagDropped", "fx/misc/flag_drop.wav")
                    | ("MsgCTFFlagReturned", "fx/misc/flag_return.wav")
            )
        {
            return None;
        }
        // Player and team display names are handles or a literal zero.
        // The sound is already addressed to this viewer in the template.
        let mut player = None;
        for index in 0..2 {
            match r.get(2)? {
                2 => {
                    let handle = r.get(self.width)?;
                    if index == 0 {
                        player = Some(handle);
                    }
                }
                3 if r.get(9)? == 2 => {}
                _ => return None,
            }
        }
        if r.get(4)? != 11 {
            return None;
        }
        let team = r.get(7)?;
        if !matches!(team, 1 | 2) {
            return None;
        }
        let mut state = FlagState::Home;
        if name == "MsgCTFFlagCapped" {
            if r.get(4)? != 11 || r.get(7)? != 3 - team {
                return None;
            }
        } else if name == "MsgCTFFlagTaken" {
            let base_name = self.text(r)?;
            // Both forms refer to the target manager slot, independent of
            // the render order and of the short-lived movement ghost index.
            let mut matching = self.names.iter().filter(|(_, entry)| {
                use super::teams::Name;
                let full = match entry {
                    Name::Tag(id) => self.tags.get(id),
                    Name::Text(text) => Some(text),
                };
                full.is_some_and(|text| {
                    let plain = text
                        .split_once('\x08')
                        .map_or(text.as_str(), |(_, s)| s)
                        .split(['\x0b', '\x11'])
                        .next()
                        .unwrap_or_default();
                    !base_name.is_empty() && plain == base_name
                        || player.and_then(|id| self.tags.get(&id)) == Some(text)
                })
            });
            state = match (matching.next(), matching.next()) {
                (Some((id, _)), None) => FlagState::Carried(*id),
                _ => FlagState::Away,
            };
        } else if name == "MsgCTFFlagDropped" {
            state = FlagState::Dropped;
        }
        // Some servers append pickup speed or elapsed possession time.
        if count > base {
            match r.get(2)? {
                1 if r.get(1)? == 0 => {
                    self.book.string(r)?;
                }
                3 => {
                    Self::unsigned(r)?;
                }
                _ => return None,
            }
        }
        self.flags.0[team as usize - 1].push((tick, state));
        let notice = self
            .ui
            .client_notice(&[vec![
                Val::Object(1),
                Val::Text(name.clone()),
                Val::Text(format!(r"\c{color}{text}")),
            ]])
            .ok()?;
        let path = notice.sound?;
        self.tags.extend([(id, name), (key, msg)]);
        self.message_sounds.push((tick, path));
        Some(())
    }
    fn deployment(&mut self, r: &mut Reader<'_>, start: usize, tick: usize) -> Option<()> {
        let (name_id, name) = self.event_tag(r, start)?;
        if !name.eq_ignore_ascii_case("MsgDeployFailed") {
            return None;
        }
        let (msg_id, msg) = self.event_tag(r, start)?;
        let text = msg.strip_prefix('\x04')?;
        let (audio_id, audio) = self.event_tag(r, start)?;
        if !text.ends_with("%1") || text.contains("~w") || !audio.starts_with("~w") {
            return None;
        }
        let notice = self
            .ui
            .client_notice(&[vec![
                Val::Object(1),
                Val::Text(name.clone()),
                Val::Text(format!(r"\c2{text}")),
                Val::Text(audio.clone()),
            ]])
            .ok()?;
        self.lines
            .extend(notice.rows().map(|(s, c)| (tick, s.to_owned(), c)));
        // Repeated attempts can reuse the same handles without definitions.
        // Retain only the three tags of a validated deployment message.
        self.tags
            .extend([(name_id, name), (msg_id, msg), (audio_id, audio)]);
        if let Some(path) = notice.sound {
            self.message_sounds.push((tick, path));
        }
        Some(())
    }
    pub fn packet(&mut self, bytes: &[u8], tick: usize, out: &mut Vec<Call>) {
        // Until the full event cursor is available, locate the unaligned
        // argument count and command tag, then require every field to parse.
        let bits = 7 + self.width;
        let mask = (1 << bits) - 1;
        let mut end = 0;
        for (i, window) in bytes.windows(4).enumerate() {
            let word = u32::from_le_bytes(window.try_into().unwrap());
            for shift in 0..8 {
                let start = i * 8 + shift;
                let command = (word >> shift) & mask;
                let id = Some(command);
                let server = Some(command & !31) == self.server;
                if start < end || (!server && id != self.marker && id != self.typed) {
                    continue;
                }
                let mut r = Reader {
                    bytes,
                    pos: start + bits,
                };
                if server {
                    let count = command & 31;
                    let parsed = match count {
                        4 => self.deployment(&mut r, start, tick),
                        5 => self.score(&mut r, start, tick),
                        6..=8 => self.flag(&mut r, start, tick, count),
                        _ => None,
                    };
                    if parsed.is_some() {
                        end = r.pos;
                    }
                } else if id == self.typed {
                    if self.chat(&mut r, tick).is_some() {
                        end = r.pos;
                    }
                } else if let Some(call) = self.call(&mut r, tick) {
                    end = r.pos;
                    out.push(call);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::Writer;

    fn text(w: &mut Writer<'_>, s: &str) {
        w.put(0, 1);
        w.put(s.len() as u32, 8);
        for b in s.bytes() {
            w.put(b.into(), 8);
        }
    }

    #[test]
    fn bounded_string_fields() {
        let book = Codebook::build(&[0; 256]).unwrap();
        let mut data = [0; 8];
        text(
            &mut Writer {
                bytes: &mut data,
                pos: 5,
            },
            "VGS",
        );
        for n in 0..5 {
            assert!(book
                .string(&mut Reader {
                    bytes: &data[..n],
                    pos: 5
                })
                .is_none());
        }
        assert_eq!(
            book.string(&mut Reader {
                bytes: &data,
                pos: 5
            })
            .unwrap(),
            "VGS"
        );
        assert!(book
            .string(&mut Reader {
                bytes: &[0xff; 2],
                pos: 0
            })
            .is_none());
    }

    #[test]
    #[ignore = "requires original installer"]
    fn objective_totals_follow_recorded_messages_and_rewind() {
        let (inv, game) =
            Inventory::load_replay_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        for (protocol, width) in [(Protocol::Timestamped, 16), (Protocol::Compact, 10)] {
            let mut snapshot = [0; 256];
            let mut s = Writer {
                bytes: &mut snapshot,
                pos: 0,
            };
            for (id, name) in ["ServerMessage", "MsgTeamScore"].iter().enumerate() {
                s.put(1, 1);
                if width == 16 {
                    s.put(id as u32, width);
                }
                text(&mut s, name);
            }
            let mut decoder = Decoder::new(
                protocol,
                &snapshot,
                Codebook::build(&inv.radio_frequencies).unwrap(),
                &game,
            )
            .unwrap();
            let packet = |tag, team, score, define| {
                let mut bytes = [0; 64];
                let mut w = Writer {
                    bytes: &mut bytes,
                    pos: 5,
                };
                if define {
                    w.put(if width == 16 { 0x1b } else { 0x1f }, 8);
                    w.put(tag, width);
                    if width == 16 {
                        w.put(0, 1);
                    } else {
                        w.put(1, 2);
                    }
                    text(&mut w, "MsgTeamScoreIs");
                }
                w.put(5, 5);
                for id in [0, tag] {
                    w.put(2, 2);
                    w.put(id, width);
                }
                w.put(0, 2);
                w.put(11, 4);
                w.put(team, 7);
                if score < 128 {
                    w.put(11, 4);
                    w.put(score, 7);
                } else {
                    w.put(19, 5);
                    w.put(score, 15);
                }
                let len = w.pos.div_ceil(8);
                bytes[..len].to_vec()
            };
            let mut calls = vec![];
            let first = packet(2, 1, 127, true);
            decoder.packet(&first[..first.len() - 1], 1, &mut calls);
            decoder.packet(&packet(1, 3, 15, false), 2, &mut calls);
            assert_eq!(decoder.scores.at(2), None);
            decoder.packet(&packet(1, 2, 4, false), 3, &mut calls);
            decoder.packet(&first, 4, &mut calls);
            decoder.packet(&packet(2, 1, 128, false), 5, &mut calls);
            decoder.packet(&packet(2, 2, 821, false), 5, &mut calls);
            decoder.packet(&packet(2, 2, 821, false), 6, &mut calls);
            decoder.packet(&packet(1, 1, 0, false), 7, &mut calls);
            assert_eq!(decoder.scores.0.len(), 3);
            assert_eq!(decoder.scores.at(7), Some([128, 821]));
            assert_eq!(decoder.scores.at(4), Some([127, 4]));
            assert_eq!(decoder.scores.at(3), Some([0, 4]));
            assert_eq!(decoder.scores.at(0), Some([0, 0]));
        }
    }

    #[test]
    #[ignore = "requires original installer"]
    fn flag_audio_follows_viewer_template_in_both_protocols() {
        let (inv, game) =
            Inventory::load_replay_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        for (protocol, width) in [(Protocol::Timestamped, 16), (Protocol::Compact, 10)] {
            let mut snapshot = [0; 1024];
            let mut s = Writer {
                bytes: &mut snapshot,
                pos: 0,
            };
            for (id, value) in [
                "ServerMessage",
                "MsgCTFFlagTaken",
                "MsgCTFFlagCapped",
                "MsgCTFFlagDropped",
                "MsgCTFFlagReturned",
                "\x04Your flag has been taken by %1!~wfx/misc/flag_taken.wav",
                "\x04You took the %2 flag. (speed: %5Kph)~wfx/misc/flag_snatch.wav",
                "\x04%1 captured the %2 flag!~wfx/misc/flag_capture.wav",
                "\x04Your flag was captured by %1. (Held: %5)~wfx/misc/flag_lost.wav",
                "\x04Your flag has been dropped by %1! (Held: %4)~wfx/misc/flag_drop.wav",
                "\x03You have left the mission area and lost the flag.~wfx/misc/flag_drop.wav",
                "\x04Your flag was returned.~wfx/misc/flag_return.wav",
                "\x04Enemy %1 returned the %2 flag.~wfx/misc/flag_return.wav",
                "\x04Other~wfx/misc/misc.error.wav",
            ]
            .iter()
            .enumerate()
            {
                s.put(1, 1);
                if width == 16 {
                    s.put(id as u32, width);
                }
                text(&mut s, value);
            }
            let mut decoder = Decoder::new(
                protocol,
                &snapshot,
                Codebook::build(&inv.radio_frequencies).unwrap(),
                &game,
            )
            .unwrap();
            decoder.tags.insert(20, "\x10\x0bTag\x08Runner\x11".into());
            decoder.names.push((
                47,
                if width == 16 {
                    super::super::teams::Name::Tag(20)
                } else {
                    super::super::teams::Name::Text("Runner".into())
                },
            ));
            for (i, (event, count, sound)) in [
                (1, 7, "taken"),
                (1, 8, "snatch"),
                (2, 7, "capture"),
                (2, 8, "lost"),
                (3, 7, "drop"),
                (3, 6, "drop"),
                (4, 6, "return"),
                (4, 6, "return"),
                (4, 6, ""),
            ]
            .into_iter()
            .enumerate()
            {
                let mut bytes = [0; 128];
                let mut w = Writer {
                    bytes: &mut bytes,
                    pos: 3,
                };
                let mut command = event;
                if event == 4 {
                    command = 100 + i as u32;
                    let prefix = if width == 16 { 0x18 } else { 0x1c };
                    w.put(prefix | if i == 6 { 2 } else { 0 }, 8);
                    w.put(command, width);
                    if width == 16 {
                        w.put(0, 1);
                    } else {
                        w.put(1, 2);
                    }
                    text(&mut w, "MsgCTFFlagReturned");
                }
                w.put(count, 5);
                for id in [0, command, 5 + i as u32] {
                    w.put(2, 2);
                    w.put(id, width);
                }
                if matches!(i, 5 | 6) {
                    w.put(11, 11);
                } else {
                    w.put(2, 2);
                    w.put(20, width);
                }
                if matches!(i, 0 | 3 | 4 | 5 | 6) {
                    w.put(11, 11);
                } else {
                    w.put(2, 2);
                    w.put(21, width);
                }
                w.put(27, 11);
                if event == 1 {
                    w.put(1, 3);
                    text(&mut w, "Runner");
                } else if event == 2 {
                    w.put(43, 11);
                }
                if count == 8 || (event == 3 && count == 7) {
                    if i == 1 {
                        w.put(19, 5);
                        w.put(150, 15);
                    } else {
                        w.put(1, 3);
                        text(&mut w, "0:14");
                    }
                }
                let len = w.pos.div_ceil(8);
                decoder.packet(&bytes[..len - 1], i, &mut vec![]);
                assert_eq!(decoder.message_sounds.len(), i);
                decoder.packet(&bytes[..len], i, &mut vec![]);
                if !sound.is_empty() {
                    let path = format!("fx/misc/flag_{sound}.wav");
                    assert!(decoder.ui.message_clip(&path).unwrap().starts_with(b"RIFF"));
                    assert_eq!(decoder.message_sounds[i], (i, path));
                }
            }
            assert_eq!(decoder.message_sounds.len(), 8);
            assert_eq!(decoder.flags.at(0, 8), FlagState::Home);
            assert_eq!(decoder.flags.at(0, 5), FlagState::Dropped);
            assert_eq!(decoder.flags.at(0, 3), FlagState::Home);
            assert_eq!(decoder.flags.at(0, 1), FlagState::Carried(47));
            assert_eq!(decoder.flags.at(1, 1), FlagState::Home);
            assert_eq!(decoder.flags.0[0].len(), 8);
        }
    }

    #[test]
    #[ignore = "requires original installer"]
    fn deployment_rejection_uses_recorded_tags_and_script_message_audio() {
        let (inv, game) =
            Inventory::load_replay_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        for (protocol, width) in [(Protocol::Timestamped, 16), (Protocol::Compact, 10)] {
            let mut snapshot = [0; 256];
            let mut packet = [0; 256];
            let mut s = Writer {
                bytes: &mut snapshot,
                pos: 0,
            };
            s.put(1, 1);
            if width == 16 {
                s.put(0, width);
            }
            text(&mut s, "ServerMessage");
            let mut w = Writer {
                bytes: &mut packet,
                pos: 5,
            };
            for (i, value) in [
                "MsgDeployFailed",
                "\x04Item must be placed within reach.%1",
                "~wfx/misc/misc.error.wav",
            ]
            .iter()
            .enumerate()
            {
                if width == 16 {
                    w.put(0x1b, 8);
                    w.put(i as u32 + 1, width);
                    w.put(0, 1);
                    text(&mut w, value);
                } else {
                    s.put(1, 1);
                    text(&mut s, value);
                }
            }
            let command = |w: &mut Writer<'_>| {
                w.put(4, 5);
                for id in 0..4 {
                    w.put(2, 2);
                    w.put(id, width);
                }
            };
            command(&mut w);
            let len = w.pos.div_ceil(8);
            let mut decoder = Decoder::new(
                protocol,
                &snapshot,
                Codebook::build(&inv.radio_frequencies).unwrap(),
                &game,
            )
            .unwrap();
            let mut calls = Vec::new();
            decoder.packet(&packet[..len - 1], 1, &mut calls);
            assert!(decoder.lines.is_empty());
            decoder.packet(&packet[..len], 2, &mut calls);
            let mut repeat = [0; 12];
            command(&mut Writer {
                bytes: &mut repeat,
                pos: 0,
            });
            decoder.packet(&repeat, 3, &mut calls);
            assert!(calls.is_empty());
            assert_eq!(decoder.lines.len(), 2);
            assert_eq!(decoder.message_sounds.len(), 2);
            for (i, (tick, path)) in decoder.message_sounds.iter().enumerate() {
                assert_eq!(*tick, i + 2);
                assert_eq!(
                    decoder.lines[i],
                    (*tick, "Item must be placed within reach.".into(), 2)
                );
                assert_eq!(decoder.ui.message_clip(path).unwrap().len(), 32556);
            }
        }
    }

    #[test]
    #[ignore = "requires the local installer"]
    fn radio_uses_script_voice_pitch_and_tag_width() {
        let (inv, game) =
            Inventory::load_replay_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        for (protocol, width, sender_bits) in
            [(Protocol::Timestamped, 16, 16), (Protocol::Compact, 10, 32)]
        {
            let mut snapshot = [0; 256];
            let mut w = Writer {
                bytes: &mut snapshot,
                pos: 0,
            };
            for (i, s) in [
                "CannedChatMessage",
                "\x05%1: %2",
                "\x10Speaker\x11",
                "Derm2",
                "ChatMessage",
                "\x06%1: %2",
            ]
            .iter()
            .enumerate()
            {
                w.put(1, 1);
                if width == 16 {
                    w.put(i as u32, width);
                }
                text(&mut w, s);
            }
            let mut decoder = Decoder::new(
                protocol,
                &snapshot,
                Codebook::build(&inv.radio_frequencies).unwrap(),
                &game,
            )
            .unwrap();
            for phase in 0..8 {
                let mut packet = [0; 160];
                let mut w = Writer {
                    bytes: &mut packet,
                    pos: phase,
                };
                for sender in [49, 51] {
                    w.put(8, 5);
                    w.put(2, 2);
                    w.put(0, width);
                    w.put(3, 4);
                    w.put(sender, sender_bits);
                    for tag in [1, 2] {
                        w.put(2, 2);
                        w.put(tag, width);
                    }
                    for line in ["Yes.~wvqk.yes", "VVY"] {
                        w.put(1, 3);
                        text(&mut w, line);
                    }
                    w.put(2, 2);
                    w.put(3, width);
                    if sender == 49 {
                        w.put(1, 3);
                        text(&mut w, "1.125");
                    } else {
                        w.put(27, 11);
                    }
                }
                // Seven-argument global chat following two team voice events.
                w.put(7, 5);
                w.put(2, 2);
                w.put(4, width);
                w.put(3, 4);
                w.put(49, sender_bits);
                w.put(2, 2);
                w.put(3, width);
                w.put(27, 11);
                for tag in [5, 2] {
                    w.put(2, 2);
                    w.put(tag, width);
                }
                w.put(1, 3);
                text(&mut w, "Hello everyone!");
                decoder.lines.clear();
                let mut calls = vec![];
                decoder.packet(&packet[..20], 42, &mut calls);
                assert!(calls.is_empty());
                decoder.packet(&packet, 43, &mut calls);
                assert_eq!(calls.len(), 2);
                assert_eq!(
                    decoder.lines,
                    [
                        (43, r"[VVY] \c3Speaker: Yes.".to_owned(), 0),
                        (43, r"[VVY] \c3Speaker: Yes.".to_owned(), 0),
                        (43, "Speaker: Hello everyone!".to_owned(), 4)
                    ]
                );
                assert_eq!(calls[0].path, "voice/derm2/vqk.yes.wav");
                assert_eq!(
                    (calls[0].tick, calls[0].sender, calls[0].pitch),
                    (43, 49, 1.125)
                );
                assert_eq!((calls[1].sender, calls[1].pitch), (51, 1.));
                assert!(Arc::ptr_eq(&calls[0].audio, &calls[1].audio));
            }
        }
    }
}
