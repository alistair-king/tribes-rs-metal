//! What a player says about themselves to join a server, and its answer.
use crate::network::bits::{Read, Reader, Writer};
use crate::vm::{from_bytes, number::to_int, to_bytes};

/// Of the messages.
pub const VERSION: u32 = 1;
pub const GAME: &str = "Tribes";
/// What we say we are. Before the point, both sides need the same. After it, a
/// player can't have less than the server asks for.
pub const RELEASE: &str = "1.40";
/// What our servers ask for after the point.
const OLDEST: u32 = 11;
/// Since then, some messages have more bits, if both sides know them.
const WIDER: u32 = 40;
/// Such a server says so in front of its own number, and then this version.
const MARK: u32 = 1 << 31;
const WIDER_MESSAGES: [u8; 2] = [1, 1];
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
            release: own_release().into(),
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
    fn minor(&self) -> u32 {
        to_int(self.release.split('.').nth(1).unwrap_or(""))
    }
    /// The player knows the messages of version 1.40.
    pub fn is_1_40(&self) -> bool {
        self.minor() >= WIDER
    }
    /// Why the two programs can't play with each other.
    pub fn mistake(&self) -> Option<&'static str> {
        let main = |release: &str| release.split('.').next().map(str::to_owned);
        if self.version != VERSION {
            Some("Wrong packet version.")
        } else if self.game != GAME {
            Some("Wrong game type.")
        } else if main(&self.release) != main(RELEASE) {
            Some("Wrong game version.")
        } else if self.minor() < OLDEST {
            Some(TOO_OLD)
        } else {
            None
        }
    }
}
fn own_release() -> &'static str {
    #[cfg(test)]
    if older::IS_ON.get() {
        return "1.11";
    }
    RELEASE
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

/// The numbers of the player and of the server, and whether they use the
/// messages of version 1.40.
pub fn write_welcome(client: u32, server: u32, is_1_40: bool) -> Vec<u8> {
    let mark = if is_1_40 { MARK } else { 0 };
    let mut bytes = [client, server | mark].map(u32::to_le_bytes).concat();
    if is_1_40 {
        bytes.extend(WIDER_MESSAGES);
    }
    bytes
}
/// The number of the player, and whether it goes on as in version 1.40.
pub fn read_welcome(bytes: &[u8]) -> Read<(u32, bool)> {
    let bits = &mut Reader::new(bytes);
    let (client, server) = (bits.int(32)?, bits.int(32)?);
    if server & MARK == 0 {
        return Ok((client, false));
    }
    match [bits.int(8)? as u8, bits.int(8)? as u8] {
        WIDER_MESSAGES => Ok((client, true)),
        [1, 0] => Ok((client, false)),
        [major, minor] => Err(format!(
            "The server speaks version {major}.{minor:02} of the messages. We don't."
        )),
    }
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

/// Tests also join as a program did before version 1.40.
#[cfg(test)]
pub mod older {
    use std::cell::Cell;
    thread_local! {
        pub static IS_ON: Cell<bool> = const { Cell::new(false) };
    }
}
