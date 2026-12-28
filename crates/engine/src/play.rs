//! The game in a window: real time becomes ticks, and keys become script calls.
use super::{
    boot::TICK,
    draw::{Event, Feed, Game, Kind, SHIFT},
    keys,
    sim::{
        scene::{self, Scene},
        Sim,
    },
    times::{Row, Times},
    vm::Vm,
};
use std::collections::HashMap;

/// After a longer pause the game does not try to catch up.
const LONGEST_FRAME: f64 = 0.25;
/// One notch of a mouse wheel on Windows.
const NOTCH: f32 = 120.;

/// How much one picture counts in the average frame rate, and the seconds
/// between updates that scripts see. Both keep the number readable.
const FRAME_WEIGHT: f64 = 0.07;
const RATE_UPDATE: f64 = 0.125;

pub struct Play {
    pub(super) vm: Vm<Sim>,
    scene: Scene,
    /// Seconds that no tick has used yet.
    waiting: f64,
    /// Pixels of the window for one of the interface.
    scale: f32,
    /// Held keys and buttons with the action that their press started.
    held: HashMap<(bool, u32), String>,
    /// The interface took the last key, so its letter goes there too.
    typing: bool,
    /// Average seconds per picture, and seconds since scripts were told.
    frame_time: f64,
    untold: f64,
    /// Only while they are on screen.
    times: Option<Times>,
}
impl Play {
    pub fn new(vm: Vm<Sim>) -> Self {
        Self {
            vm,
            scene: Scene::default(),
            waiting: 0.,
            scale: 1.,
            held: HashMap::new(),
            typing: false,
            frame_time: 0.,
            untold: 0.,
            times: None,
        }
    }
    /// The next picture is for a renderer that has nothing loaded yet.
    pub fn reload(&mut self) {
        self.scene.reload();
    }
    /// Run a script, as the console does.
    pub fn ask(&mut self, script: &str) -> String {
        self.vm.eval_text(script).to_string()
    }
    /// The window is gone. The result is `Sim::successor`.
    pub fn close(mut self) -> Option<Vec<String>> {
        self.vm.stop_recording();
        self.vm.hang_up();
        // The scripts save all settings there.
        self.vm.call("onExit", &[]);
        self.vm.keep_last_account();
        self.vm.host.successor.take()
    }
    /// Keeps `$fps::real` up to date.
    fn count_frame(&mut self, seconds: f64) {
        if seconds <= 0. {
            return;
        }
        if self.frame_time == 0. {
            self.frame_time = seconds;
        }
        self.frame_time += (seconds - self.frame_time) * FRAME_WEIGHT;
        self.untold += seconds;
        if self.untold >= RATE_UPDATE {
            self.untold = 0.;
            let rate = format!("{:.1}", 1. / self.frame_time);
            self.vm.set_global("fps::real", rate.as_str());
        }
    }
    fn time(&mut self, row: Row, milliseconds: f64) {
        let times = self.times.as_mut();
        if let Some(table) = times.and_then(|times| times.add(row, milliseconds)) {
            self.vm.host.frame_times = table;
        }
    }
    fn press(&mut self, key: bool, code: u32, name: &str, modifiers: u32) {
        let device = if key { "keyboard" } else { "mouse" };
        let mut action = keys::with_modifiers(name, modifiers);
        if key {
            self.typing = !self.vm.is_global(device, &action) && self.vm.key(&action);
            if self.typing {
                return;
            }
        }
        // Holding shift must not stop someone from walking.
        if !self.vm.input(device, &action, 1.) && action != name {
            action = name.into();
            self.vm.input(device, name, 1.);
        }
        self.held.insert((key, code), action);
    }
    fn release(&mut self, key: bool, code: u32) {
        if let Some(action) = self.held.remove(&(key, code)) {
            let device = if key { "keyboard" } else { "mouse" };
            self.vm.input(device, &action, 0.);
        }
    }
}
impl Game for Play {
    fn event(&mut self, event: Event) {
        match event.kind {
            Kind::Key | Kind::Button => {
                self.vm.hold_shift(event.modifiers & SHIFT != 0);
                let key = event.kind == Kind::Key;
                let button = format!("button{}", event.code);
                let name = if key { event.name } else { &*button };
                let name = (!name.is_empty()).then_some(name);
                let device = if key { "keyboard" } else { "mouse" };
                if let Some(name) = name {
                    let action = keys::with_modifiers(name, event.modifiers);
                    if self.vm.capture(device, &action, event.down != 0) {
                        return;
                    }
                }
                if event.down == 0 {
                    if !key && self.vm.press(event.code, false) {
                        return;
                    }
                    return self.release(key, event.code);
                }
                if !key && self.vm.press(event.code, true) {
                    return;
                }
                if let Some(name) = name {
                    self.press(key, event.code, name, event.modifiers);
                }
            }
            Kind::Motion if event.code == 1 => {
                for (axis, far) in [("xaxis", event.x), ("yaxis", event.y)] {
                    if far != 0. {
                        self.vm.input("mouse", axis, far);
                    }
                }
            }
            Kind::Motion => {
                self.vm
                    .point([event.x, event.y].map(|n| (n / self.scale) as i32));
            }
            Kind::Wheel if event.y != 0. => {
                if !self.vm.turn(event.y.signum() as i32) {
                    self.vm.input("mouse", "zaxis", NOTCH.copysign(event.y));
                }
            }
            Kind::Focus => {
                // Releases that happen elsewhere never arrive.
                let held: Vec<_> = self.held.keys().copied().collect();
                for (key, code) in held {
                    self.release(key, code);
                }
            }
            Kind::Text => {
                if let Some(code) = char::from_u32(event.code).filter(|_| self.typing) {
                    self.vm.typed(code);
                }
            }
            Kind::MusicEnd => self.vm.end_music(),
            Kind::Full => self.vm.set_global("pref::Video::fullScreen", event.down),
            Kind::Show if event.code == 0 => self.vm.host.shows_rate = event.down != 0,
            Kind::Show => {
                self.times = (event.down != 0).then(Times::default);
                let table = self.times.as_ref().map(|_| Times::empty());
                self.vm.host.frame_times = table.unwrap_or_default();
            }
            Kind::Time => {
                let row = if event.code == 0 {
                    Row::Processor
                } else {
                    Row::Graphics
                };
                self.time(row, event.x.into());
            }
            Kind::Wheel => {}
        }
    }
    fn frame(&mut self, seconds: f64, size: [f32; 2]) -> &mut Feed {
        let tick = f64::from(TICK) / 1000.;
        self.count_frame(seconds);
        self.time(Row::Picture, seconds * 1000.);
        // Scripts slow a recording down or speed it up.
        let game = seconds.min(LONGEST_FRAME) * self.vm.pace();
        self.waiting += game;
        while self.waiting >= tick && !self.vm.host.quit {
            self.waiting -= tick;
            self.scene.remember(&mut self.vm);
            self.vm.tick();
        }
        if let Some(mode) = self.vm.new_mode() {
            self.vm.platform.set_mode(mode.size, mode.full);
        }
        self.scale = scene::interface_scale(&self.vm, size);
        let part = (self.waiting / tick) as f32;
        let (seconds, game) = (seconds as f32, game as f32);
        let vm = &mut self.vm;
        self.scene.draw_after(vm, part, size, seconds, game);
        &mut self.scene.feed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vfs::Vfs;

    fn key(name: &'static str, down: u32, modifiers: u32) -> Event {
        Event {
            kind: Kind::Key,
            name,
            code: name.bytes().map(u32::from).sum(),
            down,
            modifiers,
            x: 0.,
            y: 0.,
        }
    }
    #[test]
    fn keys_reach_scripts_with_their_modifiers() {
        let folder = std::env::temp_dir().join(format!("tribes-keys-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("base")).unwrap();
        let files = Vfs::open(&folder, &folder).unwrap();
        let mut vm = Vm::new(Sim::default(), files);
        vm.start_sim();
        vm.eval_text(
            "function go(%on) { $go = $go @ %on; }
             function drop(%on) { $drop = $drop @ %on; }
             new ActionMap(Keys); Keys.bind(keyboard, \"w\", go);
             Keys.bind(keyboard, \"ctrl f\", drop); Keys.push();",
        );
        let mut play = Play::new(vm);
        // Shift changes nothing for a key without a binding of its own.
        play.event(key("w", 1, 2));
        play.event(key("w", 0, 0));
        // Letting go of ctrl first still releases the same action.
        play.event(key("f", 1, 4));
        play.event(key("f", 0, 0));
        assert_eq!(&*play.vm.global("go"), "10");
        assert_eq!(&*play.vm.global("drop"), "10");
        play.event(key("w", 1, 0));
        let focus = Event {
            kind: Kind::Focus,
            ..key("", 0, 0)
        };
        play.event(focus);
        assert_eq!(&*play.vm.global("go"), "1010");
        std::fs::remove_dir_all(folder).unwrap();
    }
    /// After a long wait the game doesn't catch up, and its pictures don't
    /// either.
    #[test]
    fn pictures_keep_to_the_time_of_the_game() {
        let folder = std::env::temp_dir().join(format!("tribes-pace-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("base")).unwrap();
        let mut vm = Vm::new(Sim::default(), Vfs::open(&folder, &folder).unwrap());
        vm.start_sim();
        let mut play = Play::new(vm);
        let mut real = 0.;
        for (pace, seconds) in [("1", 0.01), ("1", 2.), ("4", 2.), ("0", 1.), ("0.5", 0.1)] {
            play.vm.set_global("timeScale", pace);
            play.frame(seconds, [640., 480.]);
            real += seconds as f32;
            let game = f64::from(play.vm.host.time) / 1000. + play.waiting;
            let [clock, player] = play.scene.clocks();
            assert!((f64::from(clock) - game).abs() < 1e-3, "{clock} {game}");
            assert!((player - real).abs() < 1e-3);
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
