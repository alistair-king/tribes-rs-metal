//! Recordings that we make, played again.
use super::{
    net::{client, Party},
    play::{host, press, wait_for_match},
    *,
};
use std::collections::BTreeMap;

/// What the player at a computer sees.
struct Moment {
    /// How long the recording is by now.
    time: u32,
    /// The place and speed of each object, by its number in messages.
    objects: BTreeMap<u32, (String, [f32; 3], f32)>,
    screen: String,
    own: Option<[f32; 3]>,
}
/// The player's own place, health, what is in its hands, and the HUD.
const SCREEN: &str = "
    function screen() {
        %text = objectiveHud.teamScore[1].getValue() SPC objectiveHud.teamScore[2].getValue()
            SPC objectiveHud.flagLocation[1].getValue()
            SPC objectiveHud.flagLocation[2].getValue();
        for (%i = 0; %i < PlayerListGroup.getCount(); %i++)
            %text = %text SPC PlayerListGroup.getObject(%i).name;
        %count = HudMessageVector.getNumLines();
        return %text NL HudMessageVector.getLineText(%count - 1);
    }";
impl Moment {
    fn new(vm: &mut Vm<Sim>) -> Self {
        let screen = vm.eval_text("return screen();").to_string();
        let sim = &mut vm.host;
        let tape = sim.recorder.as_ref().and_then(|r| r.tape.as_ref());
        let time = tape.map_or(0, |tape| tape.length());
        let mut objects = BTreeMap::new();
        for number in 0..1024 {
            let id = match &sim.recorder {
                Some(recorder) if recorder.guest.is_some() => {
                    let guest = recorder.guest.as_ref().unwrap();
                    guest.seen.known(number)
                }
                _ => sim.mirror.as_ref().and_then(|m| m.ghost(number)),
            };
            let Some(id) = id.filter(|id| sim.get(*id).is_some()) else {
                continue;
            };
            let speed = match sim.is_a(id, "Projectile") {
                true => f32::INFINITY,
                false => sim.shapes.get(&id).map_or(0., |s| s.body.velocity.length()),
            };
            let class = sim.class(id).name.to_string();
            objects.insert(number, (class, sim.position(id), speed));
        }
        let own = sim.own_connection().and_then(|id| sim.control(id));
        Self {
            time,
            objects,
            screen,
            own: own.map(|id| sim.position(id)),
        }
    }
    /// `ticks` is how much later one of them may know something. Gives the
    /// objects that are elsewhere, since corrections are spread over a few ticks.
    fn agree(&self, played: &Self, at: usize, ticks: f32) -> BTreeMap<u32, String> {
        assert_eq!(self.screen, played.screen, "at {at}");
        let far = |a: [f32; 3], b: [f32; 3]| {
            let square: f32 = (0..3).map(|i| (a[i] - b[i]).powi(2)).sum();
            square.sqrt()
        };
        let own = self.own.zip(played.own).map(|(a, b)| far(a, b));
        assert!(own.is_some_and(|off| off < 0.02), "at {at}: {own:?}");
        let mut missing = 0;
        let mut elsewhere = BTreeMap::new();
        for (number, (class, place, speed)) in &self.objects {
            let Some((other, shown, _)) = played.objects.get(number) else {
                missing += 1;
                continue;
            };
            assert_eq!(class, other, "at {at}");
            let off = far(*place, *shown);
            let most = speed * ticks * boot::TICK as f32 / 1000. + 0.06;
            if off > most {
                elsewhere.insert(*number, format!("{class} {off} {speed}"));
            }
        }
        // Those that came or went a moment ago.
        assert!(missing <= 3, "at {at}: {missing} of {}", self.objects.len());
        elsewhere
    }
}
/// Play a file in another program next to what was seen while it was made.
/// The recording's only clock is its moves. If any were missing, a moment could
/// not be found in it.
fn replay(name: &str, file: &[u8], moments: &[Moment], ticks: f32) {
    let user = folder(name);
    let place = user.0.join("user/base/recordings");
    std::fs::create_dir_all(&place).unwrap();
    std::fs::write(place.join("demo000.rec"), file).unwrap();
    let mut vm = client(&user, "Viewer");
    vm.eval_text(SCREEN);
    vm.eval_text(
        "Canvas.pushDialog(RecordingsDlg);
         RecordingsDlgList.setSelectedById(0); StartSelectedDemo();",
    );
    assert_eq!(&*vm.eval_text("return isPlayingDemo();"), "1");
    let mut before = BTreeMap::new();
    let mut time = 0;
    for (i, moment) in moments.iter().enumerate() {
        let passed = moment.time - time;
        boot::run(&mut vm, passed);
        time = moment.time;
        assert!(passed >= STEP, "at {i}: {passed} ms");
        let report = vm.mirror_report();
        let report = report.unwrap_or_else(|| panic!("over at {i} of {}", moments.len()));
        assert_eq!((report.unread, &report.fault), (0, &None), "at {i}");
        let now = moment.agree(&Moment::new(&mut vm), i, ticks);
        let stays = now.iter().find(|(number, _)| before.contains_key(*number));
        assert_eq!(stays, None, "at {i}");
        before = now;
    }
    let off = &vm.mirror_report().unwrap().off;
    println!(
        "{} corrections, most {:?}",
        off.len(),
        off.iter().copied().reduce(f32::max)
    );
    while &*vm.eval_text("return isPlayingDemo();") == "1" {
        boot::run(&mut vm, 1000);
    }
    assert!(vm.mirrored_objects().is_empty());
}
const STEP: u32 = 20 * boot::TICK;

fn saved(user: &Folder) -> Vec<u8> {
    std::fs::read(user.0.join("user/base/recordings/demo000.rec")).unwrap()
}

/// A match on this computer: run, fly, shoot, and get hit by bots.
#[test]
#[ignore = "requires the local installer"]
fn an_own_match_is_recorded() {
    let user = folder("record-own");
    let mut vm = host(&user, "Katabatic", &[]);
    vm.seed_random(1);
    press(&mut vm, "mouse", "button0");
    wait_for_match(&mut vm);
    vm.eval_text(SCREEN);
    vm.eval_text("aiConnectMultiple(6, 0.7, 0.9, -1); AISystemEnabled(true);");
    boot::run(&mut vm, 5000);
    press(&mut vm, "keyboard", "f3");
    assert_eq!(&*vm.eval_text("return isRecordingDemo();"), "1");
    let tape = |vm: &Vm<Sim>| vm.host.recorder.is_some();
    assert!(tape(&vm));
    let mut moments = Vec::new();
    for i in 0..60 {
        match i {
            2 => drop(vm.input("keyboard", "e", 1.)),
            10 => drop(vm.input("mouse", "button1", 1.)),
            14 => drop(vm.input("mouse", "button1", 0.)),
            20 => drop(vm.input("mouse", "button0", 1.)),
            30 => drop(vm.input("mouse", "button0", 0.)),
            35 => drop(vm.eval_text(
                "LocalClientConnection.player.setTransform($TeamFlag[2].getPosition());",
            )),
            45 => drop(vm.eval_text("messageAll('MsgTest', '\\c2%1 says %2', \"Someone\", 3);")),
            _ => {}
        }
        boot::run(&mut vm, STEP);
        moments.push(Moment::new(&mut vm));
    }
    press(&mut vm, "keyboard", "f4");
    assert_eq!(&*vm.eval_text("return isRecordingDemo() @ $DemoFile;"), "0");
    let file = saved(&user);
    println!("{} bytes", file.len());
    replay("record-own-play", &file, &moments, 2.);
}

/// On a server elsewhere, over a network that delays and loses packets. The
/// recording has to show what this player saw, not what the server knew.
#[test]
#[ignore = "requires the local installer"]
fn a_match_elsewhere_is_recorded() {
    let mut party = Party::start("record", "Katabatic", &["One", "Two"]);
    party.worsen();
    party.play();
    party.server("aiConnectMultiple(6, 0.7, 0.9, -1); AISystemEnabled(true);");
    party.wait(8000);
    let count = party.vms.len();
    assert_eq!(count, 3);
    party.vms[1].eval_text(SCREEN);
    party.vms[1].input("keyboard", "e", 1.);
    party.vms[1].input("keyboard", "f3", 1.);
    let begun = |party: &Party| {
        let recorder = party.vms[1].host.recorder.as_ref();
        recorder.expect("a recorder").tape.is_some()
    };
    for _ in 0..100 {
        if begun(&party) {
            break;
        }
        party.wait(boot::TICK);
    }
    assert!(begun(&party));
    let mut moments = Vec::new();
    for i in 0..60 {
        match i {
            10 => drop(party.vms[1].input("mouse", "button1", 1.)),
            14 => drop(party.vms[1].input("mouse", "button1", 0.)),
            20 => drop(party.vms[1].input("mouse", "button0", 1.)),
            30 => drop(party.vms[1].input("mouse", "button0", 0.)),
            40 => drop(party.server("pl(0).setTransform($TeamFlag[2].getPosition());")),
            _ => {}
        }
        party.wait(STEP);
        moments.push(Moment::new(&mut party.vms[1]));
    }
    // Playback ends with the last block, so there has to be one after that.
    party.wait(200);
    // Leaving also ends the recording.
    party.vms[1].eval_text("Disconnect();");
    assert!(party.vms[1].host.recorder.is_none());
    let file = saved(&party.users[1]);
    println!("{} bytes", file.len());
    replay("record-play", &file, &moments, 1.);
}

/// The recording goes on while the next mission loads.
#[test]
#[ignore = "requires the local installer"]
fn a_recording_shows_the_next_mission() {
    let user = folder("record-next");
    let mut vm = host(&user, "Katabatic", &[]);
    vm.seed_random(1);
    press(&mut vm, "mouse", "button0");
    wait_for_match(&mut vm);
    vm.eval_text(SCREEN);
    press(&mut vm, "keyboard", "f3");
    vm.eval_text("Game.gameOver(); loadMission(\"DeathBirdsFly\", \"CTF\", false);");
    boot::run(&mut vm, 20_000);
    press(&mut vm, "mouse", "button0");
    wait_for_match(&mut vm);
    boot::run(&mut vm, 2000);
    let moment = Moment::new(&mut vm);
    vm.eval_text("quit();");
    replay("record-next-play", &saved(&user), &[moment], 2.);
}

/// Without a place to save it, scripts must not hear that it is complete.
#[test]
#[ignore = "requires the local installer"]
fn a_recording_that_cannot_be_saved_is_kept() {
    let user = folder("record-fail");
    let mut vm = host(&user, "Katabatic", &[]);
    press(&mut vm, "mouse", "button0");
    wait_for_match(&mut vm);
    vm.eval_text(
        "package Listen { function demoRecordComplete() { $complete++; parent::demoRecordComplete(); } };
         activatePackage(Listen);",
    );
    press(&mut vm, "keyboard", "f3");
    boot::run(&mut vm, 2000);
    // A file is where the folder should be.
    let recordings = user.0.join("user/base/recordings");
    let first = saved(&user);
    std::fs::rename(&recordings, user.0.join("away")).unwrap();
    std::fs::write(&recordings, "").unwrap();
    press(&mut vm, "keyboard", "f4");
    assert_eq!(&*vm.global("complete"), "");
    assert_eq!(&*vm.eval_text("return isRecordingDemo() @ $DemoFile;"), "0");
    let line = "return HudMessageVector.getLineText(HudMessageVector.getNumLines() - 1);";
    assert!(vm.eval_text(line).contains("can't be saved"));
    // There is a place again before the program ends.
    std::fs::remove_file(&recordings).unwrap();
    std::fs::rename(user.0.join("away"), &recordings).unwrap();
    vm.stop_recording();
    let file = saved(&user);
    assert!(file.len() > first.len(), "{} {}", first.len(), file.len());
    assert!(vm.host.unsaved.is_empty());
    let names = std::fs::read_dir(&recordings).unwrap().count();
    assert_eq!(names, 1);
}

/// On a server elsewhere a recording starts later, when scripts have already
/// said that it runs.
#[test]
#[ignore = "requires the local installer"]
fn a_recording_elsewhere_that_cannot_start_says_so() {
    let mut party = Party::start("record-nowhere", "Katabatic", &["One"]);
    party.play();
    let recordings = party.users[1].0.join("user/base/recordings");
    let _ = std::fs::remove_dir_all(&recordings);
    std::fs::write(&recordings, "").unwrap();
    party.vms[1].eval_text(
        "package Listen { function demoRecordComplete() { $complete++; parent::demoRecordComplete(); } };
         activatePackage(Listen);",
    );
    party.vms[1].input("keyboard", "f3", 1.);
    party.vms[1].input("keyboard", "f3", 0.);
    party.wait(2000);
    let vm = &mut party.vms[1];
    assert_eq!(&*vm.eval_text("return isRecordingDemo() @ $DemoFile;"), "0");
    assert_eq!(&*vm.global("complete"), "");
    let line = "return HudMessageVector.getLineText(HudMessageVector.getNumLines() - 1);";
    assert!(vm.eval_text(line).contains("Can't record"));
    // With a place for it the next one works.
    std::fs::remove_file(&recordings).unwrap();
    for key in ["f3", "f4"] {
        party.vms[1].input("keyboard", key, 1.);
        party.vms[1].input("keyboard", key, 0.);
        party.wait(2000);
    }
    assert_eq!(&*party.vms[1].global("complete"), "1");
    assert!(!saved(&party.users[1]).is_empty());
}
