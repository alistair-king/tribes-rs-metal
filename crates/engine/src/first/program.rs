//! The program of a player: it starts with the original script, which opens
//! the menu, and it shows the screens in a window.
use super::{
    screen::{self, Art, USUAL},
    server,
    world::World,
};
use crate::{
    draw::{Event, Feed, Game, Kind, View},
    vfs::Vfs,
    vm::{Level, Vm},
};
use std::{io, path::Path};

/// What the window of the original does and ours has no use for: drivers,
/// music from a disc and the services on the internet of 1998.
const UNUSED: [&str; 26] = [
    "newClient",
    "deleteClient",
    "inputActivate",
    "inputDeactivate",
    "setWindowedDevice",
    "setFullscreenMode",
    "setFSResolution",
    "setGamma",
    "resetUpdateRegion",
    "flushTextureCache",
    "newRedBook",
    "rbSetVolume",
    "rbSetPlayMode",
    "rbPlay",
    "rbStop",
    "ircConnect",
    "ircEcho",
    "ircAway",
    "messageCanvasDevice",
    "disconnect",
    "deleteServer",
    "HTMLOpen",
    "editActionMap",
    "saveActionMap",
    "setMaterialProperty",
    "windowsKeyboardEnable",
];

pub struct Program {
    pub vm: Vm<World>,
    art: Art,
    feed: Feed,
    /// Pixels of the window for each one of the screen.
    scale: f32,
    /// Seconds that are not a whole step yet.
    rest: f64,
}
impl Program {
    /// `options` are those of the original command line.
    pub fn start(game: &Path, user: &Path, options: &[&str]) -> io::Result<Self> {
        let mut vm = Vm::new(World::default(), Vfs::open(game, user)?);
        server::register(&mut vm);
        for name in UNUSED {
            vm.register("", name, 0, usize::MAX, |_, _| ().into());
        }
        screen::register(&mut vm);
        vm.register("", "quit", 0, 0, |vm, _| {
            vm.host.screens.wants_to_quit = true;
            ().into()
        });
        server::run(&mut vm, options)?;
        Ok(Self {
            vm,
            art: Art::default(),
            feed: Feed::default(),
            scale: 1.,
            rest: 0.,
        })
    }
    /// Lines of the console that say what is missing.
    pub fn warnings(&self) -> Vec<&str> {
        let lines = self.vm.console.iter();
        let lines = lines.filter(|(level, _)| *level != Level::Info);
        lines.map(|(_, line)| line.as_str()).collect()
    }
    pub fn advance(&mut self, seconds: f64) {
        server::advance(&mut self.vm, seconds);
        screen::advance(&mut self.vm, seconds);
    }
}
impl Game for Program {
    fn event(&mut self, event: Event) {
        let mut event = event;
        if event.kind == Kind::Motion && event.code == 0 {
            event.x /= self.scale;
            event.y /= self.scale;
        }
        screen::event(&mut self.vm, &event);
    }
    fn frame(&mut self, seconds: f64, size: [f32; 2]) -> &mut Feed {
        // As large as fits. A wider window shows a wider page.
        self.scale = (size[0] / USUAL[0] as f32).min(size[1] / USUAL[1] as f32);
        let page = size.map(|n| (n / self.scale).round() as i32);
        screen::set_size(&mut self.vm.host, page);
        // After a long pause the game doesn't catch up.
        self.rest += seconds.min(0.25);
        let steps = (self.rest / f64::from(super::player::TICK)).floor();
        let time = steps * f64::from(super::player::TICK);
        self.rest -= time;
        self.advance(time);
        self.feed.clear();
        self.feed.view = View {
            area: [0., 0., size[0], size[1]],
            ..View::default()
        };
        screen::draw(&mut self.vm, &mut self.art, &mut self.feed, self.scale);
        self.feed.close_view(0);
        self.feed.capture_mouse = !self.vm.host.screens.shows_cursor;
        self.feed.quit = self.vm.host.screens.wants_to_quit;
        &mut self.feed
    }
}
