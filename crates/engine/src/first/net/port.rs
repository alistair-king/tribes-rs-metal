//! Where packets come in and leave.
use super::line::LONGEST;
use crate::network::is_near;
use std::{
    collections::HashSet,
    fs::File,
    io::{self, Write},
    net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket},
    rc::Rc,
    time::{SystemTime, UNIX_EPOCH},
};

/// Packets to look at in one tick.
const MOST_AT_ONCE: usize = 256;

pub struct Port {
    socket: UdpSocket,
    /// Addresses on the internet that this port may talk to. Everything else has
    /// to be in the local network.
    trusted: HashSet<SocketAddr>,
    /// All packets, for a closer look.
    pub log: Option<Rc<File>>,
}

impl Port {
    pub fn open(address: Ipv4Addr, port: u16) -> io::Result<Self> {
        let socket = UdpSocket::bind((address, port))?;
        socket.set_nonblocking(true)?;
        Ok(Self {
            socket,
            trusted: HashSet::new(),
            log: None,
        })
    }
    pub fn trust(&mut self, address: SocketAddr) {
        self.trusted.insert(address);
    }
    fn is_fine(&self, address: &SocketAddr) -> bool {
        is_near(address) || self.trusted.contains(address)
    }
    /// Only possible with an address of this computer.
    pub fn open_at(address: IpAddr) -> io::Result<UdpSocket> {
        UdpSocket::bind((address, 0))
    }
    /// Send something to everybody in the local network.
    pub fn shout(&self, port: u16, bytes: &[u8]) {
        if self.socket.set_broadcast(true).is_ok() {
            let _ = self.socket.send_to(bytes, (Ipv4Addr::BROADCAST, port));
        }
    }
    #[cfg(test)]
    pub fn address(&self) -> Option<SocketAddr> {
        self.socket.local_addr().ok()
    }
    /// Whatever arrived since the last time.
    pub fn take(&self) -> Vec<(SocketAddr, Vec<u8>)> {
        let mut packets = Vec::new();
        let mut buffer = [0; LONGEST];
        for _ in 0..MOST_AT_ONCE {
            match self.socket.recv_from(&mut buffer) {
                Ok((size, from)) if self.is_fine(&from) => {
                    self.note("from", &from, &buffer[..size]);
                    packets.push((from, buffer[..size].to_vec()));
                }
                Ok(_) => {}
                // Someone's port is closed. Silence will show it, too.
                Err(e) if e.kind() == io::ErrorKind::ConnectionReset => {}
                Err(_) => break,
            }
        }
        packets
    }
    /// A packet may get lost, so whether it left doesn't matter either.
    pub fn send(&self, to: SocketAddr, bytes: &[u8]) {
        #[cfg(test)]
        if loss::is_next() {
            return;
        }
        if self.is_fine(&to) {
            let _ = self.socket.send_to(bytes, to);
            self.note("to", &to, bytes);
        }
    }
    /// A full disk is no reason to stop the game.
    fn note(&self, way: &str, other: &SocketAddr, bytes: &[u8]) {
        let Some(mut log) = self.log.as_deref() else {
            return;
        };
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.unwrap_or_default().as_millis();
        let bytes: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let _ = log.write_all(format!("{now} {way} {other} {bytes}\n").as_bytes());
    }
}
/// The address of a server as scripts write it, such as `IP:127.0.0.1:28001`.
pub fn parse(address: &str) -> Option<SocketAddr> {
    const START: &str = "IP:";
    let address = address.trim();
    let start = address.get(..START.len())?;
    let rest = &address[start.len()..];
    start
        .eq_ignore_ascii_case(START)
        .then(|| rest.parse().ok())?
}
pub fn print(address: SocketAddr) -> String {
    format!("IP:{address}")
}

/// Tests lose one of so many packets, in both directions.
#[cfg(test)]
pub mod loss {
    use std::cell::Cell;
    thread_local! {
        pub static ONE_OF: Cell<u32> = const { Cell::new(0) };
        static DICE: Cell<u32> = const { Cell::new(1) };
    }
    pub fn is_next() -> bool {
        // Without chance, the same message could get lost every time.
        let mut dice = DICE.get();
        let number = crate::vm::random(&mut dice) >> 8;
        DICE.set(dice);
        ONE_OF.get() != 0 && number.is_multiple_of(ONE_OF.get())
    }
}
