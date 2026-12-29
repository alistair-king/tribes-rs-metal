//! What a player says about themselves to join a server, and its answer.
use crate::network::bits::{Read, Reader, Writer};
use crate::vm::{from_bytes, number::to_int, to_bytes};

/// Of the messages.
pub const VERSION: u32 = 1;
pub const GAME: &str = "Tribes";
/// Before the point, both sides need the same. After it, a player can't have
/// less than the server.
pub const RELEASE: &str = "1.11";
const TOO_OLD: &str = "You must upgrade your executable to play on this server (requires version \
    1.11 or higher).  Check www.tribesplayers.com for the most recent patches.";
const LONGEST_NAME: usize = 16;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Letter {
    pub version: u32,
    pub game: String,
    pub release: String,
    pub password: String,
    pub name: String,
    pub gender: String,
    pub voice: String,
    pub skin: String,
}
impl Letter {
    pub fn new(password: String, [name, gender, voice, skin]: [String; 4]) -> Self {
        Self {
            version: VERSION,
            game: GAME.into(),
            release: RELEASE.into(),
            password,
            name,
            gender,
            voice,
            skin,
        }
    }
    pub fn read(bytes: &[u8]) -> Read<Self> {
        let bits = &mut Reader::new(bytes);
        Ok(Self {
            version: bits.int(16)?,
            game: bits.text()?,
            release: bits.text()?,
            password: bits.text()?,
            name: name(&bits.text()?),
            gender: bits.text()?,
            voice: bits.text()?,
            skin: bits.text()?,
        })
    }
    pub fn write(&self) -> Vec<u8> {
        let mut bits = Writer::default();
        bits.int(self.version, 16);
        for text in [
            &self.game,
            &self.release,
            &self.password,
            &self.name,
            &self.gender,
            &self.voice,
            &self.skin,
        ] {
            bits.text(text);
        }
        bits.bytes
    }
    /// Why the two programs can't play with each other.
    pub fn mistake(&self) -> Option<&'static str> {
        let main = |release: &str| release.split('.').next().map(str::to_owned);
        let minor = |release: &str| to_int(release.split('.').nth(1).unwrap_or(""));
        if self.version != VERSION {
            Some("Wrong packet version.")
        } else if self.game != GAME {
            Some("Wrong game type.")
        } else if main(&self.release) != main(RELEASE) {
            Some("Wrong game version.")
        } else if minor(&self.release) < minor(RELEASE) {
            Some(TOO_OLD)
        } else {
            None
        }
    }
}
/// Without letters that mean something in scripts.
fn name(text: &str) -> String {
    let letters = to_bytes(text).into_iter().take(LONGEST_NAME);
    let letters = letters.map(|letter| match letter {
        b'\\' | b'"' | b'~' | ..=0x1f | 0x80.. => b'*',
        _ => letter,
    });
    from_bytes(&letters.collect::<Vec<_>>())
}

/// The numbers of the player and of the server.
pub fn write_welcome(client: u32, server: u32) -> Vec<u8> {
    [client, server].map(u32::to_le_bytes).concat()
}
pub fn read_welcome(bytes: &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.first_chunk().copied()?))
}
/// A text as the original ends it.
pub fn write_reason(text: &str) -> Vec<u8> {
    let mut bytes = to_bytes(text);
    bytes.push(0);
    bytes
}
pub fn read_reason(bytes: &[u8]) -> String {
    from_bytes(bytes.split(|byte| *byte == 0).next().unwrap_or_default())
}
