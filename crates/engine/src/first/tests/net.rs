//! Our own programs with each other.
use super::{
    screen::{menu, pages},
    *,
};
use crate::{
    first::{
        client,
        net::{
            letter::Letter,
            line::{Line, News, Silence},
        },
        program::Program,
        server,
        world::World,
    },
    vm::random,
};
use std::net::{Ipv4Addr, SocketAddr};

/// A line that loses, doubles and delays packets.
struct Bad {
    dice: u32,
    /// So many of 100 get lost, and so many come twice.
    lost: u32,
    twice: u32,
    /// Most milliseconds on the way.
    slow: u32,
    /// By the time of arrival.
    way: BTreeMap<(u32, u32), Vec<u8>>,
    count: u32,
}
impl Bad {
    fn new(dice: u32, lost: u32, twice: u32, slow: u32) -> Self {
        Self {
            dice,
            lost,
            twice,
            slow,
            way: BTreeMap::new(),
            count: 0,
        }
    }
    fn roll(&mut self, most: u32) -> u32 {
        (random(&mut self.dice) >> 8) % most.max(1)
    }
    fn put(&mut self, bytes: Vec<u8>, time: u32) {
        let times = 1 + u32::from(self.roll(100) < self.twice);
        for _ in 0..times {
            if self.roll(100) < self.lost {
                continue;
            }
            let time = time + 1 + self.roll(self.slow);
            self.count += 1;
            self.way.insert((time, self.count), bytes.clone());
        }
    }
    fn take(&mut self, time: u32) -> Vec<Vec<u8>> {
        let later = self.way.split_off(&(time + 1, 0));
        std::mem::replace(&mut self.way, later)
            .into_values()
            .collect()
    }
}

/// Both sides know of each packet whether it arrived, on any line.
#[test]
fn a_bad_line_tells_what_arrived() {
    for (seed, lost, twice, slow) in [(1, 0, 0, 1), (2, 10, 5, 60), (3, 40, 30, 300)] {
        let mut ways = [seed, seed + 9].map(|dice| Bad::new(dice, lost, twice, slow));
        let (line, packet) = Line::ask(0x1235, b"hello", 0);
        let mut lines = [Some(line), None];
        ways[0].put(packet, 0);
        let mut sent = [(); 2].map(|_| Vec::new());
        let mut got = [(); 2].map(|_| Vec::new());
        let mut fates = [(); 2].map(|_| BTreeMap::new());
        for time in 0..120_000 {
            for side in 0..2 {
                for bytes in ways[1 - side].take(time) {
                    let Some(line) = &mut lines[side] else {
                        let (mut line, letter) = Line::asked(&bytes, time).unwrap();
                        assert_eq!(letter, b"hello");
                        ways[side].put(line.welcome(b"come in", time), time);
                        lines[side] = Some(line);
                        continue;
                    };
                    let arrival = line.receive(&bytes, time);
                    for (number, arrived) in arrival.fates {
                        assert_eq!(fates[side].insert(number, arrived), None);
                    }
                    if let Some(answer) = arrival.answer {
                        ways[side].put(answer, time);
                    }
                    match arrival.news {
                        Some(News::Data(data)) => got[side].push(data),
                        Some(News::Welcome(data)) => assert_eq!(data, b"come in"),
                        Some(News::Joined) | None => {}
                        news => panic!("{news:?}"),
                    }
                }
                let Some(line) = &mut lines[side] else {
                    continue;
                };
                // For a while, nobody has anything to say.
                if time % 66 == 0 && !(50_000..70_000).contains(&time) && time < 110_000 {
                    let data = format!("{side} {time}").into_bytes();
                    if let Some((number, packet)) = line.send(&data, time) {
                        ways[side].put(packet, time);
                        sent[side].push((number, data));
                    }
                }
                if let Some(packet) = line.wait(time).expect("a connection") {
                    ways[side].put(packet, time);
                }
            }
        }
        for side in 0..2 {
            let known = &fates[side];
            let is_there = |(number, _): &&(u32, _)| known.get(number) == Some(&true);
            let there: Vec<_> = sent[side].iter().filter(is_there).map(|s| &s.1).collect();
            let arrived: Vec<_> = got[1 - side].iter().collect();
            println!(
                "OUT side {side}: {} sent, {} arrived, delay {}, loss {:.2}",
                sent[side].len(),
                there.len(),
                lines[side].as_ref().unwrap().delay,
                lines[side].as_ref().unwrap().loss,
            );
            assert_eq!(there, arrived);
            assert!(sent[side].iter().all(|s| known.contains_key(&s.0)));
            assert!(there.len() * 100 > sent[side].len() * (75 - lost as usize) / 2);
        }
    }
}
/// Someone who no longer answers is gone after 48 seconds.
#[test]
fn silence_ends_a_connection() {
    let (mut line, _) = Line::ask(7, b"", 0);
    let mut asks = 0;
    let end = (0..100_000).find(|time| match line.wait(*time) {
        Ok(packet) => {
            asks += u32::from(packet.is_some());
            false
        }
        Err(Silence) => true,
    });
    assert_eq!((asks, end), (15, Some(48_001)));
}
#[test]
fn a_connection_can_be_refused_or_ended() {
    let (mut own, packet) = Line::ask(8, b"me", 0);
    let (mut other, letter) = Line::asked(&packet, 5).unwrap();
    assert_eq!(letter, b"me");
    let news = own.receive(&other.refuse(b"full", 6), 9).news;
    assert_eq!(news, Some(News::Refused(b"full".into())));
    assert_eq!(own.wait(10), Err(Silence));

    let (mut own, packet) = Line::ask(9, b"me", 0);
    let (mut other, _) = Line::asked(&packet, 5).unwrap();
    let arrival = own.receive(&other.welcome(b"", 6), 9);
    let news = other.receive(&arrival.answer.unwrap(), 10).news;
    assert_eq!(news, Some(News::Joined));
    let news = own.receive(&other.leave(b"bye", 20), 25).news;
    assert_eq!(news, Some(News::Left(b"bye".into())));
    // A packet of another connection means nothing here.
    let (_, packet) = Line::ask(11, b"me", 0);
    let (mut own, _) = Line::ask(9, b"me", 0);
    assert_eq!(own.receive(&packet, 1), Default::default());
}

/// Two programs on this computer: a server, and a player in the menu.
struct Pair {
    server: Vm<World>,
    player: Program,
    folders: [PathBuf; 2],
}
impl Pair {
    fn new(mission: &str) -> Self {
        let user = somebody();
        let mut server = Vm::new(World::default(), Vfs::open(&installed(), &user).unwrap());
        server::register(&mut server);
        server.host.net.address = Some(Ipv4Addr::LOCALHOST);
        server.host.net.port = Some(0);
        server::run(&mut server, &["-dedicated", mission]).unwrap();
        let (player, other) = menu();
        Self {
            server,
            player,
            folders: [user, other],
        }
    }
    fn address(&self) -> SocketAddr {
        let host = self.server.host.net.host.as_ref();
        host.and_then(|host| host.address()).expect("a port")
    }
    fn wait(&mut self, seconds: f64) {
        for _ in 0..(seconds / 0.032) as u32 {
            self.player.advance(0.032);
            server::advance(&mut self.server, 0.032);
        }
    }
    fn join(&mut self) {
        let address = self.address();
        let script = format!("$Pref::PlayGameMode = \"JOIN\"; connect(\"IP:{address}\");");
        self.player.vm.set_global("errorString", "");
        self.player.vm.eval_text(&script);
        self.wait(0.5);
    }
    /// The clients on the server.
    fn guests(&self) -> Vec<u32> {
        self.server
            .host
            .server
            .clients
            .iter()
            .map(|c| c.id)
            .collect()
    }
    fn mistake(&self) -> String {
        let text = self.player.vm.global("errorString").to_string();
        text.rsplit('\n').next().unwrap_or_default().to_owned()
    }
}
impl Drop for Pair {
    fn drop(&mut self) {
        for folder in &self.folders {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}
#[test]
#[ignore = "requires the first game"]
fn players_join_and_leave_over_the_network() {
    let mut pair = Pair::new("Raindance");
    assert_eq!(pair.guests(), [0; 0]);
    pair.player
        .vm
        .set_global("PCFG::Name", "a\"b~ and a very long name");
    pair.join();
    assert_eq!(pair.guests(), [client::FIRST]);
    let id = client::FIRST.to_string();
    let mut asks = |name: &str| {
        let args = [id.as_str().into()];
        pair.server.call_in("Client", name, &args).to_string()
    };
    assert_eq!(asks("getName"), "a*b* and a very ");
    assert!(asks("getTransportAddress").starts_with("IP:127.0.0.1:"));
    // The server called functions of the player, and the other way round.
    let own = pair.player.vm.global("ServerName");
    assert_eq!(own, pair.server.global("Server::HostName"));
    assert_eq!(&*pair.player.vm.call("getManagerId", &[]), id);

    pair.player.vm.eval_text("disconnect();");
    pair.wait(0.2);
    assert_eq!(pair.guests(), [0; 0]);

    // The same program may come back, but not if the server says no.
    pair.join();
    assert_eq!(pair.guests().len(), 1);
    let kick = format!("Net::kick({}, \"Go away.\");", client::FIRST);
    pair.server.eval_text(&kick);
    pair.wait(0.2);
    assert_eq!(pair.guests(), [0; 0]);
    assert_eq!(pair.mistake(), "Go away.");

    pair.server.set_global("Server::Password", "secret");
    pair.join();
    assert_eq!(pair.mistake(), "Wrong password.");
    pair.player.vm.set_global("Server::JoinPassword", "secret");
    pair.join();
    assert_eq!(pair.guests().len(), 1);
    pair.player.vm.eval_text("disconnect();");
    pair.wait(0.2);
    pair.server.set_global("Server::MaxPlayers", "0");
    pair.join();
    assert_eq!(pair.mistake(), "Server is full.");
    assert_eq!(pair.guests(), [0; 0]);
}
#[test]
#[ignore = "requires the first game"]
fn a_server_that_falls_silent_is_gone() {
    let mut pair = Pair::new("Raindance");
    pair.join();
    assert!(pair.player.vm.host.is_mirror);
    // Nobody answers for a while, then for good.
    pair.player.advance(8.);
    pair.wait(1.);
    assert!(pair.player.vm.host.is_mirror);
    assert_eq!(pair.guests().len(), 1);
    pair.player.advance(60.);
    assert!(!pair.player.vm.host.is_mirror);
    assert_ne!(pages(&pair.player), ["loadinggui"]);
    // The server notices the same, but the player had time to say goodbye to
    // nobody.
    server::advance(&mut pair.server, 60.);
    assert_eq!(pair.guests(), [0; 0]);
}
#[test]
fn a_letter_says_who_wants_to_join() {
    let person = ["Someone", "MALE", "male1", "base"].map(str::to_owned);
    let letter = Letter::new("secret".into(), person);
    let bytes = letter.write();
    assert_eq!(Letter::read(&bytes).unwrap(), letter);
    assert_eq!(letter.mistake(), None);
    let mistake = |change: fn(&mut Letter)| {
        let mut letter = letter.clone();
        change(&mut letter);
        Letter::read(&letter.write()).unwrap().mistake()
    };
    assert_eq!(mistake(|l| l.release = "1.11".into()), None);
    assert_eq!(mistake(|l| l.version = 2), Some("Wrong packet version."));
    assert_eq!(
        mistake(|l| l.game = "Hunters".into()),
        Some("Wrong game type.")
    );
    assert_eq!(
        mistake(|l| l.release = "2.0".into()),
        Some("Wrong game version.")
    );
}
