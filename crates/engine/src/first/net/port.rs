//! Where packets come in and leave.
use super::line::LONGEST;
use crate::network::is_near;
use std::{
    io,
    net::{Ipv4Addr, SocketAddr, UdpSocket},
};

/// Packets to look at in one tick.
const MOST_AT_ONCE: usize = 256;

pub struct Port(UdpSocket);

impl Port {
    pub fn open(address: Ipv4Addr, port: u16) -> io::Result<Self> {
        let socket = UdpSocket::bind((address, port))?;
        socket.set_nonblocking(true)?;
        Ok(Self(socket))
    }
    #[cfg(test)]
    pub fn address(&self) -> Option<SocketAddr> {
        self.0.local_addr().ok()
    }
    /// Whatever arrived since the last time.
    pub fn take(&self) -> Vec<(SocketAddr, Vec<u8>)> {
        let mut packets = Vec::new();
        let mut buffer = [0; LONGEST];
        for _ in 0..MOST_AT_ONCE {
            match self.0.recv_from(&mut buffer) {
                Ok((size, from)) if is_near(&from) => {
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
        if is_near(&to) {
            let _ = self.0.send_to(bytes, to);
        }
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
