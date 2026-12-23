//! Recorded CannedChatMessage events. Read only the known eight-argument
//! envelope and pass data to the installed client callbacks, never eval it.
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

pub(super) struct Decoder<'a> {
    book: Codebook,
    tags: BTreeMap<u32, String>,
    width: usize,
    marker: u32,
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
        let id = *tags
            .iter()
            .find(|(_, s)| s.as_str() == "CannedChatMessage")?
            .0;
        Some(Self {
            book,
            tags,
            width,
            marker: 8 | (2 << 5) | (id << 7),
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
    fn call(&mut self, r: &mut Reader<'_>, tick: usize) -> Option<Call> {
        if r.get(4)? != 3 {
            return None;
        }
        let sender = r.get(if self.width == 16 { 16 } else { 32 })?;
        let template = self.tag(r)?;
        // A player who joined later can have a name outside the initial
        // string table. The sender handle still identifies their audio channel.
        if r.get(2)? != 2 {
            return None;
        }
        let name = self
            .tags
            .get(&r.get(self.width)?)
            .cloned()
            .unwrap_or_default();
        let message = self.text(r)?;
        let keys = self.text(r)?;
        let voice = self.tag(r)?;
        let pitch = match r.get(2)? {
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
        };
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
                if start < end || (word >> shift) & mask != self.marker {
                    continue;
                }
                let mut r = Reader {
                    bytes,
                    pos: start + bits,
                };
                if let Some(call) = self.call(&mut r, tick) {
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
            for (i, s) in ["CannedChatMessage", "%1: %2", "Speaker", "Derm2"]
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
                let mut calls = vec![];
                decoder.packet(&packet[..20], 42, &mut calls);
                assert!(calls.is_empty());
                decoder.packet(&packet, 43, &mut calls);
                assert_eq!(calls.len(), 2);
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
