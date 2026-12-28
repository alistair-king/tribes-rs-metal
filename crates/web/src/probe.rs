//! A match with fixed moves, told tick by tick. A Mac and a browser have to
//! tell the same.
use std::{fmt::Write, io, path::Path};
use tribes_engine::{boot, disk, prefs, sim::Sim, vm::Vm};
use tribes_frame::NoPlatform;

const SECOND: u32 = 1000;
/// Seconds to wait for the match, and ticks to play.
const PATIENCE: u32 = 60;
const TICKS: u32 = 1200;
/// From a tick on, how far a control is pressed.
const MOVES: &[(u32, &str, &str, f32)] = &[
    (10, "keyboard", "e", 1.),
    (60, "mouse", "button1", 1.),
    (90, "mouse", "xaxis", 120.),
    (120, "mouse", "button1", 0.),
    (150, "mouse", "button0", 1.),
    (160, "mouse", "button0", 0.),
    (200, "keyboard", "space", 1.),
    (300, "mouse", "button1", 1.),
    (330, "mouse", "yaxis", 60.),
    (380, "mouse", "button1", 0.),
    (400, "keyboard", "space", 0.),
    (500, "mouse", "xaxis", -300.),
    (600, "mouse", "button1", 1.),
    (640, "mouse", "button0", 1.),
    (650, "mouse", "button0", 0.),
    (700, "mouse", "button1", 0.),
    (900, "keyboard", "e", 0.),
];
/// Places and speeds of everyone, and how many objects there are.
const TELL: &str = r#"
    function tellAll() {
        %all = MissionCleanup.getCount();
        for (%i = 0; %i < ClientGroup.getCount(); %i++) {
            %who = ClientGroup.getObject(%i).player;
            if (isObject(%who))
                %all = %all @ "|" @ %who.getTransform() SPC %who.getVelocity()
                    SPC %who.getEnergyLevel() SPC %who.getDamageLevel();
        }
        return %all;
    }
"#;

pub struct Probe {
    pub(crate) vm: Vm<Sim>,
    tick: u32,
}
impl Probe {
    /// Host a match and join it. `user` has to be new.
    pub fn start(game: &Path, user: &Path, mission: &str, bots: &str) -> io::Result<Self> {
        disk::make_folder(user)?;
        prefs::accept(&user.join("base/prefs/clientPrefs.cs"), String::new())?;
        let mut args = vec!["-nologin", "-host", "-mission", mission, "CTF"];
        if bots != "0" {
            args.extend(["-bot", bots]);
        }
        let mut vm = boot::boot(&NoPlatform, game, user, &args)?;
        vm.eval_text("setRandomSeed(1);");
        vm.eval_text(TELL);
        boot::run(&mut vm, 3 * SECOND);
        for value in [1., 0.] {
            vm.input("mouse", "button0", value);
            boot::run(&mut vm, 100);
        }
        let mut waited = 0;
        while &*vm.global("MatchStarted") != "1" {
            waited += 1;
            if waited > PATIENCE {
                return Err(io::Error::other("the match never started"));
            }
            boot::run(&mut vm, SECOND);
        }
        Ok(Self { vm, tick: 0 })
    }
    /// What the console said so far.
    pub fn console(&self) -> String {
        let lines = self.vm.console.iter().map(|(_, line)| line.as_str());
        lines.collect::<Vec<_>>().join("\n")
    }
    /// Play one tick and tell about it, or nothing after the last one.
    pub fn step(&mut self) -> Option<String> {
        if self.tick == TICKS {
            return None;
        }
        for (_, device, action, value) in MOVES.iter().filter(|m| m.0 == self.tick) {
            self.vm.input(device, action, *value);
        }
        self.vm.tick();
        let mut line = String::new();
        let _ = write!(
            line,
            "{} {}",
            self.tick,
            self.vm.eval_text("return tellAll();")
        );
        self.tick += 1;
        Some(line)
    }
}
