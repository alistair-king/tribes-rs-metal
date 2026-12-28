//! The program of a player: it starts with the original script, which opens
//! the menu, and it shows the screens in a window.
use super::{
    local::{self, Aim},
    player::TICK,
    scene::Scene,
    screen::{self, Art, USUAL},
    server,
    world::World,
};
use crate::{
    draw::{Event, Feed, Game, Kind, View},
    matrix::{self, Transform},
    vfs::Vfs,
    vm::{Level, Vm},
};
use std::{collections::HashMap, io, path::Path};

/// What the window of the original does and ours has no use for: drivers,
/// music from a disc and the services on the internet of 1998.
const UNUSED: [&str; 27] = [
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
    "HTMLOpen",
    "editActionMap",
    "saveActionMap",
    "setMaterialProperty",
    "windowsKeyboardEnable",
    "loadObject",
    "rebuildCommandMap",
    "resetPlayDelegate",
];

pub struct Program {
    pub vm: Vm<World>,
    art: Art,
    feed: Feed,
    /// Pixels of the window for each one of the screen.
    scale: f32,
    /// Seconds that are not a whole step yet.
    rest: f64,
    /// The mission, and the number of its ground.
    scene: Option<(u32, Scene)>,
    /// Where things were one tick ago that are now somewhere else.
    before: HashMap<u32, Transform>,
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
        local::register(&mut vm);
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
            scene: None,
            before: HashMap::new(),
        })
    }
    /// Lines of the console that say what is missing.
    pub fn warnings(&self) -> Vec<&str> {
        let lines = self.vm.console.iter();
        let lines = lines.filter(|(level, _)| *level != Level::Info);
        lines.map(|(_, line)| line.as_str()).collect()
    }
    pub fn advance(&mut self, seconds: f64) {
        for _ in 0..(seconds / f64::from(TICK)).round() as u32 {
            let places = self.vm.host.moving_places();
            local::steer(&mut self.vm);
            server::advance(&mut self.vm, f64::from(TICK));
            local::step(&mut self.vm);
            screen::advance(&mut self.vm, f64::from(TICK));
            self.before = places;
        }
    }
    /// Get the pictures and shapes of a new mission.
    fn load(&mut self) {
        let is_new = std::mem::take(&mut self.vm.host.local.has_objects);
        let land = self.vm.host.all(&["SimTerrain"]).next();
        let known = self.scene.as_ref().map(|(land, _)| *land);
        if known.is_some() && (known != land || is_new) {
            let (_, scene) = self.scene.take().unwrap();
            scene.unload(&mut self.feed);
        }
        let Some(land) = land.filter(|_| is_new && self.scene.is_none()) else {
            return;
        };
        match Scene::load(&mut self.vm, &mut self.feed) {
            Ok(scene) => self.scene = Some((land, scene)),
            Err(e) => self.vm.print(Level::Error, e.to_string()),
        }
    }
    /// The mission through the eyes of the player, whose place it returns.
    fn draw_world(&mut self, size: [f32; 2]) -> Option<Aim> {
        let (_, scene) = self.scene.as_mut()?;
        let part = (self.rest / f64::from(TICK)) as f32;
        let before = &self.before;
        let world = &self.vm.host;
        let places: HashMap<_, _> = before
            .iter()
            .map(|(id, old)| (*id, matrix::blend(*old, world.place(*id), part)))
            .collect();
        let aim = local::eye(world, |id| places.get(&id).copied())?;
        let time = self.vm.host.server.time + self.rest;
        let place = |id| places.get(&id).copied();
        scene.follow(&mut self.vm, &mut self.feed, Some(&aim), time, place);
        scene.draw(&mut self.feed, aim.eye, aim.wide, size);
        Some(aim)
    }
}
impl Game for Program {
    fn event(&mut self, event: Event) {
        let mut event = event;
        if event.kind == Kind::Motion && event.code == 0 {
            event.x /= self.scale;
            event.y /= self.scale;
        }
        if !local::event(&mut self.vm, &event) {
            screen::event(&mut self.vm, &event);
        }
    }
    fn frame(&mut self, seconds: f64, size: [f32; 2]) -> &mut Feed {
        // As large as fits. A wider window shows a wider page.
        self.scale = (size[0] / USUAL[0] as f32).min(size[1] / USUAL[1] as f32);
        let page = size.map(|n| (n / self.scale).round() as i32);
        screen::set_size(&mut self.vm.host, page);
        // After a long pause the game doesn't catch up.
        self.rest += seconds.min(0.25);
        let time = (self.rest / f64::from(TICK)).floor() * f64::from(TICK);
        self.rest -= time;
        self.advance(time);
        self.load();
        self.feed.clear();
        self.feed.view = View {
            area: [0., 0., size[0], size[1]],
            ..View::default()
        };
        let aim = match screen::shows_world(&self.vm.host) {
            true => self.draw_world(size),
            false => None,
        };
        let (vm, art, feed) = (&mut self.vm, &mut self.art, &mut self.feed);
        screen::draw(vm, art, feed, self.scale, aim);
        self.feed.close_view(0);
        self.feed.capture_mouse = !self.vm.host.screens.shows_cursor;
        self.feed.quit = self.vm.host.screens.wants_to_quit;
        &mut self.feed
    }
}
