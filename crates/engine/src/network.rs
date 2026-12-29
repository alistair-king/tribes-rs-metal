//! The messages of the original game. What a player does in one tick is here.
//! See docs/move-evidence.md and docs/network-evidence.md.
pub mod bits;
pub mod greeting;
pub mod link;
#[cfg(test)]
mod message_tests;
pub mod packet;
pub mod query;
pub mod recording;
pub mod wire;
use bits::{Reader, Writer};
use std::net::{IpAddr, SocketAddr};

pub const MOVE_MS: u32 = 32;

/// Whether an address is on this Mac or in the same local network.
pub fn is_near(address: &SocketAddr) -> bool {
    match address.ip() {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(_) => false,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    /// Right, forward and up.
    pub axes: [f32; 3],
    /// Yaw, pitch and roll deltas in radians.
    pub rotation: [f32; 3],
    pub free_look: bool,
    pub triggers: [bool; 6],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Move {
    axes: [u8; 3],
    rotation: [i16; 3],
    free_look: bool,
    triggers: [bool; 6],
}

impl Sample {
    pub fn quantize(self) -> Option<Move> {
        if !self
            .axes
            .iter()
            .chain(&self.rotation)
            .all(|x| x.is_finite())
        {
            return None;
        }
        Some(Move {
            axes: self
                .axes
                .map(|x| ((1.0 + f64::from(x.clamp(-1., 1.))) * 16.) as u8),
            rotation: self.rotation.map(|x| {
                ((f64::from(x) * std::f64::consts::TAU.recip() * 65536.) % 65536.) as i32 as i16
            }),
            free_look: self.free_look,
            triggers: self.triggers,
        })
    }
}

impl Move {
    /// Use the same values for prediction as the remote decoder.
    pub fn expand(self) -> Sample {
        Sample {
            axes: self.axes.map(|x| f32::from(x) / 16. - 1.),
            rotation: self
                .rotation
                .map(|x| (f64::from(x) * std::f64::consts::TAU / 65536.) as f32),
            free_look: self.free_look,
            triggers: self.triggers,
        }
    }

    fn write(self, bits: &mut Writer) {
        for a in self.rotation {
            bits.flag(a != 0);
            if a != 0 {
                bits.int(a as u16 as u32, 16)
            }
        }
        for a in self.axes {
            bits.int(a.into(), 6)
        }
        bits.flag(self.free_look);
        for t in self.triggers {
            bits.flag(t)
        }
    }

    fn read(bits: &mut Reader<'_>) -> Option<Self> {
        let mut rotation = [0; 3];
        for a in &mut rotation {
            if bits.int(1).ok()? != 0 {
                *a = bits.int(16).ok()? as i16
            }
        }
        let mut axes = [0; 3];
        for x in &mut axes {
            *x = bits.int(6).ok()? as u8;
            if *x > 32 {
                return None;
            }
        }
        let free_look = bits.int(1).ok()? != 0;
        let mut triggers = [false; 6];
        for t in &mut triggers {
            *t = bits.int(1).ok()? != 0;
        }
        Some(Self {
            axes,
            rotation,
            free_look,
            triggers,
        })
    }
}
