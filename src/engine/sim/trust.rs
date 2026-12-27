//! What protects the player from servers of strangers: nobody outside the local
//! network hears from us before the player agrees, a server can't fill the
//! memory, and its texts don't become code.
use super::Sim;
use crate::engine::vm::{Level, Vm};
use std::{collections::HashSet, net::SocketAddr, rc::Rc};

/// How many things may be there because of one server. A long match with its
/// whole mission stays far below that.
const MOST_THINGS: usize = 300_000;
/// Answers and other events that wait because the server doesn't confirm any.
const MOST_WAITING: usize = 2_000;
const TOO_MUCH: &str = "The server sent more than any game needs, so you left it.";

#[derive(Default)]
pub(super) struct Trust {
    /// What to join if the player agrees.
    asked: Option<(SocketAddr, Vec<Rc<str>>)>,
    /// Texts from elsewhere that would do something if they were run as code.
    code: HashSet<Rc<str>>,
    /// How many things there were before.
    things: usize,
}
impl Trust {
    /// Remember a text that calls a function or sets a variable.
    pub fn hear(&mut self, text: &str) {
        let text = match text.strip_prefix('\u{1}') {
            Some(rest) => rest.trim_start_matches(|c: char| c.is_ascii_digit()),
            None => text,
        };
        let text = text.trim();
        let calls = text.split('(').rev().skip(1).any(|before| {
            let before = before.trim_end();
            before.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        });
        if calls && text.contains(')') || text.contains('$') && text.contains('=') {
            self.code.insert(text.into());
        }
    }
}

/// A single computer on the Internet, as far as an address can tell.
pub(super) fn is_reachable(address: &SocketAddr) -> bool {
    match address {
        SocketAddr::V4(v4) => {
            let ip = v4.ip();
            v4.port() != 0 && !ip.is_unspecified() && !ip.is_multicast() && !ip.is_broadcast()
        }
        SocketAddr::V6(_) => false,
    }
}

impl Vm<Sim> {
    /// Whether this server may be joined now. If it is far away, the player is
    /// asked first, and the answer goes through `connectAnyway`.
    pub(super) fn may_join(&mut self, address: SocketAddr, a: &[Rc<str>]) -> bool {
        if self.host.net.may_talk(&address) {
            return true;
        }
        if !is_reachable(&address) {
            let text = format!("{address}: no server can have this address");
            self.print(Level::Error, text);
            return false;
        }
        self.host.trust.asked = Some((address, a.to_vec()));
        let text = format!(
            "{address} is on the Internet, not in your local network. The server will see \
             the address of your connection and your player's name. Join it?"
        );
        let close = "CloseMessagePopup();";
        let args = ["JOIN A STRANGER", &text, "connectAnyway();", close].map(Rc::from);
        self.call("CloseMessagePopup", &[]);
        self.call("MessageBoxYesNo", &args);
        false
    }
    fn connect_anyway(&mut self) -> bool {
        let Some((address, args)) = self.host.trust.asked.take() else {
            return false;
        };
        self.host.net.agreed = Some(address);
        self.connect(&args)
    }
    /// A server let us in.
    pub(super) fn begin_trust(&mut self) {
        self.host.trust.code.clear();
        self.host.trust.things = self.things();
        // The login is over, and no script needs to know this any longer.
        self.set_global("LoginPassword", "");
    }
    fn things(&self) -> usize {
        let objects = self.host.objects.values();
        let objects = objects.map(|object| 1 + object.dynamic.len());
        self.size() + objects.sum::<usize>() + self.host.trust.code.len()
    }
    /// The reason to leave a server that sends too much.
    pub(super) fn is_flooded(&self, waiting: usize) -> Option<Rc<str>> {
        let more = self.things().saturating_sub(self.host.trust.things);
        (waiting > MOST_WAITING || more > MOST_THINGS).then(|| TOO_MUCH.into())
    }
    /// Whether code of a button holds a text from elsewhere that would run. The
    /// original's lobby puts the number of a player there as the server sent it.
    pub(super) fn is_foreign(&self, code: &str) -> bool {
        let mut texts = self.host.trust.code.iter();
        texts.any(|text| code.contains(&**text))
    }
}

/// The only function here that the original doesn't have.
pub(super) fn register(vm: &mut Vm<Sim>) {
    vm.register("", "connectAnyway", 0, 0, |vm, _| {
        vm.connect_anyway().into()
    });
}
