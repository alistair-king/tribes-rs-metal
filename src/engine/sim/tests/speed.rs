//! How long pictures take. These only print, since times depend on the computer.
//! They need `SPEED=1` and a run of their own, or other tests spoil the times:
//! `SPEED=1 cargo test --release --lib speed_of -- --ignored --nocapture --test-threads=1`
use super::{
    bases::is_true,
    mirror::{recordings, viewer},
    play::{host_mode, press, ticks, wait_for_match},
    *,
};
use crate::engine::{
    draw::{Event, Feed, Game},
    sim::scene::Scene,
};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    time::Instant,
};

/// The whole screen of a 16 inch MacBook Pro.
const SIZE: [u32; 2] = [3456, 2234];
const SECONDS: f64 = 1. / 120.;
const PICTURES: usize = 1200;

struct Timed {
    vm: Vm<Sim>,
    scene: Scene,
    waiting: f64,
    /// Milliseconds of steps and of listing what is seen.
    steps: Vec<f64>,
    lists: Vec<f64>,
    draws: usize,
    vertices: usize,
}
impl Game for Timed {
    fn event(&mut self, _: Event) {}
    fn frame(&mut self, seconds: f64, size: [f32; 2]) -> &mut Feed {
        let tick = f64::from(boot::TICK) / 1000.;
        self.waiting += seconds;
        if self.waiting >= tick {
            let start = Instant::now();
            self.waiting -= tick;
            self.scene.remember(&mut self.vm);
            self.vm.tick();
            self.steps.push(start.elapsed().as_secs_f64() * 1000.);
        }
        let start = Instant::now();
        let part = (self.waiting / tick) as f32;
        self.scene.draw(&mut self.vm, part, size, seconds as f32);
        self.lists.push(start.elapsed().as_secs_f64() * 1000.);
        self.draws = self.draws.max(self.scene.feed.draws.len());
        self.vertices = self.vertices.max(self.scene.feed.vertices.len());
        &mut self.scene.feed
    }
}
fn report(name: &str, mut times: Vec<f64>) {
    times.sort_by(f64::total_cmp);
    let at = |part: f64| times[((times.len() - 1) as f64 * part) as usize];
    let mean = times.iter().sum::<f64>() / times.len() as f64;
    println!(
        "  {name:<14} mean {mean:6.2}  half {:6.2}  99% {:6.2}  most {:6.2}",
        at(0.5),
        at(0.99),
        at(1.)
    );
}
fn measure(name: &str, vm: Vm<Sim>) {
    let mut game = Timed {
        vm,
        scene: Scene::default(),
        waiting: 0.,
        steps: Vec::new(),
        lists: Vec::new(),
        draws: 0,
        vertices: 0,
    };
    // The first pictures load everything.
    let first = crate::mac::time(&mut game, SECONDS, SIZE, 1)[0];
    game.scene.reload();
    let times = crate::mac::time(&mut game, SECONDS, SIZE, PICTURES);
    println!(
        "{name}: first picture {:.0} ms, most {} draws, {} new vertices",
        first[0], game.draws, game.vertices
    );
    let times = &times[60..];
    report("step", game.steps.split_off(16));
    report("list", game.lists.split_off(61));
    for (i, name) in ["load", "hand over", "graphics chip", "sound"]
        .iter()
        .enumerate()
    {
        report(name, times.iter().map(|t| t[i + 1]).collect());
    }
    let processor = |t: &[f64; 5]| t[0] + t[1] + t[2] + t[4];
    report("processor", times.iter().map(processor).collect());
    let late = times.iter().filter(|t| processor(t) > SECONDS * 1000.);
    println!("  {} of {} pictures late", late.count(), times.len());
}

fn is_wanted() -> bool {
    let wanted = std::env::var_os("SPEED").is_some();
    if !wanted {
        println!("skipped: SPEED isn't set");
    }
    wanted
}
/// A match that goes the same way every time.
fn seeded(mission: &str, bots: &str) -> (Vm<Sim>, Folder) {
    let user = folder("speed");
    // At the start the scripts take the seed from the clock.
    let scripts = user.0.join("user/base/scripts/autoexec");
    std::fs::create_dir_all(&scripts).unwrap();
    std::fs::write(scripts.join("seed.cs"), "setRandomSeed(1);").unwrap();
    let mut vm = host_mode(&user, mission, "CTF", &["-bot", bots]);
    vm.seed_random(1);
    press(&mut vm, "mouse", "button0");
    wait_for_match(&mut vm);
    (vm, user)
}
fn measure_match(mission: &str, bots: &str) {
    if !is_wanted() {
        return;
    }
    let (mut vm, _user) = seeded(mission, bots);
    ticks(&mut vm, 600);
    assert!(is_true(
        &mut vm,
        "LocalClientConnection.player.getState() $= Move"
    ));
    measure(&format!("{mission} with {bots} bots"), vm);
}
fn measure_recording(number: usize) {
    if !is_wanted() {
        return;
    }
    let mut files = recordings();
    files.sort_by_key(|file| std::cmp::Reverse(std::fs::metadata(file).unwrap().len()));
    let Some(file) = files.get(number) else {
        return;
    };
    let user = folder("speed-recording");
    let mut vm = viewer(&user);
    vm.watch(file);
    ticks(&mut vm, 1000);
    measure(&format!("Recording {number}"), vm);
}

#[test]
#[ignore = "requires the local installer"]
fn speed_of_a_quiet_match() {
    measure_match("Katabatic", "0");
}
#[test]
#[ignore = "requires the local installer"]
fn speed_of_a_match_with_bots() {
    measure_match("Katabatic", "16");
}
#[test]
#[ignore = "requires the local installer"]
fn speed_of_a_match_among_buildings() {
    measure_match("Sanctuary", "16");
}
#[test]
#[ignore = "requires recordings and the local installer"]
fn speed_of_the_longest_recording() {
    measure_recording(0);
}
#[test]
#[ignore = "requires recordings and the local installer"]
fn speed_of_another_recording() {
    measure_recording(1);
}

/// A number for where everything was in each second of a match, and for the
/// scores. Compare it before and after a change that shouldn't change the game.
fn fingerprint(mission: &str) -> Vec<u64> {
    let (mut vm, _user) = seeded(mission, "16");
    let mut seen = DefaultHasher::new();
    let mut prints = Vec::new();
    for _ in 0..40 {
        ticks(&mut vm, 31);
        for id in vm.host.space.placed.clone() {
            let place = vm.host.transform(id);
            let numbers = place.position.iter().chain(place.rotation.iter().flatten());
            numbers.for_each(|n| n.to_bits().hash(&mut seen));
            let (kind, hidden) = (vm.host.type_mask(id), vm.host.is_hidden(id));
            // A dead player has another type than others.
            if vm.host.is_alive(id) {
                assert_eq!(kind, vm.host.find_type(id), "{id}");
            }
            (id, kind, hidden).hash(&mut seen);
        }
        vm.global("TeamScore1").hash(&mut seen);
        prints.push(seen.finish());
    }
    prints
}
#[test]
#[ignore = "requires the local installer"]
fn the_same_seed_gives_the_same_match() {
    std::thread::scope(|scope| {
        for mission in ["Katabatic", "Sanctuary"] {
            scope.spawn(move || {
                let runs = [0; 2].map(|_| scope.spawn(move || fingerprint(mission)));
                let [a, b] = runs.map(|run| run.join().unwrap());
                println!("{mission}: {:x} {:x} {:x}", a[4], a[19], a[39]);
                assert_eq!(a, b, "{mission}");
            });
        }
    });
}
/// The type of an object follows its datablock, whatever happens to that.
#[test]
fn types_follow_the_datablock() {
    let (mut vm, _dir) = machine("types");
    vm.eval_text(
        "datablock StaticShapeData(Plain) {}; datablock StaticShapeData(Marked) { dynamicType = 64; };
         new StaticShape(S) { dataBlock = Plain; };
         function type() { return S.getType() & 448; }",
    );
    check(
        &mut vm,
        &[
            ("return type();", "0"),
            ("S.setDataBlock(Marked); return type();", "64"),
            ("Marked.dynamicType = 128; return type();", "128"),
            ("Marked.dynamicType = \"\"; return type();", "0"),
            ("Plain.dynamicType = 256; return type();", "0"),
            ("S.setDataBlock(Plain); return type();", "256"),
            ("Plain.delete(); return type();", "0"),
        ],
    );
}
