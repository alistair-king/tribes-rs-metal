//! Our own programs with each other.
use super::{
    screen::{input, menu, pages},
    *,
};
use crate::{
    draw::{Game, Kind},
    first::{
        client,
        effects::Form,
        net::{
            data, facts,
            letter::{self, older, Letter},
            line::{Line, News, Silence},
            link::Link,
            port::loss,
        },
        player::Move,
        program::Program,
        recording::Block,
        server,
        world::World,
    },
    matrix::Vector,
    network::{
        bits::{Reader, Writer},
        wire::{self, Known, Record, Value, FIRST, NO_DATA},
    },
    vm::random,
};
use std::{
    f32::consts::PI,
    net::{Ipv4Addr, SocketAddr},
    rc::Rc,
};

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

/// If the welcome gets lost, the next question brings it again.
#[test]
fn a_lost_welcome_comes_again() {
    let (mut player, question) = Line::ask(0x1235, b"hello", 0);
    let (mut server, _) = Line::asked(&question, 0).unwrap();
    server.welcome(b"come in", 0);
    let again = player.wait(3001).unwrap().expect("a question");
    let answer = server.receive(&again, 3001).answer.expect("an answer");
    let news = player.receive(&answer, 3002).news;
    assert!(matches!(news, Some(News::Welcome(data)) if data == b"come in"));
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

/// Servers before version 1.40 only send the two numbers.
#[test]
fn a_welcome_says_how_a_server_speaks() {
    let read = |bytes: &[u8]| letter::read_welcome(bytes);
    let old = letter::write_welcome(2050, 2048, false);
    assert_eq!(old, [2, 8, 0, 0, 0, 8, 0, 0]);
    assert_eq!(read(&old), Ok((2050, false)));
    let new = letter::write_welcome(2050, 2048, true);
    assert_eq!(new, [2, 8, 0, 0, 0, 8, 0, 0x80, 1, 1]);
    assert_eq!(read(&new), Ok((2050, true)));
    // What we don't know isn't guessed.
    let later = [&new[..9], &[50, 1, 1]].concat();
    assert!(read(&later).unwrap_err().contains("version 1.50"));
    assert!(read(&new[..9]).is_err());
    assert!(read(&old[..7]).is_err());
}
/// The numbers of data blocks, as versions 1.11 and 1.40 send them.
#[test]
fn data_blocks_have_wider_numbers_since_1_40() {
    let block = |count: u32, index: u32| Record {
        class: "DataBlockEvent",
        fields: vec![
            ("type", Value::Number(30.)),
            ("count", Value::Number(count.into())),
            ("index", Value::Number(index.into())),
        ],
    };
    for (is_1_40, bytes) in [
        (false, &[0x1e, 0xc0, 0x3f][..]),
        (true, &[0x1e, 0, 0, 0, 0xc0, 0xff, 0xff, 0xff, 0x3f]),
    ] {
        let mut known = Known {
            protocol: FIRST,
            is_1_40,
            ..Known::default()
        };
        let mut bits = Writer::default();
        wire::write(&mut bits, &mut known, &block(0, NO_DATA), true).unwrap();
        assert_eq!(bits.bytes, bytes);
        let read = |bytes: &[u8], known: &mut Known| {
            wire::read(&mut Reader::new(bytes), known, "DataBlockEvent", true)
        };
        assert_eq!(read(bytes, &mut known).unwrap().int("count"), Some(0));
        // Nobody has so many.
        let mut bits = Writer::default();
        let many = block(1 << 20, NO_DATA);
        wire::write(&mut bits, &mut known, &many, true).unwrap();
        assert_eq!(read(&bits.bytes, &mut known).is_err(), is_1_40);
    }
}

/// Two programs on this computer: a server, and a player in the menu.
pub(super) struct Pair {
    pub server: Vm<World>,
    pub player: Program,
    folders: [PathBuf; 2],
}
impl Pair {
    pub fn new(mission: &str) -> Self {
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
    pub fn address(&self) -> SocketAddr {
        let host = self.server.host.net.host.as_ref();
        host.and_then(|host| host.address()).expect("a port")
    }
    pub fn wait(&mut self, seconds: f64) {
        for _ in 0..(seconds / 0.032) as u32 {
            self.player.frame(0.032, [960., 600.]);
            server::advance(&mut self.server, 0.032);
        }
    }
    /// False if it didn't happen in time.
    pub fn wait_until(&mut self, seconds: f64, is_so: impl Fn(&Self) -> bool) -> bool {
        (0..(seconds / 0.032) as u32).any(|_| {
            self.wait(0.033);
            is_so(self)
        })
    }
    fn join(&mut self) {
        let address = self.address();
        let script = format!("$Pref::PlayGameMode = \"JOIN\"; connect(\"IP:{address}\");");
        self.player.vm.set_global("errorString", "");
        self.player.vm.eval_text(&script);
        self.wait(0.5);
    }
    /// Hold a key or button of the player.
    pub fn hold(&mut self, key: &'static str, seconds: f64) {
        for down in [1, 0] {
            self.press(key, down);
            self.wait(if down == 1 { seconds } else { 0.1 });
        }
    }
    pub fn press(&mut self, key: &'static str, down: u32) {
        let kind = if key.starts_with("button") {
            Kind::Button
        } else {
            Kind::Key
        };
        self.player.event(input(kind, key, 0, down));
    }
    /// The body of the player on the server.
    pub fn body(&self) -> u32 {
        let client = self.server.host.server.client_by_id(client::FIRST);
        client.unwrap().owned.expect("a body")
    }
    /// The clients on the server.
    pub fn guests(&self) -> Vec<u32> {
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
impl Pair {
    /// The objects that the player knows: here, and there.
    pub fn known(&self) -> Vec<[u32; 2]> {
        let host = self.server.host.net.host.as_ref().unwrap();
        let mirror = self.player.vm.host.mirror.as_ref().expect("a server");
        let known = host.known(client::FIRST).into_iter();
        let known = known.map(|(id, number)| (id, mirror.object(number)));
        // Lights have no use there.
        let known = known.filter(|(id, _)| !self.server.host.is_a(*id, "SimLight"));
        known
            .map(|(id, there)| [id, there.unwrap_or_else(|| panic!("{id} is missing"))])
            .collect()
    }
    /// Everything that the player knows has to be as the server has it.
    pub fn compare(&self) -> BTreeMap<String, u32> {
        let (here, there) = (&self.server.host, &self.player.vm.host);
        let mut counts = BTreeMap::new();
        for [id, other] in self.known() {
            let class = here.class(id);
            let name = facts::class_of(&class).unwrap();
            let place = format!("{class} {id}");
            assert!(there.class(other).eq_ignore_ascii_case(name), "{place}");
            *counts.entry(name.to_owned()).or_default() += 1;
            if facts::SCENERY.contains(&name) {
                let [a, b] = [(here, id), (there, other)].map(|(world, id)| {
                    let mut fields = data::record(world, id, name).fields;
                    // Buildings belong to nobody.
                    fields.retain(|(name, _)| !["team", "owner", "control"].contains(name));
                    fields
                });
                assert_eq!(a, b, "{place}");
                continue;
            }
            let bases = here.base(id).zip(there.base(other));
            let (a, b) = bases.unwrap_or_else(|| panic!("{place} is gone"));
            let number = |world: &World, data: Option<u32>| data::place(world, data?);
            assert_eq!(number(here, a.data), number(there, b.data), "{place}");
            assert_eq!(a.team, b.team, "{place}");
            assert!(a.state == b.state, "{place}");
            let has_state = ["StaticShape", "Sensor", "Turret", "Moveable"].contains(&name);
            assert!(!has_state || a.is_active == b.is_active, "{place}");
            assert_eq!(a.route.is_some(), b.route.is_some(), "{place}");
            // The others only have a name while the map is open.
            let is_mark = name == "StaticShape" && here.server.marks.contains(&Some(id));
            assert!(!is_mark || a.map_name == b.map_name, "{place}");
            let far = |a: Vector, b: Vector| (0..3).map(|i| (a[i] - b[i]).abs()).sum::<f32>();
            // Lifts and players may have gone on.
            let most = if a.route.is_some() || a.body.is_some() {
                1.
            } else {
                0.01
            };
            assert!(
                far(a.position, b.position) < most,
                "{place}: {:?} {:?}",
                a.position,
                b.position
            );
        }
        counts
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
    assert!(letter.is_1_40());
    assert_eq!(mistake(|l| l.release = "1.12".into()), None);
    let old = mistake(|l| l.release = "1.0".into()).unwrap();
    assert!(old.contains("version 1.11"));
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

/// A server can ask for the same models as it has.
#[test]
#[ignore = "requires the first game"]
fn models_have_to_be_those_of_the_server() {
    const ASKED: [&str; 5] = ["Flag", "Chaingun", "larmor", "ChaingunBullet", "bulletExp0"];
    let mut pair = Pair::new("Raindance");
    let world = &mut pair.server.host;
    for name in ASKED {
        let id = world.find_data(name).unwrap();
        world.set_native(id, "validateshape", "true".into());
        if name != "larmor" {
            world.set_native(id, "validatematerials", "true".into());
        }
    }
    pair.join();
    assert!(
        pair.wait_until(12., |pair| pair.player.vm.host.mirror.is_some()
            && *pair.player.vm.global("ServerMission") == *"Raindance")
    );
    assert_eq!(pair.mistake(), "");
    pair.compare();
    let there = &pair.player.vm.host;
    for name in ASKED {
        let here = &pair.server.host;
        let id = here.find_data(name).unwrap();
        let class = here.class(id);
        let other = there
            .all_data(&class)
            .nth(data::place(here, id).unwrap() as usize);
        let other = other.unwrap();
        for field in [
            "shapeFile",
            "bulletShapeName",
            "shapeName",
            "validateShape",
            "validateMaterials",
        ] {
            let [a, b] = [here.text(id, field), there.text(other, field)];
            assert!(a.eq_ignore_ascii_case(b), "{name} {field}: {a} {b}");
        }
    }

    let mut pair = Pair::new("Raindance");
    let world = &mut pair.server.host;
    let id = world.find_data("Flag").unwrap();
    world.set_native(id, "validateshape", "true".into());
    world.set_native(id, "checksum", "1".into());
    pair.join();
    assert!(pair.wait_until(12., |pair| !pair.mistake().is_empty()));
    let text = "Client side model flag.dts or its textures do not match";
    assert!(pair
        .mistake()
        .to_lowercase()
        .starts_with(&text.to_lowercase()));
    pair.wait(0.5);
    assert!(pair.player.vm.host.mirror.is_none() && pair.guests().is_empty());
}

/// The data blocks of a server of the time are in a recording. Ours says the
/// same about the same scripts.
#[test]
#[ignore = "requires the first game"]
fn data_blocks_are_those_of_the_original() {
    // What the original never sets, and what its servers had in other versions.
    const OTHERS: [&str; 11] = [
        "isPerspective",
        "isVisible",
        "showInventory",
        "explodeOnRest",
        "boxCrouchHeight",
        "boxNormalHeight",
        "mapFilter",
        "description",
        "price",
        "liveTime",
        "totalTime",
    ];
    let vm = begin("Raindance");
    let world = &vm.host;
    let is_same = |a: &Value, b: &Value| match (a, b) {
        (Value::Text(a), Value::Text(b)) => a.eq_ignore_ascii_case(b),
        (Value::Number(a), Value::Number(b)) => (a - b).abs() < 0.005,
        (Value::Word(a), Value::Word(b)) if a != b => {
            let [a, b] = [a, b].map(|n| f32::from_bits(*n));
            (a - b).abs() < 2e-5 * a.abs()
        }
        _ => a == b,
    };
    let (_, recording) = recordings::recordings().swap_remove(0);
    let mut link = Link::default();
    let (mut count, mut wrong) = (0, BTreeMap::new());
    for (_, block) in recording.blocks() {
        let Block::Packet(packet) = block else {
            continue;
        };
        for event in link.receive(packet).unwrap().events {
            let Some(Value::Record(data)) = event.get("data") else {
                continue;
            };
            let index = event.int("index").unwrap() as usize;
            let id = world.all_data(data.class).nth(index).unwrap();
            let own = data::record(world, id, data.class);
            count += 1;
            assert_eq!(own.fields.len(), data.fields.len(), "{}", world.name(id));
            for (a, b) in data.fields.iter().zip(&own.fields) {
                assert_eq!(a.0, b.0, "{}", world.name(id));
                if !is_same(&a.1, &b.1) && !OTHERS.contains(&a.0) {
                    let place = format!("{} {}: {:?} {:?}", data.class, a.0, a.1, b.1);
                    wrong.insert(place, world.name(id));
                }
            }
        }
    }
    println!("{count} data blocks, {wrong:#?}");
    assert_eq!((count, wrong.len()), (388, 0));
}
/// Join a server with each of these missions and compare the worlds.
fn missions_arrive(part: usize) {
    let missions = crate::first::world::missions(&installed(), &nobody()).unwrap();
    let mut all = BTreeMap::new();
    for mission in missions.iter().skip(part).step_by(PARTS) {
        let mut pair = Pair::new(mission);
        pair.join();
        // On a busy computer packets come late, and names of things last.
        pair.wait(30.);
        assert_eq!(pair.mistake(), "", "{mission}");
        let [here, there] = [&pair.server, &pair.player.vm].map(|vm| {
            let server = &vm.host.server;
            let mut people: Vec<_> = server.clients.iter().collect();
            people.sort_by_key(|client| client.id);
            let people = people.into_iter();
            let people = people.map(|c| (c.id, c.person.name.clone(), c.team, c.skin.clone()));
            {
                let scores: Vec<_> = server
                    .scores
                    .range(0..)
                    .map(|s| (*s.0, s.1.clone()))
                    .collect();
                let team = server.client_by_id(client::FIRST).unwrap().team;
                let lines = server.objectives.get(&team).cloned().unwrap_or_default();
                (
                    people.collect::<Vec<_>>(),
                    server.headings.clone(),
                    scores,
                    lines,
                )
            }
        });
        assert_eq!(here, there, "{mission}");
        // The server only says this once the player has got the scenery.
        assert_eq!(*pair.player.vm.global("ServerMission"), **mission);
        let counts = pair.compare();
        println!("{mission}: {counts:?}");
        for class in ["SimTerrain", "Sky", "SimPalette", "ObserverCamera"] {
            assert!(counts.contains_key(class), "{mission} has no {class}");
        }
        for (class, count) in counts {
            *all.entry(class).or_insert(0) += count;
        }
    }
    for class in ["Turret", "StaticShape", "InteriorShape", "Item"] {
        assert!(all.contains_key(class), "no {class}");
    }
}
const PARTS: usize = 6;
#[test]
#[ignore = "requires the first game"]
fn missions_arrive_first() {
    missions_arrive(0);
}
#[test]
#[ignore = "requires the first game"]
fn missions_arrive_second() {
    missions_arrive(1);
}
#[test]
#[ignore = "requires the first game"]
fn missions_arrive_third() {
    missions_arrive(2);
}
#[test]
#[ignore = "requires the first game"]
fn missions_arrive_fourth() {
    missions_arrive(3);
}
#[test]
#[ignore = "requires the first game"]
fn missions_arrive_fifth() {
    missions_arrive(4);
}
#[test]
#[ignore = "requires the first game"]
fn missions_arrive_last() {
    missions_arrive(5);
}

/// Where something exploded in this tick.
fn explosions(world: &World) -> impl Iterator<Item = Vector> + '_ {
    let all = world.effects.all.iter();
    // Smoke has no variants.
    let all = all.filter(|e| matches!(e.form, Form::Shape { pick, .. } if pick > 0.));
    all.filter(|effect| effect.start == world.server.time)
        .map(|effect| effect.at)
}
/// Someone fires every weapon next to a player elsewhere.
fn a_fight_arrives(one_of: u32, is_older: bool) {
    loss::ONE_OF.set(one_of);
    older::IS_ON.set(is_older);
    let mut pair = Pair::new("BloodRunsCold");
    pair.join();
    // The match only begins after a while.
    pair.wait(30.);
    let begins = pair.wait_until(30., |pair| pages(&pair.player) == ["playgui"]);
    assert!(begins, "{:?}", pages(&pair.player));
    let server = &mut pair.server;
    let other = client::join(server, client::Person::default());
    pair.wait(1.);
    let body = |pair: &Pair, id| {
        let client = pair.server.host.server.client_by_id(id).unwrap();
        client.owned.expect("a body")
    };
    for id in [client::FIRST, other] {
        for is_down in [true, false] {
            client::watcher_fires(&mut pair.server, id, is_down);
        }
    }
    let owned = |pair: &Pair| {
        let server = &pair.server.host.server;
        [client::FIRST, other].map(|id| server.client_by_id(id).unwrap().owned)
    };
    let are_there = pair.wait_until(30., |pair| {
        let known: Vec<_> = pair.known().into_iter().map(|[id, _]| id).collect();
        let is_known = |id: Option<u32>| id.is_some_and(|id| known.contains(&id));
        owned(pair).into_iter().all(is_known)
    });
    assert!(are_there, "{:?} {:?}", owned(&pair), pair.known());
    let [own, shooter] = [client::FIRST, other].map(|id| body(&pair, id));
    let [x, y, z] = pair.server.host.place(own).position;
    let base = pair.server.host.base_mut(shooter).unwrap();
    base.position = [x + 4., y, z + 2.];
    base.energy = 60.;
    pair.wait(2.);
    let known: BTreeMap<_, _> = pair.known().into_iter().map(|[a, b]| (a, b)).collect();
    let there = |id: u32| *known.get(&id).expect("a known body");
    let own_client = pair.player.vm.host.local.steered(&pair.player.vm.host);
    assert_eq!(own_client, Some(there(own)));

    let weapons = [
        ("Blaster", "", "Bullet"),
        ("Chaingun", "BulletAmmo", "Bullet"),
        ("PlasmaGun", "PlasmaAmmo", "Bullet"),
        ("GrenadeLauncher", "GrenadeAmmo", "Grenade"),
        ("Mortar", "MortarAmmo", "Grenade"),
        ("DiscLauncher", "DiscAmmo", "Rocket"),
        ("LaserRifle", "", "beam"),
        ("EnergyRifle", "", "Lightning"),
        ("TargetingLaser", "", "TargetLaser"),
        ("RepairGun", "", "RepairEffect"),
    ];
    for (weapon, ammo, shot) in weapons {
        let mut asks = |name: &str, args: &[&str]| {
            let mut all = vec![other.to_string().into()];
            all.extend(args.iter().map(|arg| Rc::from(*arg)));
            pair.server.call_in("Player", name, &all).to_string()
        };
        if !ammo.is_empty() {
            asks("setItemCount", &[ammo, "3"]);
        }
        asks("setItemCount", &[weapon, "1"]);
        asks("mountItem", &[weapon, "0"]);
        pair.wait(1.5);
        let held = |world: &World, id: u32| {
            let mounted = world.base(id)?.gear.mounted[0].as_ref()?;
            data::place(world, mounted.item)
        };
        let is = held(&pair.server.host, shooter);
        assert!(is.is_some(), "{weapon}");
        // Whatever gets lost only comes later.
        let arrives = pair.wait_until(8., |pair| held(&pair.player.vm.host, there(shooter)) == is);
        assert!(arrives, "{weapon}");

        let gear = &pair.server.host.base(shooter).unwrap().gear;
        assert!(!gear.is_dead(), "{weapon}");
        let (mut all, mut seen, mut has_shot) = (Vec::new(), Vec::new(), [false; 2]);
        for tick in 0..190 {
            let to = pair.server.host.place(own).position;
            let base = pair.server.host.base_mut(shooter).unwrap();
            base.energy = base.energy.max(30.);
            base.damage = 0.;
            // A little down, so that it hits the ground, or at the player.
            let repairs = weapon == "RepairGun";
            let turned = if repairs { [PI / 2., -0.1] } else { [0., -0.3] };
            base.body.as_mut().unwrap().player.turned = turned;
            base.rotation[2] = turned[0];
            if repairs {
                base.position = [to[0] + 4., to[1], to[2]];
                base.velocity = [0.; 3];
            }
            let hurt = if repairs { 0.5 } else { 0. };
            pair.server.host.base_mut(own).unwrap().damage = hurt;
            let wish = Move {
                fire: tick < if ammo.is_empty() { 60 } else { 25 },
                ..Move::default()
            };
            client::steer(&mut pair.server, other, wish);
            pair.wait(0.032);
            let worlds = [&pair.server.host, &pair.player.vm.host];
            for (has_shot, world) in has_shot.iter_mut().zip(worlds) {
                *has_shot |= match shot {
                    "beam" => {
                        let mut effects = world.effects.all.iter();
                        effects.any(|effect| matches!(effect.form, Form::Beam { .. }))
                    }
                    _ => world.all(&[shot]).next().is_some(),
                };
            }
            all.extend(explosions(&pair.server.host));
            seen.extend(explosions(&pair.player.vm.host));
        }
        // Some hit the ground before anyone sees them fly.
        assert!(has_shot[1] || !seen.is_empty(), "{weapon} {has_shot:?}");
        println!("{weapon}: {} explosions, {} there", all.len(), seen.len());
        // The server doesn't tell of explosions that are over for 2 seconds. So
        // one can be missing if its packets get lost again and again.
        let most_missing = usize::from(one_of != 0);
        assert!(seen.len() <= all.len(), "{weapon}: {all:?} {seen:?}");
        let mut missing = all.clone();
        missing.retain(|at| {
            let far = |other: &Vector| {
                let way: Vector = std::array::from_fn(|i| other[i] - at[i]);
                way.iter().map(|n| n * n).sum::<f32>().sqrt()
            };
            let mut others = seen.iter();
            !others.any(|other| far(other) < 1.)
        });
        let count = missing.len().max(all.len() - seen.len());
        assert!(
            count <= most_missing,
            "{weapon} at {missing:?}: {all:?} {seen:?}"
        );
    }
    pair.wait(1.);
    pair.compare();
    let warnings = pair.server.console.iter();
    let mut warnings = warnings.filter(|(_, line)| line.contains("can't be sent"));
    assert!(warnings.next().is_none());

    // The next mission.
    pair.server.eval_text("Server::loadMission(\"Raindance\");");
    pair.wait(40.);
    assert_eq!(*pair.player.vm.global("ServerMission"), *"Raindance");
    let counts = pair.compare();
    assert!(counts["Turret"] > 0, "{counts:?}");
    loss::ONE_OF.set(0);
}
#[test]
#[ignore = "requires the first game"]
fn a_fight_arrives_as_it_is() {
    a_fight_arrives(0, false);
}
#[test]
#[ignore = "requires the first game"]
fn a_fight_arrives_although_packets_get_lost() {
    a_fight_arrives(6, true);
}

/// The script of a player also works on a server elsewhere.
#[test]
#[ignore = "requires the first game"]
fn a_script_skis_on_a_server() {
    let mut pair = Pair::new("BloodRunsCold");
    pair.join();
    let begins = pair.wait_until(60., |pair| pages(&pair.player) == ["playgui"]);
    assert!(begins);
    pair.wait(12.);
    pair.hold("button0", 0.1);
    pair.wait(30.);
    pair.player.vm.eval_text(super::screen::SKI);
    let body = pair.body();
    let mut heights = Vec::new();
    pair.press("space", 1);
    for _ in 0..200 {
        pair.wait(0.033);
        heights.push(pair.server.host.place(body).position[2]);
    }
    pair.press("space", 0);
    let jumps = super::screen::jumps(&heights);
    assert!(jumps >= 2, "{jumps} jumps");
}
