//! How programs find servers before anyone joins. Each message is one packet.
//! See "How a player finds a server" in docs/network-evidence.md.
use super::{
    bits::{Read, Reader, Writer},
    greeting::PROTOCOL,
};

const PING: u8 = 14;
const PONG: u8 = 16;
const ASK: u8 = 18;
const TELL: u8 = 20;
/// Every version of the original since the first patch says this.
const NAME: &str = "VER5";
/// The number of the original's last version, 25034.
pub const VERSION: u32 = 25034;
/// The original sends no longer packets.
const LONGEST: usize = 1500;
const LONGEST_NAME: usize = 24;
/// Asks for texts that aren't packed.
const PLAIN: u8 = 2;

#[derive(Clone, Debug, PartialEq)]
pub enum Query {
    /// Is there a server?
    Ping,
    Pong {
        version: u32,
        name: String,
    },
    /// What goes on there?
    Ask,
    Tell(Info),
}
/// What a server says about its game.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub rules: String,
    pub kind: String,
    pub mission: String,
    /// See `Info::DEDICATED` and the others.
    pub flags: u8,
    pub players: u8,
    pub most_players: u8,
    pub bots: u8,
    /// Megahertz.
    pub speed: u16,
    pub about: String,
    /// Teams and players with their scores.
    pub status: String,
}
impl Info {
    pub const DEDICATED: u8 = 1;
    pub const PASSWORD: u8 = 2;
    pub const LINUX: u8 = 4;
    pub const TOURNAMENT: u8 = 8;
    pub const NO_ALIASES: u8 = 16;
    pub const TEAM_DAMAGE: u8 = 32;
    pub const PURE: u8 = 64;
    pub const FAR_VIEW: u8 = 128;
}
/// The other side repeats the flags and the key in its answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Letter {
    pub flags: u8,
    pub key: u32,
    pub query: Query,
}
impl Letter {
    /// None if it is something else.
    pub fn read(bytes: &[u8]) -> Read<Option<Self>> {
        let Some(kind @ (PING | PONG | ASK | TELL)) = bytes.first().copied() else {
            return Ok(None);
        };
        let mut bits = Reader::at(bytes, 8);
        let flags = bits.int(8)? as u8;
        let key = bits.int(32)?;
        let text = |bits: &mut Reader| match flags & PLAIN {
            0 => bits.text(),
            _ => bits.plain(8),
        };
        let query = match kind {
            PING => Query::Ping,
            ASK => Query::Ask,
            PONG => {
                let name = text(&mut bits)?;
                // What it speaks, and the oldest it understands.
                let [most, least] = [bits.int(32)?, bits.int(32)?];
                if name != NAME || !(least..=most).contains(&PROTOCOL) {
                    return Err("a server of another version".into());
                }
                Query::Pong {
                    version: bits.int(32)?,
                    name: text(&mut bits)?,
                }
            }
            _ => Query::Tell(Info {
                rules: text(&mut bits)?,
                kind: text(&mut bits)?,
                mission: text(&mut bits)?,
                flags: bits.int(8)? as u8,
                players: bits.int(8)? as u8,
                most_players: bits.int(8)? as u8,
                bots: bits.int(8)? as u8,
                speed: bits.int(16)? as u16,
                about: text(&mut bits)?,
                status: bits.plain(16)?,
            }),
        };
        Ok(Some(Self { flags, key, query }))
    }
    pub fn write(&self) -> Vec<u8> {
        let mut bits = Writer::default();
        let kind = match self.query {
            Query::Ping => PING,
            Query::Pong { .. } => PONG,
            Query::Ask => ASK,
            Query::Tell(_) => TELL,
        };
        bits.int(kind.into(), 8);
        bits.int(self.flags.into(), 8);
        bits.int(self.key, 32);
        let text = |bits: &mut Writer, text: &str| match self.flags & PLAIN {
            0 => bits.text(text),
            _ => bits.plain(text, 8, 255),
        };
        match &self.query {
            Query::Ping | Query::Ask => {}
            Query::Pong { version, name } => {
                text(&mut bits, NAME);
                bits.int(PROTOCOL, 32);
                bits.int(PROTOCOL, 32);
                bits.int(*version, 32);
                let name: String = name.chars().take(LONGEST_NAME).collect();
                text(&mut bits, &name);
            }
            Query::Tell(info) => {
                for one in [&info.rules, &info.kind, &info.mission] {
                    text(&mut bits, one);
                }
                for one in [info.flags, info.players, info.most_players, info.bots] {
                    bits.int(one.into(), 8);
                }
                bits.int(info.speed.into(), 16);
                text(&mut bits, &info.about);
                // One byte may be shared, and the length takes two.
                let room = LONGEST.saturating_sub(bits.bytes.len() + 3);
                bits.plain(&info.status, 16, room);
            }
        }
        bits.bytes
    }
}
