//! What happens in the window, and what else the engine needs from the system.
use super::Feed;
use std::{net::Ipv4Addr, time::SystemTime};

/// Bits of held keys.
pub const SHIFT: u32 = 1 << 1;
pub const CTRL: u32 = 1 << 2;
pub const ALT: u32 = 1 << 3;

#[derive(Clone, Copy, Debug)]
pub struct Event {
    pub kind: Kind,
    /// For keys, the name that scripts use, or nothing for others.
    pub name: &'static str,
    /// A number that tells keys apart, the number of a mouse button or a
    /// character. For motion 1 means a distance, and 0 a place in pixels.
    pub code: u32,
    pub down: u32,
    /// `SHIFT` and the others that are held.
    pub modifiers: u32,
    pub x: f32,
    pub y: f32,
}
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Key,
    Button,
    Motion,
    Wheel,
    Text,
    /// The window is no longer in front.
    Focus,
    /// The music has come to its end.
    MusicEnd,
    /// The menu of the system turns something on (`down`) or off: the frame rate
    /// (`code` 0) or the table of times (1).
    Show,
    /// `x` milliseconds went into a picture, on the processor (`code` 0) or the
    /// graphics chip (1).
    Time,
    /// The window fills the whole screen (`down`) or no longer does.
    Full,
    /// The player chose the item `code` of the menu from `Platform::set_menu`.
    Choice,
}
/// What runs in a window.
pub trait Game {
    fn event(&mut self, event: Event);
    /// Make the next picture. Seconds have passed since the last one.
    fn frame(&mut self, seconds: f64, size: [f32; 2]) -> &mut Feed;
}

/// Everything here is in pixels.
pub struct Screen {
    pub whole: [i32; 2],
    /// Without the part beside a camera, where nothing is drawn.
    pub open: [i32; 2],
    /// What the system could switch the screen to, in no order.
    pub sizes: Vec<[i32; 2]>,
}

/// The engine works without any of this, for example as a server.
pub trait Platform: Sync {
    /// The screen with the window, or the main one before there is a window.
    fn screen(&self) -> Option<Screen> {
        None
    }
    /// Give the open window another size in pixels, or the whole screen.
    fn set_mode(&self, _size: [i32; 2], _full: bool) {}
    /// Show a menu of the game in the bar of the system, with a mark at one of
    /// its items. It takes the place of an earlier one.
    fn set_menu(&self, _title: &str, _items: &[&str], _chosen: usize) {}
    /// Who made the graphics driver, and its name.
    fn graphics(&self) -> [&'static str; 2] {
        [""; 2]
    }
    /// Date and time where the player is, like `12/27/2026 06:16:00 PM`.
    fn local_time(&self, _time: SystemTime) -> Option<String> {
        None
    }
    /// The addresses that reach everyone in the networks of this computer.
    fn networks(&self) -> Vec<Ipv4Addr> {
        Vec::new()
    }
    /// A new private key, as PKCS #1 lays it out.
    fn new_rsa_key(&self, _bits: u32) -> Option<Vec<u8>> {
        None
    }
    /// Lower the priority of the thread that calls this.
    fn work_quietly(&self) {}
}
pub struct NoPlatform;
impl Platform for NoPlatform {}
