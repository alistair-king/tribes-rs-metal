//! The list of servers on the Internet that TribesNext keeps. It only has
//! addresses, so `browse.rs` asks each server about itself.
use super::{account::fetch, trust::is_reachable, Sim};
use crate::clock::Instant;
use crate::vm::{Level, Vm};
use std::{
    net::SocketAddr,
    sync::mpsc::{channel, Receiver, TryRecvError},
    thread,
    time::Duration,
};

const PAGE: &str = "master.tribesnext.com:80";
const PATH: &str = "/list";
/// Until we ask for the list again. The servers themselves are asked each time.
const PAUSE: Duration = Duration::from_secs(60);
/// Far more servers than there are. Nobody can make us call the whole world.
const MOST: usize = 500;

pub(super) struct Listing {
    pub page: Option<String>,
    servers: Vec<SocketAddr>,
    asked: Option<Instant>,
    coming: Option<Receiver<Option<String>>>,
}
impl Default for Listing {
    fn default() -> Self {
        Self {
            // Tests have a list of their own.
            page: (!cfg!(test)).then(|| PAGE.into()),
            servers: Vec::new(),
            asked: None,
            coming: None,
        }
    }
}

/// One address with a port per line. The rest is ignored.
fn servers_in(text: &str) -> Vec<SocketAddr> {
    let mut servers = Vec::new();
    for address in text.lines().filter_map(|line| line.trim().parse().ok()) {
        if is_reachable(&address) && !servers.contains(&address) && servers.len() < MOST {
            servers.push(address);
        }
    }
    servers
}

impl Vm<Sim> {
    /// Add the servers of the list to the search that just began.
    pub(super) fn search_list(&mut self) {
        let listing = &mut self.host.listing;
        let Some(page) = listing.page.clone() else {
            return;
        };
        self.host.browse.listing = true;
        let is_new = matches!(listing.asked, Some(asked) if asked.elapsed() < PAUSE);
        if listing.coming.is_some() || is_new {
            return;
        }
        let (sender, coming) = channel();
        (listing.coming, listing.asked) = (Some(coming), Some(Instant::now()));
        // Without a thread nobody answers, and that is an answer too.
        let work = move || sender.send(fetch(&page, PATH).ok());
        let _ = thread::Builder::new().spawn(work);
    }
    /// Once the list is there, ask its servers if the search still goes on.
    pub(super) fn tick_listing(&mut self) {
        let listing = &mut self.host.listing;
        if let Some(coming) = &listing.coming {
            let text = match coming.try_recv() {
                Err(TryRecvError::Empty) => return,
                text => text.ok().flatten(),
            };
            listing.coming = None;
            if let Some(text) = text {
                listing.servers = servers_in(&text);
                self.host.net.listed = listing.servers.iter().copied().collect();
            } else {
                self.print(Level::Error, "The list of servers didn't answer.".into());
            }
        }
        if std::mem::take(&mut self.host.browse.listing) {
            self.host.browse.changed();
            for address in self.host.listing.servers.clone() {
                self.ask_server(address);
            }
        }
    }
}

#[test]
fn a_list_has_only_addresses_of_servers() {
    let text = "192.0.2.1:28000\r\n<b>no</b>\n0.0.0.0:28000\n224.0.0.1:1\n[::1]:28000\n\
                192.0.2.1:28000\n192.0.2.2:0\nexample.org:28000\n 192.0.2.2:28001 \n192.0.2.3\n";
    let expected = ["192.0.2.1:28000", "192.0.2.2:28001"];
    assert_eq!(servers_in(text), expected.map(|a| a.parse().unwrap()));
    let long = (0..=u16::MAX).map(|port| format!("192.0.2.1:{port}\n"));
    assert_eq!(servers_in(&long.collect::<String>()).len(), MOST);
}
