//! Asking a master server for the list of servers on the internet. The next one
//! gets its turn when one is silent. Nothing here tells a master about a server
//! of ours.
use super::{port::Port, search};
use crate::vm::from_bytes;
use std::{
    collections::BTreeSet,
    net::{Ipv4Addr, SocketAddr, ToSocketAddrs},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

/// The master servers that came with the game are gone. This is the one of the
/// players today, whose admin agreed to be asked.
const TODAY: &str = "t1m1.pu.net:28000";
const GONE: &str = ".masters.dynamix.com";

const LIST: u8 = 6;
/// Instead of a number of a packet, for the first question.
const ALL: u8 = 0xff;
/// Milliseconds until a question is asked again, and how often that happens.
const PATIENCE: u32 = 1500;
const RETRIES: u32 = 2;
/// Milliseconds before the same list is wanted again. Until then, what is known
/// has to do.
const PAUSE: u32 = 30_000;
/// A list with more packets is cut off.
const MOST_PACKETS: u8 = 16;

#[derive(Default)]
pub struct Masters {
    names: Vec<String>,
    /// Which one has its turn.
    place: usize,
    lookup: Option<Receiver<Option<SocketAddr>>>,
    to: Option<SocketAddr>,
    number: u16,
    since: u32,
    tries: u32,
    /// Packets of the list that are still to come. None before the first one.
    missing: Option<BTreeSet<u8>>,
    /// When the last list was wanted.
    asked: Option<u32>,
    pub listed: Vec<SocketAddr>,
    /// The name of the master, and what it has to say.
    pub said: Option<[String; 2]>,
}

/// The masters in a setting, with today's for those that are gone.
pub fn names(setting: &str) -> Vec<String> {
    let mut names = Vec::new();
    for name in setting.split_whitespace() {
        let name = name.strip_prefix("IP:").unwrap_or(name);
        let host = name.split(':').next().unwrap_or_default();
        let is_gone = host.to_ascii_lowercase().ends_with(GONE);
        let name = if is_gone { TODAY } else { name }.to_owned();
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}
impl Masters {
    pub fn is_busy(&self) -> bool {
        self.to.is_some() || self.lookup.is_some()
    }
    /// Get the list, unless it is still fresh.
    pub fn begin(&mut self, names: Vec<String>, now: u32) {
        let is_fresh = self.asked.is_some_and(|asked| now - asked < PAUSE);
        if is_fresh && self.names == names {
            return;
        }
        *self = Self {
            names,
            number: self.number,
            asked: Some(now),
            ..Self::default()
        };
        self.look_up();
    }
    /// Find the address of the next master. That can take a while.
    fn look_up(&mut self) {
        (self.to, self.lookup, self.missing) = (None, None, None);
        let Some(name) = self.names.get(self.place).cloned() else {
            return;
        };
        let (answer, lookup) = mpsc::channel();
        self.lookup = Some(lookup);
        if let Ok(address) = name.parse() {
            let _ = answer.send(Some(address));
            return;
        }
        thread::spawn(move || {
            let found = name.to_socket_addrs().ok();
            let found = found.and_then(|mut all| all.find(SocketAddr::is_ipv4));
            let _ = answer.send(found);
        });
    }
    fn go_on(&mut self) {
        self.place += 1;
        self.look_up();
    }
    pub fn step(&mut self, port: &mut Port, now: u32) {
        match self.lookup.as_ref().map(Receiver::try_recv) {
            Some(Ok(Some(to))) => {
                port.trust(to);
                self.lookup = None;
                self.to = Some(to);
                self.tries = 0;
                self.number = self.number.wrapping_add(1);
                self.ask(port, now);
            }
            Some(Ok(None) | Err(TryRecvError::Disconnected)) => self.go_on(),
            Some(Err(TryRecvError::Empty)) => {}
            None if self.to.is_some() && now - self.since >= PATIENCE => {
                if self.tries < RETRIES {
                    self.tries += 1;
                    self.ask(port, now);
                } else if self.missing.is_some() {
                    // A part of the list is better than another master.
                    self.to = None;
                } else {
                    self.go_on();
                }
            }
            None => {}
        }
    }
    fn ask(&mut self, port: &Port, now: u32) {
        let Some(to) = self.to else {
            return;
        };
        self.since = now;
        let packets = self.missing.iter().flatten().copied();
        let packets: Vec<_> = match self.missing {
            Some(_) => packets.collect(),
            None => vec![ALL],
        };
        for packet in packets {
            port.send(to, &search::question(search::CALL, packet, self.number));
        }
    }
    /// A packet of the list. Returns the servers that are new.
    pub fn hear(&mut self, from: SocketAddr, bytes: &[u8], now: u32) -> Vec<SocketAddr> {
        let is_mine = self.to == Some(from) && bytes[1] == LIST;
        if !is_mine || search::number(bytes) != self.number {
            return Vec::new();
        }
        let [packet, count] = [bytes[2], bytes[3].min(MOST_PACKETS)];
        let missing = self.missing.get_or_insert_with(|| (1..=count).collect());
        if !missing.remove(&packet) {
            return Vec::new();
        }
        self.since = now;
        if missing.is_empty() {
            self.to = None;
        }
        let mut rest = &bytes[search::HEAD..];
        if packet == 1 {
            let mut text = || {
                let (size, more) = rest.split_first()?;
                let (text, more) = more.split_at_checked((*size).into())?;
                rest = more;
                Some(from_bytes(text))
            };
            if let (Some(name), Some(motd)) = (text(), text()) {
                self.said = Some([name, motd]);
            }
        }
        let mut new = servers(rest);
        new.retain(|server| !self.listed.contains(server));
        self.listed.extend(&new);
        new
    }
}
/// The addresses of a packet: how many, with the high byte first, and each after
/// its length. Those of the internet protocol have six bytes.
fn servers(bytes: &[u8]) -> Vec<SocketAddr> {
    let Some(([high, low], mut rest)) = bytes.split_first_chunk() else {
        return Vec::new();
    };
    let mut servers = Vec::new();
    for _ in 0..u16::from_be_bytes([*high, *low]) {
        let Some((size, more)) = rest.split_first() else {
            break;
        };
        let Some((address, more)) = more.split_at_checked((*size).into()) else {
            break;
        };
        rest = more;
        let &[a, b, c, d, low, high] = address else {
            continue;
        };
        let ip = Ipv4Addr::new(a, b, c, d);
        let port = u16::from_le_bytes([low, high]);
        // Only what one computer can have.
        let is_one = !ip.is_unspecified() && !ip.is_multicast() && !ip.is_broadcast();
        let address = SocketAddr::from((ip, port));
        if is_one && port != 0 && !servers.contains(&address) {
            servers.push(address);
        }
    }
    servers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masters_that_are_gone_are_never_asked() {
        let old = "t1m1.masters.dynamix.com:28000 t1ukm1.masters.dynamix.com:28000";
        assert_eq!(names(old), [TODAY]);
        assert_eq!(
            names("IP:10.0.0.1:28000 here:5"),
            ["10.0.0.1:28000", "here:5"]
        );
        assert!(names("").is_empty());
    }
    #[test]
    fn a_broken_list_ends_early() {
        let one = [6, 127, 0, 0, 1, 0x61, 0x6d];
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, 0x6d61));
        let list = |count: u16, parts: &[&[u8]]| {
            let mut bytes = count.to_be_bytes().to_vec();
            bytes.extend(parts.concat());
            servers(&bytes)
        };
        assert_eq!(list(1, &[&one]), [address]);
        // Fewer than it says, one twice, and one of another kind.
        assert_eq!(list(900, &[&one, &[2, 9, 9], &one, &one[..5]]), [address]);
        // Everybody, nobody, and no port.
        let all = [6, 255, 255, 255, 255, 1, 1];
        let none = [6, 0, 0, 0, 0, 1, 1];
        let closed = [6, 127, 0, 0, 1, 0, 0];
        assert_eq!(list(3, &[&all, &none, &closed]), []);
        assert_eq!(servers(&[1]), []);
    }
}
