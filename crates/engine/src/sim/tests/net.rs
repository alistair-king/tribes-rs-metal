//! Several programs that play one game over the network.
use super::{bases::is_true, interface::click, *};
use crate::network::{
    bits::{Reader, Writer},
    greeting::PROTOCOL,
    packet::Change,
    recording::{self, Recording},
    wire::{self, Known, Record},
};
use crate::sim::{methods::truth, net::Bad, serve::Teller};

/// Put datablocks into an empty program and take them out again.
fn copied(vm: &mut Vm<Sim>, records: &[(u32, Record)]) -> Vec<wire::Built> {
    let mut known = HashMap::new();
    for (number, record) in records {
        let class = vm.host.classes.find(record.class).unwrap();
        known.insert(*number, vm.host.insert(class, "", true));
    }
    for (number, record) in records {
        vm.host.fill(known[number], record, &known);
    }
    for (number, _) in records {
        vm.register_object(known[number]);
    }
    for (_, record) in records {
        if let Some(file) = record.text("shapeFile") {
            vm.file_sum(&format!("shapes/{file}"));
        }
    }
    let numbers = known.iter().map(|(number, id)| (*id, *number)).collect();
    let ids = records.iter().map(|(number, _)| known[number]);
    ids.map(|id| vm.host.describe_datablock(id, &numbers))
        .collect()
}
/// Whether two values are the same as far as a message can tell.
fn alike(a: &wire::Value, b: &wire::Value) -> bool {
    match (a, b) {
        (wire::Value::Number(a), wire::Value::Number(b)) => (a - b).abs() <= 1e-6 * a.abs().max(1.),
        (wire::Value::Word(a), wire::Value::Word(b)) => {
            a == b || (f32::from_bits(*a) - f32::from_bits(*b)).abs() < 1e-5
        }
        (wire::Value::Pose(a), wire::Value::Pose(b)) => {
            a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3)
        }
        (a, b) => a == b,
    }
}
/// The numbers of a state's sequences need the model.
const NOT_KEPT: [&str; 3] = ["sequence", "sequenceVis", "stateFlashSequence"];

#[test]
fn datablocks_of_the_original_survive() {
    let Some(folder) = std::env::var_os("TRIBES_RECORDINGS") else {
        return println!("skipped: TRIBES_RECORDINGS isn't set");
    };
    let mut count = 0;
    for file in std::fs::read_dir(folder).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_none_or(|end| end != "rec") {
            continue;
        }
        let recording = Recording::open(&path).unwrap();
        if recording.protocol != PROTOCOL {
            continue;
        }
        let wheels = recording::wheels(Vfs::open(&installed(), Path::new("none")).unwrap());
        let (_, start) = recording.start(wheels).unwrap();
        let mut records = Vec::new();
        for event in start.all("event") {
            let wire::Value::Record(event) = event else {
                continue;
            };
            for data in event.all("data") {
                if let wire::Value::Record(data) = data {
                    records.push((event.int("object").unwrap() as u32, (**data).clone()));
                }
            }
        }
        let (mut vm, _dir) = machine("copies");
        vm.files = Vfs::open(&installed(), Path::new("none")).unwrap();
        for ((_, record), copy) in records.iter().zip(copied(&mut vm, &records)) {
            if record.class == "TSShapeConstructor" {
                continue;
            }
            count += 1;
            let kept = |fields: &[(&'static str, wire::Value)]| -> Vec<_> {
                let kept = fields.iter().filter(|field| !NOT_KEPT.contains(&field.0));
                kept.cloned().collect()
            };
            let (old, new) = (kept(&record.fields), kept(&copy.record(|_| true).fields));
            let same = |(a, b): &(&(&str, wire::Value), &(&str, wire::Value))| {
                a.0 == b.0 && alike(&a.1, &b.1)
            };
            let odd = old.iter().zip(&new).find(|pair| !same(pair));
            assert_eq!(odd, None, "{}", record.class);
            assert_eq!(old.len(), new.len(), "{}", record.class);
        }
    }
    assert!(count > 0);
}

/// Whatever is in a game can be described, and reads back the same.
#[test]
#[ignore = "requires the local installer"]
fn objects_survive_a_packet() {
    let user = folder("objects");
    let vm = serve(&user, "Katabatic", "CTF", &[]);
    let ids = vm.host.sent_objects();
    let ghosts: HashMap<_, _> = ids.into_iter().zip(0..).collect();
    let datablocks = vm.host.numbered_datablocks().into_iter();
    let datablocks: HashMap<_, _> = datablocks.map(|(number, id)| (id, number)).collect();
    let known = || Known {
        protocol: PROTOCOL,
        ..Known::default()
    };
    let (mut from, mut to) = (known(), known());
    for (&id, &number) in &ghosts {
        for new in [true, false] {
            let teller = Teller {
                vm: &vm,
                ghosts: &ghosts,
                datablocks: &datablocks,
                steers: false,
                direct: false,
                new,
                wheels: None,
            };
            let built = teller.describe(id);
            assert_eq!(built.missing, [""; 0], "{}", vm.host.class(id).name);
            let sent = built.record(|_| true);
            let change = if new { Change::New } else { Change::Update }(sent.clone());
            let mut bits = Writer::default();
            change.write(&mut bits, &mut from, number, 10).unwrap();
            let mut read = Reader::new(&bits.bytes);
            assert!(read.flag().unwrap());
            let back = Change::read(&mut read, &mut to, 10).unwrap().1;
            assert!(read.left() < 8);
            let (Change::New(back) | Change::Update(back)) = back else {
                panic!("it went away");
            };
            // What is left out and what is empty are the same in a packet.
            let full = |record: &Record| -> Vec<_> {
                let fields = record.fields.iter();
                let full = fields.filter(|field| field.1 != wire::Value::None);
                full.map(|field| field.0).collect()
            };
            assert_eq!(full(&sent), full(&back), "{}", sent.class);
        }
    }
}

/// A program with a screen that is in the main menu.
pub(super) fn client(user: &Folder, name: &str) -> Vm<Sim> {
    let prefs = user.0.join("user/base/prefs");
    std::fs::create_dir_all(&prefs).unwrap();
    std::fs::write(
        prefs.join("clientPrefs.cs"),
        format!(
            "$pref::AcceptedEULA = true; $pref::SkipIntro = true;\n\
             $pref::Player0 = \"{name}\\tHuman Male\\tbeagle\\tMale1\\t1\";\n\
             $pref::Player::Count = 1; $pref::Player::Current = 0;\n"
        ),
    )
    .unwrap();
    let mut vm = boot::boot(
        &tribes_mac::Mac,
        &installed(),
        &user.0.join("user"),
        &["-nologin"],
    )
    .unwrap();
    boot::run(&mut vm, 1000);
    vm
}
/// A server and players that connect to it, each in a program of its own.
pub(super) struct Party {
    pub vms: Vec<Vm<Sim>>,
    pub users: Vec<Folder>,
}
impl Party {
    pub fn start(name: &str, mission: &str, players: &[&str]) -> Self {
        let user = folder(&format!("{name}-server"));
        let mut server = serve(&user, mission, "CTF", &[]);
        server.seed_random(1);
        server.eval_text(
            "setNetPort(0);
             function pl(%i) { return ClientGroup.getObject(%i).player; }",
        );
        let port = server.host.net.address().unwrap().port();
        let mut party = Self {
            vms: vec![server],
            users: vec![user],
        };
        for (i, player) in players.iter().enumerate() {
            let user = folder(&format!("{name}-{player}"));
            let mut vm = client(&user, player);
            vm.eval_text(&format!("JoinGame(\"IP:127.0.0.1:{port}\");"));
            party.vms.push(vm);
            party.users.push(user);
            // One after the other, so that everyone's number is certain.
            party.until(10, 0, &format!("ClientGroup.getCount() == {}", i + 1));
        }
        party
    }
    pub fn wait(&mut self, milliseconds: u32) {
        for _ in 0..milliseconds / boot::TICK {
            self.vms.iter_mut().for_each(Vm::tick);
        }
    }
    pub fn until(&mut self, seconds: u32, vm: usize, code: &str) {
        for _ in 0..seconds * 4 {
            if is_true(&mut self.vms[vm], code) {
                return;
            }
            self.wait(250);
        }
        panic!("program {vm}: never {code}");
    }
    /// Every packet takes 150 ms each way, and one of 20 gets lost.
    pub fn worsen(&mut self) {
        let bad = "setSimulatedNetParams(0.05, 150);";
        let count = self.vms.len() - 1;
        self.until(10, 0, &format!("ClientGroup.getCount() == {count}"));
        self.wait(200);
        for i in 0..count {
            self.server(&format!("ClientGroup.getObject({i}).{bad}"));
            self.vms[i + 1].eval_text(&format!("ServerConnection.{bad}"));
        }
    }
    /// Everyone presses a key for a moment.
    fn press(&mut self, device: &str, key: &str) {
        for down in [1., 0.] {
            for vm in &mut self.vms[1..] {
                vm.input(device, key, down);
            }
            self.wait(200);
        }
    }
    /// Load the mission and spawn.
    pub fn play(&mut self) {
        for i in 1..self.vms.len() {
            self.until(60, i, "Canvas.getContent().getName() $= PlayGui");
        }
        self.press("mouse", "button0");
        self.until(60, 0, "$MatchStarted");
        // Whoever loads first gets the first team. Here everyone has a fixed one.
        for i in 0..self.vms.len() - 1 {
            self.server(&format!(
                "$one = ClientGroup.getObject({i});
                 if ($one.team != {i} + 1) Game.clientChangeTeam($one, {i} + 1, 0);"
            ));
        }
        self.wait(500);
    }
    /// How far a player's program was from the server's answers, sorted.
    fn corrections(&self, vm: usize) -> Vec<f32> {
        let mut off = self.vms[vm].mirror_report().unwrap().off.clone();
        off.sort_by(f32::total_cmp);
        off
    }
    fn shields_and_beacons_arrive(&mut self) {
        let made = self.server(
            "$b = new BeaconObject() { dataBlock = DeployedBeacon; };
             $b.setTransform(pl(0).getTransform()); $b.setBeaconType(friend);
             return pl(0).getId() SPC $b.getId();",
        );
        let [hit, beacon] = [0, 1].map(|i| {
            let id = made.split(' ').nth(i).unwrap();
            id.parse::<u32>().unwrap()
        });
        self.wait(500);
        let shields = |party: &mut Self| {
            (1..party.vms.len())
                .map(|who| {
                    let copy = party.copy(who, hit);
                    party.vms[who].host.shape(copy).shield.hits
                })
                .collect::<Vec<_>>()
        };
        let before = shields(self);
        self.server("pl(0).playShieldEffect(\"0 0 1\");");
        self.wait(500);
        let after = shields(self);
        assert!(
            after.iter().zip(&before).all(|(a, b)| *a == b + 1),
            "{before:?} {after:?}"
        );
        for who in 1..self.vms.len() {
            let copy = self.copy(who, beacon);
            let kind = self.vms[who].eval_text(&format!("return {copy}.getBeaconType();"));
            assert_eq!(&*kind, "friend");
        }
        self.server("$b.delete();");

        // A station glows, and a base loses its power.
        let glow = self.server(
            "$fx = new StationFXPersonal() { dataBlock = PersonalInvFX;
                 stationObject = pl(0).getId(); };
             return $fx.getId();",
        );
        for building in self.vms[0].host.placed_of("InteriorInstance") {
            self.server(&format!("{building}.setAlarmMode(\"On\");"));
        }
        self.wait(500);
        for who in 1..self.vms.len() {
            let [glow, station] = [glow.parse().unwrap(), hit].map(|id| self.copy(who, id));
            let host = &self.vms[who].host;
            assert_eq!(host.numbered(glow, "stationObject"), Some(station));
            assert!(!host.alarms.is_empty());
        }
        self.wait(3000);
        assert_eq!(self.server("return isObject($fx);"), "0");
    }
    /// What an object of the server is in the program of a player.
    fn copy(&self, who: usize, id: u32) -> u32 {
        let guest = self.vms[0].host.net.guests.values().nth(who - 1).unwrap();
        let number = guest.seen.number(id).expect("seen");
        self.vms[who].ghost(number).expect("a copy")
    }
    pub fn server(&mut self, code: &str) -> String {
        self.vms[0].eval_text(code).to_string()
    }
    /// Every program shows the same score, flags and places.
    fn agree(&mut self) {
        let (server, players) = self.vms.split_first_mut().unwrap();
        let score = server.eval_text("return $TeamScore[1] SPC $TeamScore[2];");
        let flags = server.eval_text(
            "function where(%team) {
                %flag = $TeamFlag[%team];
                if (%flag.isHome) return \"<At Base>\";
                if (%flag.carrier) return %flag.carrier.client.nameBase;
                return \"<In the Field>\";
             }
             return where(1) SPC where(2);",
        );
        assert_eq!(server.host.net.guests.len(), players.len());
        for vm in players {
            let report = vm.mirror_report().unwrap();
            assert_eq!((report.unread, &report.fault), (0, &None));
            let shown = "return objectiveHud.teamScore[1].getValue()
                SPC objectiveHud.teamScore[2].getValue();";
            assert_eq!(vm.eval_text(shown), score);
            let shown = "return objectiveHud.flagLocation[1].getValue()
                SPC objectiveHud.flagLocation[2].getValue();";
            assert_eq!(vm.eval_text(shown), flags);
        }
        // Corrections are spread over a few ticks.
        let mut off = self.misplaced();
        for _ in 0..8 {
            if off.is_empty() {
                return;
            }
            self.wait(boot::TICK);
            let now = self.misplaced();
            off.retain(|who, _| now.contains_key(who));
        }
        assert_eq!(off, HashMap::new());
    }
    /// Objects that a player sees elsewhere than the server, by player and
    /// number. A player's own program is a move ahead, and shots are a tick
    /// ahead.
    fn misplaced(&self) -> HashMap<(usize, u32), String> {
        let (server, players) = self.vms.split_first().unwrap();
        let step = boot::TICK as f32 / 1000.;
        let mut found = HashMap::new();
        for (who, (guest, vm)) in server.host.net.guests.values().zip(players).enumerate() {
            for &id in &server.host.space.placed {
                // The place of these means nothing, and isn't sent.
                if ["Sky", "Sun"].contains(&&*server.host.class(id).name) {
                    continue;
                }
                // A new player's first camera stays behind. Nobody looks
                // through it, and only some networks deliver its last place.
                if server.host.is_a(id, "Camera") && server.host.controller(id).is_none() {
                    continue;
                }
                let Some(copy) = guest.seen.number(id).and_then(|n| vm.ghost(n)) else {
                    continue;
                };
                let (real, shown) = (server.host.position(id), vm.host.position(copy));
                let length = |v: [f32; 3]| v.iter().map(|n| n * n).sum::<f32>().sqrt();
                let off = length(std::array::from_fn(|i| real[i] - shown[i]));
                let shot = server.host.is_a(id, "Projectile");
                if shot && !(flies(server, id) && flies(vm, copy) && has_source(vm, copy)) {
                    continue;
                }
                let speed = match shot {
                    true => length(server.host.shot_velocity(id)),
                    false => server
                        .host
                        .shapes
                        .get(&id)
                        .map_or(0., |s| s.body.velocity.length()),
                };
                if off > speed * step * 1.1 + 0.05 {
                    let class = &server.host.class(id).name;
                    found.insert((who, id), format!("{class} {off} {speed} {real:?}"));
                }
            }
        }
        found
    }
    fn shots(&self) -> Vec<usize> {
        let shots = |vm: &Vm<Sim>| {
            let ids = vm.host.shots.keys();
            ids.filter(|id| vm.host.get(**id).is_some()).count()
        };
        self.vms.iter().map(shots).collect()
    }
}

/// Each program notices the end of a shot by itself.
fn flies(vm: &Vm<Sim>, id: u32) -> bool {
    vm.host.shots.get(&id).is_some_and(|shot| shot.is_flying())
}
/// The original only says how much speed a shot has from its shooter if the
/// player knows the shooter.
fn has_source(vm: &Vm<Sim>, id: u32) -> bool {
    vm.host.reference(id, "sourceObject").is_some()
}

/// The stock scripts decide everything. Only the places of the players are
/// set by hand, to save the long way.
#[test]
#[ignore = "requires the local installer"]
fn two_players_and_a_server_agree() {
    let mut party = Party::start("ctf", "Katabatic", &["One", "Two"]);
    party.play();
    party.agree();
    assert_eq!(party.server("return pl(0).team SPC pl(1).team;"), "1 2");

    for vm in &mut party.vms[1..] {
        vm.input("keyboard", "w", 1.);
    }
    for _ in 0..8 {
        party.wait(300);
        party.agree();
    }
    for vm in &mut party.vms[1..] {
        vm.input("keyboard", "w", 0.);
    }
    for vm in &party.vms[1..] {
        // Both compute the same moves, so corrections change nothing.
        let off = &vm.mirror_report().unwrap().off;
        assert!(
            off.len() > 30 && off.iter().all(|off| *off < 0.001),
            "{off:?}"
        );
    }

    party.server("pl(0).setTransform($TeamFlag[2].getPosition());");
    party.wait(1000);
    party.agree();
    assert_eq!(party.server("return $TeamFlag[2].carrier == pl(0);"), "1");
    party.server("pl(0).setTransform($TeamFlag[1].getPosition());");
    party.wait(1000);
    party.agree();
    assert_eq!(party.server("return $TeamScore[1];"), "101");

    party.server(
        "pl(1).setTransform(vectorAdd(pl(0).getPosition(), \"0 8 1\") SPC \"0 0 1 3.14159\");",
    );
    party.wait(500);
    party.shields_and_beacons_arrive();
    party.vms[2].input("mouse", "button0", 1.);
    let mut most = 0;
    for _ in 0..20 {
        party.wait(100);
        let shots = party.shots();
        assert!(shots.iter().all(|n| *n == shots[0]), "{shots:?}");
        most = most.max(shots[0]);
    }
    assert!(most > 0);
    party.vms[2].input("mouse", "button0", 0.);
    party.agree();

    party.vms[1].eval_text("Disconnect();");
    party.wait(1000);
    assert_eq!(party.server("return ClientGroup.getCount();"), "1");
    assert_eq!(
        &*party.vms[2].eval_text("return PlayerListGroup.getCount();"),
        "1"
    );
    let menu = "return Canvas.getContent().getName() SPC isObject(ServerConnection);";
    assert_eq!(&*party.vms[1].eval_text(menu), "LaunchGui 0");
    // There is nothing left of the server, so the player can join again.
    assert!(party.vms[1].mirrored_objects().is_empty());
}

/// Bots use most of what there is: weapons, packs, stations and turrets.
#[test]
#[ignore = "requires the local installer"]
fn a_busy_match_and_the_next_mission_reach_a_player() {
    let mut party = Party::start("busy", "Katabatic", &["One"]);
    party.play();
    party.server("aiConnectMultiple(8, 0.7, 0.9, -1); AISystemEnabled(true);");
    for _ in 0..60 {
        party.wait(1000);
        party.agree();
    }
    let known = |party: &Party| {
        let classes = party.vms[1].mirrored_objects();
        classes.into_values().map(String::from).collect::<Vec<_>>()
    };
    assert!(known(&party).iter().any(|class| class == "Player"));
    // Ends as when time runs out. The debriefing stays until the next match.
    party.server("Game.gameOver(); loadMission(\"DeathBirdsFly\", \"CTF\", false);");
    party.wait(1000);
    assert_eq!(
        &*party.vms[1].eval_text("return Canvas.getContent().getName();"),
        "DebriefGui"
    );
    party.play();
    party.agree();
    let trees = known(&party)
        .iter()
        .filter(|class| *class == "TSStatic")
        .count();
    let real = party.vms[0].host.sent_objects();
    let real = real
        .iter()
        .filter(|id| party.vms[0].host.is_a(**id, "TSStatic"));
    assert_eq!(trees, real.count());
}

/// The network of `worsen` changes nothing about the match.
#[test]
#[ignore = "requires the local installer"]
fn a_match_over_a_bad_network() {
    let mut party = Party::start("bad", "Katabatic", &["One", "Two"]);
    party.worsen();
    party.play();
    party.wait(3000);
    party.agree();
    for key in [("keyboard", "w", 2000), ("mouse", "button1", 1500)] {
        for vm in &mut party.vms[1..] {
            vm.input(key.0, key.1, 1.);
        }
        party.wait(key.2);
    }
    for vm in &mut party.vms[1..] {
        vm.input("mouse", "button1", 0.);
        vm.input("keyboard", "w", 0.);
    }
    party.wait(3000);
    party.agree();
    for i in 1..3 {
        // They walk and jet at once, and never have to be put right.
        let off = party.corrections(i);
        assert!(off.len() > 100 && off[off.len() - 1] < 0.001, "{off:?}");
    }
    for (flag, score) in [(2, "1"), (1, "101")] {
        party.server(&format!(
            "pl(0).setTransform($TeamFlag[{flag}].getPosition());"
        ));
        party.wait(3000);
        party.agree();
        assert_eq!(party.server("return $TeamScore[1];"), score);
    }
    let [trip, lost] = crate::matrix::numbers(&party.server(
        "return ClientGroup.getObject(0).getPing() SPC ClientGroup.getObject(0).getPacketLoss();",
    ));
    assert!((300. ..420.).contains(&trip) && lost < 30., "{trip} {lost}");
    party.vms[1].eval_text("Disconnect();");
    party.wait(2000);
    assert_eq!(party.server("return ClientGroup.getCount();"), "1");
}

/// Pilots steer by what their own program computes, long before the server
/// answers.
#[test]
#[ignore = "requires the local installer"]
fn pilots_steer_without_delay() {
    let mut party = Party::start("pilot", "Katabatic", &["One"]);
    party.worsen();
    party.play();
    party.server(vehicles::FIELD);
    for (kind, up) in [
        ("ScoutFlyer", 5),
        ("BomberFlyer", 11),
        ("HAPCFlyer", 11),
        ("ScoutVehicle", 5),
        ("AssaultVehicle", 5),
        ("MobileBaseVehicle", 5),
    ] {
        party.server(&format!("$me = pl(0); make({kind}, {up});"));
        party.wait(5000);
        party.server("$from = $car.getPosition(); board(0);");
        assert_eq!(
            party.server("return $me.getObjectMount() == $car;"),
            "1",
            "{kind}"
        );
        party.wait(1500);
        party.vms[1]
            .host
            .mirror
            .as_mut()
            .unwrap()
            .report
            .off
            .clear();
        party.vms[1].input("keyboard", "e", 1.);
        party.wait(2000);
        party.vms[1].eval_text("$mvYaw = 2.5;");
        party.wait(700);
        party.vms[1].eval_text("$mvYaw = 0;");
        party.vms[1].input("mouse", "button1", 1.);
        party.wait(1500);
        party.vms[1].input("mouse", "button1", 0.);
        party.vms[1].input("keyboard", "e", 0.);
        party.wait(1500);
        assert_eq!(
            party.server("return vectorDist($from, $car.getPosition()) > 15;"),
            "1"
        );
        let off = party.corrections(1);
        assert!(off.len() > 60 && off[off.len() - 1] < 0.1, "{kind} {off:?}");
        party.server("$me.getDatablock().doDismount($me, true);");
        party.wait(4500);
    }
}

/// Find a server with the original menu, look at it and join it.
#[test]
#[ignore = "requires the local installer"]
fn a_server_in_the_local_network_is_found() {
    let user = folder("found-server");
    let mut server = serve(&user, "Katabatic", "CTF", &[]);
    server.eval_text("$Host::GameName = \"Made Up\"; $ServerName = \"Made Up\"; setNetPort(0);");
    let port = server.host.net.address().unwrap().port();
    let player = folder("found-player");
    let vm = client(&player, "Seeker");
    let mut party = Party {
        vms: vec![server, vm],
        users: vec![user, player],
    };
    let ask = |party: &mut Party, code: &str| party.vms[1].eval_text(code).to_string();
    ask(
        &mut party,
        &format!("$JoinGamePort = {port}; QueryServers(\"LanServers\");"),
    );
    party.until(5, 1, "GMJ_StatusText.getValue() $= \"One server found.\"");
    assert_eq!(
        ask(
            &mut party,
            "return GMJ_Browser.rowCount() SPC isServerQueryActive();"
        ),
        "1 0"
    );
    ask(
        &mut party,
        "GMJ_Browser.setSelectedRow(0); Canvas.pushDialog(ServerInfoDlg);",
    );
    assert_eq!(
        ask(&mut party, "return $JoinGameAddress;"),
        format!("IP:127.0.0.1:{port}")
    );
    let info = ask(&mut party, "return GMJ_Browser.getServerInfoString();");
    assert_eq!(
        info.lines().take(6).collect::<Vec<_>>(),
        [
            "Made Up",
            &format!("127.0.0.1:{port}"),
            "base",
            "High Frame Rate; Dedicated; Team Damage Off",
            "Capture the Flag",
            "Katabatic",
        ]
    );
    let shown = ask(&mut party, "return SI_ContentWindow.getText();");
    assert!(
        shown.contains("TEAMS") && shown.contains("Starwolf"),
        "{shown}"
    );
    super::scene::picture(&mut party.vms[1], "server-info");
    windows_move_and_close(&mut party.vms[1]);
    super::scene::picture(&mut party.vms[1], "server-list");
    // A server that is gone times out, and stays below the others.
    let gone = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let gone = gone.local_addr().unwrap();
    ask(
        &mut party,
        &format!(
            "pushServerAddress(\"IP:{gone}\"); GMJ_Browser.selectRowByAddress(\"IP:{gone}\");"
        ),
    );
    party.until(8, 1, "!isServerQueryActive()");
    assert_eq!(
        ask(
            &mut party,
            "return GMJ_Browser.getServerStatus() SPC GMJ_Browser.getSelectedRow();"
        ),
        "timedOut 1"
    );
    // Nothing leaves the local network.
    ask(&mut party, "pushServerAddress(\"IP:192.0.2.1:28000\");");
    assert_eq!(ask(&mut party, "return isServerQueryActive();"), "0");
    assert_eq!(
        ask(&mut party, "return connect(\"IP:192.0.2.1:28000\");"),
        "0"
    );
    ask(
        &mut party,
        "GMJ_Browser.setSelectedRow(0); JoinSelectedGame();",
    );
    party.until(60, 1, "Canvas.getContent().getName() $= PlayGui");
    assert_eq!(party.server("return ClientGroup.getCount();"), "1");
    // A solo mission isn't for others, and a full search says so.
    party.vms[0].set_global("HostGameType", "SinglePlayer");
    ask(&mut party, &format!("queryLanServers({port});"));
    party.until(5, 1, "GMJ_StatusText.getValue() $= \"No servers found.\"");
}

/// The host plays too, and others find the game.
#[test]
#[ignore = "requires the local installer"]
fn a_player_hosts_from_the_menu() {
    let users = [folder("hosting-host"), folder("hosting-guest")];
    let vms = [client(&users[0], "Host"), client(&users[1], "Guest")];
    let mut party = Party {
        vms: vms.into(),
        users: users.into(),
    };
    party.server(
        "$Host::Port = 0; $Host::GameName = \"Made Up\"; $Host::BotsEnabled = 0;
         $Host::TimeLimit = 5; LaunchGame(\"HOST\"); GMH_MissionType.setSelected(CTF);",
    );
    party.wait(500);
    party.server("GM_TabView.setSelectedByIndex(1); GM_HostPane.onActivate();");
    party.server("StartHostedGame();");
    party.until(60, 0, "Canvas.getContent().getName() $= PlayGui");
    let port = party.vms[0].host.net.address().unwrap().port();
    party.vms[1].eval_text(&format!(
        "$JoinGamePort = {port}; QueryServers(\"LanServers\");"
    ));
    party.until(5, 1, "GMJ_StatusText.getValue() $= \"One server found.\"");
    party.vms[1].eval_text("GMJ_Browser.setSelectedRow(0); JoinSelectedGame();");
    party.until(60, 1, "Canvas.getContent().getName() $= PlayGui");
    assert_eq!(party.server("return ClientGroup.getCount();"), "2");
    for _ in 0..2 {
        for vm in &mut party.vms {
            vm.input("mouse", "button0", 1.);
        }
        party.wait(200);
        for vm in &mut party.vms {
            vm.input("mouse", "button0", 0.);
        }
        party.wait(200);
    }
    party.until(60, 0, "$MatchStarted");
    party.wait(3000);
    // The guest knows itself, but nothing about an enemy far away. What it
    // knows is where the host has it.
    let [host, guest] = [0, 1].map(|i| {
        let host = &party.vms[i].host;
        let players = host.placed_of("Player").into_iter();
        players.map(|id| host.position(id)).collect::<Vec<_>>()
    });
    assert_eq!((host.len(), guest.is_empty()), (2, false));
    let near = |a: &[f32; 3], b: &[f32; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 0.1);
    for place in &guest {
        assert!(
            host.iter().any(|other| near(place, other)),
            "{host:?} {guest:?}"
        );
    }
    // The game ends for everyone when the host leaves.
    party.server("disconnect();");
    party.until(5, 1, "!isObject(ServerConnection)");
}

impl Party {
    /// The same network in both directions, for everyone.
    fn spoil(&mut self, bad: Bad) {
        for guest in self.vms[0].host.net.guests.values_mut() {
            guest.peer.bad = bad;
        }
        for vm in &mut self.vms[1..] {
            let server = vm.host.find("ServerConnection").unwrap();
            vm.set_bad(server, bad);
        }
    }
    /// What the server thinks a player knows is what the player has.
    fn know_the_same(&self) {
        let (server, players) = self.vms.split_first().unwrap();
        for (guest, vm) in server.host.net.guests.values().zip(players) {
            let mut told = std::collections::BTreeMap::new();
            for id in server.host.sent_objects() {
                let Some(number) = guest.seen.number(id) else {
                    continue;
                };
                assert_eq!(guest.seen.known(number), Some(id));
                told.insert(number, &*server.host.class(id).name);
            }
            // Shots end by themselves, on each side.
            let lasting =
                |id: Option<u32>, vm: &Vm<Sim>| id.is_none_or(|id| !vm.host.is_a(id, "Projectile"));
            told.retain(|number, _| lasting(guest.seen.known(*number), server));
            let mut has = vm.mirrored_objects();
            has.retain(|number, _| lasting(vm.ghost(*number), vm));
            assert_eq!(told, has);
            assert!(told.len() > 20);
        }
    }
    fn calm_down(&mut self) {
        self.wait(6000);
        self.agree();
        self.know_the_same();
    }
}

/// Lost, late, doubled and overtaking packets, while objects come and go, the
/// mission changes, and a player leaves and joins again.
fn survive(name: &str, bad: Bad) {
    let mut party = Party::start(name, "Katabatic", &["One", "Two"]);
    let port = party.vms[0].host.net.address().unwrap().port();
    party.spoil(bad);
    party.play();
    party.calm_down();
    party.vms[1].input("keyboard", "f3", 1.);
    party.vms[1].input("keyboard", "f3", 0.);
    // Far away and back, so that objects are deleted and made again.
    party.server("$home = pl(0).getTransform();");
    for i in 0..12 {
        party.server(&format!(
            "if (isObject($b)) $b.delete();
             $b = new BeaconObject() {{ dataBlock = DeployedBeacon; }};
             $b.setTransform($home); $b.setBeaconType(friend);
             pl(0).setTransform({i} % 2 ? $home : \"9000 9000 300\");"
        ));
        party.wait(100 + 130 * (i % 4));
    }
    party.server("pl(0).setTransform($home); pl(0).setVelocity(\"0 0 0\");");
    party.vms[1].input("keyboard", "e", 1.);
    party.wait(2000);
    party.vms[1].input("keyboard", "e", 0.);
    party.calm_down();
    party.vms[1].input("keyboard", "f4", 1.);
    party.vms[1].input("keyboard", "f4", 0.);
    party.wait(200);
    let file = party.users[1].0.join("user/base/recordings/demo000.rec");
    let recording = Recording::open(&file).unwrap();
    assert!(!recording.cut && recording.length_ms > 5000);

    // Much is still on its way when the numbers begin again.
    party.server("Game.gameOver(); loadMission(\"DeathBirdsFly\", \"CTF\", false);");
    party.wait(4000);
    party.play();
    party.calm_down();
    // The other one stays, or the server's scripts would start all over.
    party.vms[2].eval_text("Disconnect();");
    party.wait(300);
    party.vms[2].eval_text(&format!("JoinGame(\"IP:127.0.0.1:{port}\");"));
    party.until(20, 0, "ClientGroup.getCount() == 2");
    party.wait(1000);
    party.spoil(bad);
    party.play();
    party.calm_down();
}

#[test]
#[ignore = "requires the local installer"]
fn a_match_survives_every_network() {
    // Loss, milliseconds each way, how much more at most, and the part of the
    // packets that come twice and that others overtake.
    let networks = [
        (0.01, 15, 10, 0.01),
        (0.05, 40, 30, 0.05),
        (0.1, 75, 60, 0.1),
        (0.2, 125, 100, 0.1),
    ];
    std::thread::scope(|scope| {
        for (loss, delay, jitter, twice) in networks {
            let bad = Bad {
                loss,
                delay,
                jitter,
                slow: twice,
                twice,
            };
            scope.spawn(move || survive(&format!("net{delay}"), bad));
        }
    });
}

/// A script that a message of the server calls can still change the connection.
#[test]
#[ignore = "requires the local installer"]
fn scripts_can_answer_from_within_a_message() {
    let mut party = Party::start("answer", "Katabatic", &["One"]);
    party.play();
    party.vms[1]
        .eval_text("function clientCmdSlow() { ServerConnection.setSimulatedNetParams(0, 300); }");
    party.server("commandToClient(ClientGroup.getObject(0), 'Slow');");
    party.wait(6000);
    let ping = party.vms[1].eval_text("return ServerConnection.getPing();");
    assert!(to_int(&ping) as i32 > 250, "{ping}");
}

#[test]
#[ignore = "requires the local installer"]
fn scripts_know_the_line_within_a_message() {
    let mut party = Party::start("line", "Katabatic", &["One"]);
    party.play();
    party.spoil(Bad {
        loss: 0.2,
        delay: 60,
        ..Bad::default()
    });
    party.wait(6000);
    let look = "ServerConnection.getAddress() TAB ServerConnection.getPing()
        TAB ServerConnection.getPacketLoss()";
    party.vms[1].eval_text(&format!(
        "function clientCmdProbe() {{ $inside = {look}; }}"
    ));
    party.server("commandToClient(ClientGroup.getObject(0), 'Probe');");
    party.until(5, 1, "$inside !$= \"\"");
    let read = |text: &str| {
        let words: Vec<_> = text.split('\t').map(String::from).collect();
        let [address, ping, loss] = words.try_into().unwrap();
        (address, to_int(&ping) as i32, to_int(&loss) as i32)
    };
    let inside = read(&party.vms[1].global("inside"));
    let outside = read(&party.vms[1].eval_text(&format!("return {look};")));
    assert!(inside.0.starts_with("IP:127.0.0.1:"), "{inside:?}");
    assert_eq!(inside.0, outside.0);
    assert!(inside.1 > 120 && inside.2 > 0, "{inside:?}");
    assert!((inside.1 - outside.1).abs() < 60, "{inside:?} {outside:?}");
    party.vms[1].eval_text("Disconnect();");
    party.wait(200);
    assert!(party.vms[1].host.line.is_none());
}

/// Whatever ends an attempt to join, the next one starts afresh.
#[test]
#[ignore = "requires the local installer"]
fn a_failed_attempt_leaves_nothing_to_the_next() {
    let mut party = Party::start("attempts", "Katabatic", &["One"]);
    let port = party.vms[0].host.net.address().unwrap().port();
    let user = folder("attempts-Two");
    party.vms.push(client(&user, "Two"));
    party.users.push(user);
    let slow = "ServerConnection.setSimulatedNetParams(0, 350);";
    let join = format!("JoinGame(\"IP:127.0.0.1:{port}\");");
    party.server("$Host::Password = \"secret\";");
    // The server refuses it.
    party.vms[2].eval_text(&format!("{join} {slow}"));
    assert_eq!(party.vms[2].host.outbox.len(), 1);
    party.until(5, 2, "!isObject(ServerConnection)");
    // A script gives up.
    party.vms[2].eval_text(&format!("{join} {slow} ServerConnection.delete();"));
    party.server("$Host::Password = \"\";");
    party.vms[2].eval_text(&join);
    party.until(10, 0, "ClientGroup.getCount() == 2");
    party.wait(6000);
    let ping = party.vms[2].eval_text("return ServerConnection.getPing();");
    assert!((1..200).contains(&(to_int(&ping) as i32)), "{ping}");
}

/// Whenever the player changes their mind, nobody stands on the server for it.
#[test]
#[ignore = "requires the local installer"]
fn a_cancelled_attempt_is_over() {
    let mut party = Party::start("cancelled", "Katabatic", &["One"]);
    let port = party.vms[0].host.net.address().unwrap().port();
    let user = folder("cancelled-Two");
    party.vms.push(client(&user, "Two"));
    party.users.push(user);
    for ticks in 0..6 {
        party.vms[2].eval_text(&format!("JoinGame(\"IP:127.0.0.1:{port}\");"));
        party.wait(ticks * boot::TICK);
        // As the window's button does, and as closing the game does.
        if ticks % 2 == 0 {
            party.vms[2].eval_text("Disconnect();");
        } else {
            party.vms[2].hang_up();
        }
        assert!(party.vms[2].host.joining.is_none());
        party.wait(1000);
        let count = party.server("return ClientGroup.getCount();");
        assert_eq!(count, "1", "after {ticks} ticks");
        assert!(!party.vms[2].host.mirrored);
    }
}

/// The code of the original gave these numbers for the same files, in an
/// emulator.
#[test]
#[ignore = "requires the local installer"]
fn sums_over_files_are_like_the_original() {
    let user = folder("sums");
    let mut vm = serve(&user, "Katabatic", "CTF", &[]);
    let datablocks = vm.host.numbered_datablocks().into_iter();
    let datablocks: Vec<_> = datablocks.map(|(_, id)| id).collect();
    for (textures, crc, size) in [
        (false, 905_735_317, 10_993_008),
        (true, 685_550_457, 69_431_631),
    ] {
        let sum = vm.shapes_sum(84_875_350, textures, &datablocks);
        assert_eq!((sum.crc, sum.size), (crc, size));
    }
}
/// Recorded servers sent this number for their mission.
#[test]
fn mission_files_have_the_sum_of_the_original() {
    let Some(folder) = std::env::var_os("TRIBES_RECORDINGS") else {
        return println!("skipped: TRIBES_RECORDINGS isn't set");
    };
    let mut files = Vfs::open(&installed(), Path::new("none")).unwrap();
    let mut count = 0;
    for file in std::fs::read_dir(folder).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_none_or(|end| end != "rec") {
            continue;
        }
        let recording = Recording::open(&path).unwrap();
        let wheels = recording::wheels(files.clone());
        let (_, start) = recording.start(wheels).unwrap();
        let mission = format!("missions/{}.mis", start.text("mission").unwrap());
        // Others are in map packs.
        let Some(mission) = files.find_first(&mission) else {
            continue;
        };
        let sum = crate::archive::sum(&files.read(&mission).unwrap());
        assert_eq!(start.get("missionCRC"), Some(&wire::Value::Word(sum)));
        count += 1;
    }
    assert!(count > 0);
}
/// Let someone join who has another version of a shape. Returns what the
/// player's program says when that is over, and whether loading went on.
fn join_with_another(shape: &str) -> (String, bool) {
    let mut party = Party::start("files", "Katabatic", &[]);
    let port = party.vms[0].host.net.address().unwrap().port();
    let mut bytes = party.vms[0].files.read(shape).unwrap();
    // Nobody reads this far, except for the sum.
    bytes.push(0);
    let user = folder("files-other");
    let file = user.0.join("user/base").join(shape);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, bytes).unwrap();
    let mut player = client(&user, "One");
    player.eval_text(
        "package heard { function MessageBoxOK(%title, %text) { $told = %text; } };
         activatePackage(heard);",
    );
    player.eval_text(&format!("JoinGame(\"IP:127.0.0.1:{port}\");"));
    party.vms.push(player);
    party.users.push(user);
    let mut played = false;
    for _ in 0..130 {
        party.wait(1000);
        played |= is_true(
            &mut party.vms[1],
            "Canvas.getContent().getName() $= PlayGui",
        );
        if is_true(&mut party.vms[1], "$told !$= \"\"") {
            break;
        }
    }
    assert_eq!(party.server("return ClientGroup.getCount();"), "0");
    (party.vms[1].eval_text("return $told;").to_string(), played)
}
#[test]
#[ignore = "requires the local installer"]
fn players_with_other_files_have_to_go() {
    // The server gives the sum of this one, so the player's program knows.
    let (told, played) = join_with_another("shapes/light_male.dts");
    let why = "Shape \"light_male.dts\" does not match version on server.";
    assert_eq!((&*told, played), (why, false));
    // Only the server notices this one. It tells nobody why.
    let (told, played) = join_with_another("shapes/heavy_male_dead.dts");
    assert_eq!(
        (&*told, played),
        ("Your connection to the server was lost.", true)
    );
}

/// A server and a player who is about to join it.
fn pair() -> Party {
    let mut party = Party::start("garbled", "Katabatic", &[]);
    let port = party.vms[0].host.net.address().unwrap().port();
    let user = folder("garbled-player");
    let mut player = client(&user, "One");
    player.eval_text(&format!("JoinGame(\"IP:127.0.0.1:{port}\");"));
    party.vms.push(player);
    party.users.push(user);
    party
}
/// Two programs in which one gets damaged packets, or well-formed ones with
/// extreme values.
struct Attack {
    party: Party,
    /// Which of them is attacked.
    whose: usize,
    lies: Option<(u32, u32)>,
}
impl Attack {
    fn new(seed: u32) -> Self {
        let party = pair();
        let mut attack = Self {
            party,
            whose: usize::from(seed % 8 > 1),
            lies: None,
        };
        // Some begin while the mission arrives, others in the running game.
        attack.wait(300 * (seed / 2 % 16));
        if seed.is_multiple_of(2) {
            attack.party.vms[attack.whose].host.net.noise = Some(seed + 1);
        } else {
            let rate = [20, 100, 500][(seed / 8 % 3) as usize];
            attack.lies = Some((seed + 1, rate));
        }
        attack
    }
    fn wait(&mut self, milliseconds: u32) {
        use wire::lies::DICE;
        for _ in 0..milliseconds / boot::TICK {
            for (i, vm) in self.party.vms.iter_mut().enumerate() {
                DICE.set(self.lies.filter(|_| i != self.whose));
                vm.tick();
                self.lies = DICE.take().or(self.lies);
            }
        }
    }
}
/// `ATTACKS=1000:500` runs 500 others, from number 1000 on.
#[test]
#[ignore = "requires the local installer"]
fn nothing_that_arrives_stops_the_game() {
    const SIZE: [f32; 2] = [320., 200.];
    let chosen = std::env::var("ATTACKS").unwrap_or("0:32".into());
    let (from, count) = chosen.split_once(':').unwrap();
    let from: u32 = from.parse().unwrap();
    let until = from + count.parse::<u32>().unwrap();
    let next = std::sync::atomic::AtomicU32::new(from);
    let attack = |seed| {
        let mut scene = crate::sim::scene::Scene::default();
        let mut attack = Attack::new(seed);
        for i in 0..160 {
            if i % 4 == 0 {
                attack.party.press("mouse", "button0");
            }
            let start = std::time::Instant::now();
            attack.wait(64);
            scene.draw(&mut attack.party.vms[1], 0.5, SIZE, 0.064);
            if i % 8 == 0 {
                let [width, height] = SIZE.map(|n| n as u32);
                tribes_mac::picture(&mut scene.feed, width, height).unwrap();
            }
            assert!(start.elapsed().as_secs() < 5, "attack {seed} takes long");
        }
        let told = wire::lies::TOLD.take();
        assert!(told > 0 || attack.lies.is_none_or(|(_, rate)| rate > 20));
        for vm in &mut attack.party.vms {
            assert_eq!(&*vm.eval_text("return $broken;"), "");
        }
        if attack.whose == 1 && attack.lies.is_none() {
            let report = attack.party.vms[1].mirror_report();
            assert!(report.is_none_or(|report| report.unread > 0));
        }
    };
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| loop {
                let seed = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if seed >= until {
                    return;
                }
                attack(seed);
            });
        }
    });
}
/// A server that sends new texts and questions without end.
#[test]
#[ignore = "requires the local installer"]
fn a_server_that_sends_too_much_is_left() {
    let mut party = pair();
    party.until(60, 1, "Canvas.getContent().getName() $= PlayGui");
    let player = &mut party.vms[1];
    assert!(player.is_flooded(0).is_none());
    assert!(player.is_flooded(10_000).is_some());
    player.eval_text("for ($i = 0; $i < 400000; $i++) $many[$i] = 1;");
    party.wait(200);
    let player = &mut party.vms[1];
    assert!(player.mirror_report().is_none());
    let shown = player.eval_text("return MBOKText.getText();");
    assert!(shown.contains("more than any game needs"), "{shown}");
}
fn press_button(vm: &mut Vm<Sim>, name: &str) {
    let id = vm.host.find(name).expect("a button");
    click(vm, id, None);
}
/// The original pastes the number of a player into the code of a button.
#[test]
#[ignore = "requires the local installer"]
fn texts_of_a_server_never_run() {
    let mut party = pair();
    party.until(60, 1, "Canvas.getContent().getName() $= PlayGui");
    let mut kick = |number: &str| {
        party.server(&format!(
            "messageAll('MsgClientJoin', \"\", 'Eve', \"{number}\", 60, false, false, false, false, 7);"
        ));
        party.wait(1000);
        let vm = &mut party.vms[1];
        vm.eval_text(&format!(
            "function lobbyPlayerVote(%a, %b, %c) {{ $voted = %c; }}
             function setBroken(%on) {{ $broken = %on; }}
             $broken = \"\"; $voted = \"\";
             LobbyPlayerPopup.player = $PlayerList[\"{number}\"];
             LobbyPlayerPopup.onSelect(3, \"\");"
        ));
        press_button(vm, "MBYesNoButtonYes");
        vm.eval_text("return $broken @ \"|\" @ $voted @ \"|\" @ MBYesNoButtonYes.command;")
    };
    assert!(kick("4321").starts_with("|4321|"));
    let result = kick("setBroken(1)");
    assert!(result.starts_with("||"), "{result}");
    assert!(result.contains("setBroken(1)"), "{result}");
}
#[test]
#[ignore = "requires the local installer"]
fn far_servers_need_a_yes() {
    let user = folder("far");
    let mut vm = client(&user, "One");
    // These addresses are reserved for examples. Nothing ticks after the yes,
    // so nothing is sent there.
    let far = "192.0.2.1:28000".parse().unwrap();
    let asked = "return MessageBoxYesNoDlg.isAwake();";
    vm.eval_text("pushServerAddress(\"IP:192.0.2.1:28000\");");
    boot::run(&mut vm, 500);
    assert!(!vm.host.net.may_talk(&far));
    vm.eval_text("JoinGame(\"IP:192.0.2.1:28000\");");
    assert!(vm.host.joining.is_none());
    assert!(truth(&vm.eval_text(asked)));
    press_button(&mut vm, "MBYesNoButtonNo");
    assert!(!truth(&vm.eval_text(asked)));
    assert!(!vm.host.net.may_talk(&far));

    vm.eval_text("JoinGame(\"IP:192.0.2.1:28000\");");
    press_button(&mut vm, "MBYesNoButtonYes");
    assert!(vm.host.joining.is_some());
    assert!(vm.host.net.may_talk(&far));
    assert!(!vm.host.net.may_talk(&"192.0.2.1:28001".parse().unwrap()));
    assert!(!vm.host.net.may_talk(&"192.0.2.2:28000".parse().unwrap()));

    let mut other = client(&user, "Two");
    for bad in ["0.0.0.0", "224.0.0.1", "255.255.255.255", "[::1]:28000"] {
        other.eval_text(&format!("connect(\"IP:{bad}\");"));
        assert!(!truth(&other.eval_text(asked)), "{bad}");
    }
}

/// With the mouse, as players do it. The game remembers an open window.
fn windows_move_and_close(vm: &mut Vm<Sim>) {
    let window = super::interface::number(vm, "SI_Window.getId()");
    let hold = |vm: &mut Vm<Sim>, from: [i32; 2], way: [i32; 2]| {
        let rect = vm.placed(window);
        let at = [0, 1].map(|i| rect.at[i] + from[i]);
        vm.point(at);
        assert!(vm.press(0, true));
        vm.point([at[0] + way[0], at[1] + way[1]]);
        vm.press(0, false);
    };
    let before = vm.placed(window);
    hold(vm, [60, 10], [90, 40]);
    let moved = vm.placed(window);
    assert_eq!(moved, before.moved([90, 40]));
    hold(vm, moved.size.map(|n| n - 5), [50, 30]);
    let grown = vm.placed(window);
    assert_eq!(grown.at, moved.at);
    assert_eq!(grown.size, [moved.size[0] + 50, moved.size[1] + 30]);
    // Not above the edge of the screen, and not smaller than its least size.
    hold(vm, [60, 10], [-2000, -2000]);
    assert_eq!(vm.placed(window).at, [0, 0]);
    hold(vm, [60, 10], [150, 110]);
    hold(vm, grown.size.map(|n| n - 5), [-2000, -2000]);
    assert_eq!(vm.placed(window).size, [200, 200]);
    let close = [vm.placed(window).size[0] - 16, 14];
    // A press that leaves the button doesn't count.
    hold(vm, close, [-60, 0]);
    let is_open = "return ServerInfoDlg.isAwake() SPC GMJ_Browser.infoWindowOpen;";
    assert_eq!(&*vm.eval_text(is_open), "1 1");
    super::scene::picture(vm, "server-info-small");
    hold(vm, close, [0, 0]);
    assert_eq!(&*vm.eval_text(is_open), "0 0");
    let again = "$pref::ServerBrowser::InfoWindowOpen = true; GM_JoinPane.onDeactivate();
        return $pref::ServerBrowser::InfoWindowOpen;";
    assert_eq!(&*vm.eval_text(again), "0");
    vm.eval_text("GM_JoinPane.onActivate();");
    assert_eq!(&*vm.eval_text(is_open), "0 0");
}
