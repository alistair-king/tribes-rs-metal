//! The network of the first Tribes. Follows the original program, see
//! `docs/original-executable.md`.
use super::{player::TICK, world::World};
use crate::{
    matrix::Vector,
    network::packet::Rate,
    vm::{number::to_int, Vm},
};
use packet::Rates;
use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    io,
    net::Ipv4Addr,
    path::Path,
    rc::Rc,
};

pub(super) mod call;
pub(super) mod data;
pub(super) mod facts;
pub(super) mod host;
pub mod letter;
pub mod line;
pub mod link;
pub(super) mod masters;
pub(super) mod models;
mod news;
pub mod packet;
pub(super) mod port;
pub(super) mod search;
mod seen;
pub(super) use port::parse;

const TICK_MS: u32 = (TICK * 1000.) as u32;

pub(super) struct Net {
    /// Where others can reach this program, instead of what the settings say.
    pub address: Option<Ipv4Addr>,
    /// Instead of what the settings say.
    pub port: Option<u16>,
    /// Milliseconds since the program started, without pauses.
    pub time: u32,
    /// Players elsewhere on the server in this program.
    pub host: Option<host::Host>,
    /// What to say to clients who have to go.
    pub farewells: BTreeMap<u32, String>,
    /// Where shots exploded that end in this tick, and where that faces.
    pub hits: HashMap<u32, [Vector; 2]>,
    pub heard: Vec<Heard>,
    /// This player wants to join another server.
    pub call: Option<Box<call::Call>>,
    pub search: search::Search,
    /// Gets all packets from and to the server that this player joins.
    pub log: Option<Rc<File>>,
}
/// How long others can still hear of something that is gone, in seconds. Word
/// of it may get lost more than once.
const REMAINS: f64 = 2.;

impl Net {
    /// Something from a weapon explodes.
    pub fn hit(&mut self, id: u32, at: Vector, facing: Vector) {
        if self.host.is_some() {
            self.hits.insert(id, [at, facing]);
        }
    }
    /// Something is to be heard by players elsewhere.
    pub fn hear(&mut self, heard: Heard) {
        if self.host.is_some() {
            self.heard.push(heard);
        }
    }
    pub fn pass_time(&mut self) {
        self.time += TICK_MS;
    }
}
/// A sound that a script plays, by its data block, or the line of a voice.
pub(super) enum Heard {
    At(u32, Vector),
    With {
        object: u32,
        slot: u32,
        sound: Option<u32>,
    },
    Voice(u32, Rc<str>),
}
impl Default for Net {
    fn default() -> Self {
        Self {
            address: None,
            port: None,
            // Nothing arrived at 0.
            time: 1,
            host: None,
            farewells: BTreeMap::new(),
            hits: HashMap::new(),
            heard: Vec::new(),
            call: None,
            search: search::Search::default(),
            log: None,
        }
    }
}

/// Write all packets from and to a joined server to a new file.
pub fn log_packets(vm: &mut Vm<World>, file: &Path) -> io::Result<()> {
    vm.host.net.log = Some(Rc::new(File::create_new(file)?));
    Ok(())
}
/// Where others can reach this program: where `$Host::BindAddress` says, or
/// everywhere. Tests keep to themselves if they don't say anything else.
pub(super) fn own_address(vm: &Vm<World>) -> Option<Ipv4Addr> {
    let wish = vm.global("Host::BindAddress").parse();
    let usual = (!cfg!(test)).then(|| wish.unwrap_or(Ipv4Addr::UNSPECIFIED));
    vm.host.net.address.or(usual)
}

/// When to send, and how much. Both sides agree on it.
pub(super) struct Pace {
    rate: Rate,
    /// What this side can take.
    wanted: Rate,
    /// The other side has to hear of the one and the other.
    tells: [bool; 2],
    flying: BTreeMap<u32, [bool; 2]>,
    next: u32,
}
/// What the original takes without any settings, and its limits.
const USUAL_RATE: i32 = 10;
const RATES: [i32; 2] = [1, 30];
const USUAL_SIZE: i32 = 200;
const SIZES: [i32; 2] = [100, 450];

impl Pace {
    fn new(vm: &Vm<World>) -> Self {
        let setting = |name: &str, usual, [least, most]: [i32; 2]| {
            let text = vm.global(&format!("pref::Packet{name}"));
            let number = to_int(&text) as i32;
            let number = if text.is_empty() { usual } else { number };
            number.clamp(least, most) as u32
        };
        let rate = Rate {
            pause: 1000 / setting("Rate", USUAL_RATE, RATES),
            size: setting("Size", USUAL_SIZE, SIZES),
        };
        Self {
            rate,
            wanted: rate,
            tells: [false, true],
            flying: BTreeMap::new(),
            next: 0,
        }
    }
    fn take(&mut self, [is, wants]: Rates) {
        if let Some(is) = is {
            self.rate = is;
        }
        if let Some(wants) = wants {
            let rate = Rate {
                pause: wants.pause.max(self.wanted.pause),
                size: wants.size.min(self.wanted.size),
            };
            if self.rate != rate {
                self.rate = rate;
                self.tells[0] = true;
            }
        }
    }
    /// If it is time for a packet.
    fn is_due(&mut self, now: u32) -> bool {
        let is_due = now >= self.next;
        if is_due {
            // Short pauses are only right on average.
            let next = self.next + self.rate.pause;
            self.next = next.max((now + 1).saturating_sub(TICK_MS));
        }
        is_due
    }
    fn put(&mut self) -> (Rates, [bool; 2]) {
        let tells = std::mem::take(&mut self.tells);
        let rates = [
            tells[0].then_some(self.rate),
            tells[1].then_some(self.wanted),
        ];
        (rates, tells)
    }
    fn sent(&mut self, packet: u32, tells: [bool; 2]) {
        if tells != [false; 2] {
            self.flying.insert(packet, tells);
        }
    }
    fn settle(&mut self, packet: u32, arrived: bool) {
        let tells = self.flying.remove(&packet);
        for i in 0..2 {
            self.tells[i] |= !arrived && tells.is_some_and(|tells| tells[i]);
        }
    }
}
