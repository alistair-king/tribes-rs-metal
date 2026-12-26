//! What two programs say before the game between them runs. Each message is
//! one packet. See "How a player connects" in docs/network-evidence.md.
use super::bits::{Read, Reader, Writer};

/// What we speak.
pub const PROTOCOL: u32 = 51;
/// The original accepts no more texts than this.
const MOST_ARGS: u32 = 16;

#[derive(Clone, Debug, PartialEq)]
pub enum Greeting {
    /// Whether a player may join. `client` is a number the player picked.
    Ask {
        protocol: u32,
        client: u32,
        password: String,
    },
    Refuse {
        client: u32,
        why: String,
    },
    /// The server picked a number too. Both numbers identify the connection.
    Answer {
        protocol: u32,
        numbers: Numbers,
    },
    Join {
        numbers: Numbers,
        protocol: u32,
        args: Vec<String>,
    },
    Reject {
        numbers: Numbers,
        why: String,
    },
    Accept {
        numbers: Numbers,
        protocol: u32,
        id: u32,
    },
    Leave {
        numbers: Numbers,
        why: String,
    },
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Numbers {
    pub server: u32,
    pub client: u32,
}
impl Numbers {
    /// The bit that marks every packet of this connection.
    pub fn odd(self) -> bool {
        (self.server ^ self.client) & 1 != 0
    }
    fn read(bits: &mut Reader<'_>) -> Read<Self> {
        Ok(Self {
            server: bits.int(32)?,
            client: bits.int(32)?,
        })
    }
}

impl Greeting {
    /// None if this is a packet of a running game or of another kind.
    pub fn read(bytes: &[u8]) -> Read<Option<Self>> {
        let bits = &mut Reader::new(bytes);
        let login = |bits: &mut Reader<'_>| match bits.flag()? {
            false => Ok(()),
            true => Err(String::from("it needs a login")),
        };
        Ok(Some(match bits.int(8)? {
            26 => Self::Ask {
                protocol: bits.int(32)?,
                client: bits.int(32)?,
                password: bits.text()?,
            },
            28 => Self::Refuse {
                client: bits.int(32)?,
                why: bits.text()?,
            },
            30 => {
                let protocol = bits.int(32)?;
                let numbers = Numbers::read(bits)?;
                login(bits)?;
                Self::Answer { protocol, numbers }
            }
            32 => {
                let numbers = Numbers::read(bits)?;
                let protocol = bits.int(32)?;
                login(bits)?;
                let count = bits.int(32)?;
                if count > MOST_ARGS {
                    return Err("too many texts".into());
                }
                let args = (0..count).map(|_| bits.text()).collect::<Read<_>>()?;
                Self::Join {
                    numbers,
                    protocol,
                    args,
                }
            }
            34 => Self::Reject {
                numbers: Numbers::read(bits)?,
                why: bits.text()?,
            },
            36 => Self::Accept {
                numbers: Numbers::read(bits)?,
                protocol: bits.int(32)?,
                id: bits.int(32)?,
            },
            38 => Self::Leave {
                numbers: Numbers::read(bits)?,
                why: bits.text()?,
            },
            _ => return Ok(None),
        }))
    }
    pub fn write(&self) -> Vec<u8> {
        let mut bits = Writer::default();
        let start = |bits: &mut Writer, kind: u32, words: &[u32]| {
            bits.int(kind, 8);
            words.iter().for_each(|word| bits.int(*word, 32));
        };
        match self {
            Self::Ask {
                protocol,
                client,
                password,
            } => {
                start(&mut bits, 26, &[*protocol, *client]);
                bits.text(password);
                bits.flag(false);
            }
            Self::Refuse { client, why } => {
                start(&mut bits, 28, &[*client]);
                bits.text(why);
            }
            Self::Answer { protocol, numbers } => {
                let words = [*protocol, numbers.server, numbers.client];
                start(&mut bits, 30, &words);
                bits.flag(false);
            }
            Self::Join {
                numbers,
                protocol,
                args,
            } => {
                let words = [numbers.server, numbers.client, *protocol];
                start(&mut bits, 32, &words);
                bits.flag(false);
                bits.int(args.len() as u32, 32);
                args.iter().for_each(|text| bits.text(text));
            }
            Self::Reject { numbers, why } => {
                start(&mut bits, 34, &[numbers.server, numbers.client]);
                bits.text(why);
            }
            Self::Accept {
                numbers,
                protocol,
                id,
            } => {
                let words = [numbers.server, numbers.client, *protocol, *id];
                start(&mut bits, 36, &words);
            }
            Self::Leave { numbers, why } => {
                start(&mut bits, 38, &[numbers.server, numbers.client]);
                bits.text(why);
            }
        }
        bits.bytes
    }
}
