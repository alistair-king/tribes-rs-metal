//! The program of a player: it starts with the original script, which opens
//! the menu, and it shows the screens in a window.
use super::{
    local::{self, Aim},
    mirror,
    player::TICK,
    scene::Scene,
    screen::{self, settings, Art, USUAL},
    server, sounds,
    world::World,
};
use crate::{
    draw::{Event, Feed, Game, Kind, View},
    matrix::{self, Transform},
    sizes,
    vfs::Vfs,
    vm::{Level, Vm},
};
use std::{collections::HashMap, io, path::Path};

/// What the window of the original does and ours has no use for: drivers,
/// music from a disc and the services on the internet of 1998.
const UNUSED: [&str; 30] = [
    "newClient",
    "deleteClient",
    "inputActivate",
    "inputDeactivate",
    "setWindowedDevice",
    "setGamma",
    "resetUpdateRegion",
    "flushTextureCache",
    "newSfx",
    "sfxSetFormat",
    "sfxOpen",
    "sfxClose",
    "sfxAdd2Dprofile",
    "sfxAdd3Dprofile",
    "sfxAddPair",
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
    "setMaterialProperty",
    "windowsKeyboardEnable",
    "loadObject",
    "rebuildCommandMap",
    "resetPlayDelegate",
];

/// What the original program starts with, before its scripts read what the
/// player chose.
const SETTINGS: [(&str, &str); 23] = [
    ("damageSkinDetail", "2"),
    ("dynamicLightDistance", "10000000000"),
    ("freeLook", "True"),
    ("HrlmDetail", "1"),
    ("interiorLightUpdateMS", "67"),
    ("InteriorTextureDetail", "0"),
    ("LagTimeout", "700"),
    ("mapFilter", "1"),
    ("mapNames", "True"),
    ("maxNumSmokePuffs", "100"),
    ("NumDecals", "50"),
    ("playerShapeDetail", "1"),
    ("sfx2DVolume", "1"),
    ("sfx3DVolume", "1"),
    ("shadowDetailMask", "0"),
    ("shadowDetailScale", "1"),
    ("skyDetail", "1"),
    ("staticShapeDetail", "1"),
    ("TerrainDetail", "1"),
    ("TerrainTextureDetail", "1"),
    ("useCustomSkins", "True"),
    ("vehicleShapeDetail", "1"),
    ("weatherPrecipitation", "True"),
];

/// The size of the window or screen in the settings.
const SIZE: &str = "pref::VideoFullScreenRes";
/// In the original, more pixels made what a match shows above the mission
/// smaller. Ours always draws all of them, so the player chooses that instead.
const HUD: &str = "pref::HudSize";
const HUD_SIZES: [[i32; 2]; 5] = [USUAL, [800, 600], [1024, 768], [1280, 960], [1600, 1200]];

/// What a player can choose for `HUD Size`, the usual one first.
pub fn hud_sizes() -> [String; HUD_SIZES.len()] {
    HUD_SIZES.map(|[w, h]| format!("{w} x {h}"))
}

pub struct Program {
    pub vm: Vm<World>,
    art: Art,
    feed: Feed,
    /// Pixels of the window for each one of the screen, on usual pages and in a
    /// match.
    scales: [f32; 2],
    /// Seconds that are not a whole step yet.
    rest: f64,
    /// The mission, and the number of its ground.
    scene: Option<(u32, Scene)>,
    /// Where things were one tick ago that are now somewhere else.
    before: HashMap<u32, Transform>,
    /// What the player steered one tick ago, and how far it was turned.
    turned: Option<(u32, [f32; 2])>,
    /// What the menu of the system shows as chosen, of `HUD_SIZES`.
    told: Option<usize>,
}
impl Program {
    /// `options` are those of the original command line.
    pub fn start(game: &Path, user: &Path, options: &[&str]) -> io::Result<Self> {
        let mut vm = Vm::new(World::default(), Vfs::open(game, user)?);
        server::register(&mut vm);
        for name in UNUSED {
            vm.register("", name, 0, usize::MAX, |_, _| ().into());
        }
        vm.host.sounds.is_on = true;
        screen::register(&mut vm);
        local::register(&mut vm);
        for (name, value) in SETTINGS {
            vm.set_global(&format!("pref::{name}"), value);
        }
        server::run(&mut vm, options)?;
        Ok(Self {
            vm,
            art: Art::default(),
            feed: Feed::default(),
            scales: [1.; 2],
            rest: 0.,
            scene: None,
            before: HashMap::new(),
            turned: None,
            told: None,
        })
    }
    /// Play a recording, as its page in the menu does. `name` is that of a file
    /// in `recordings`, without its ending.
    pub fn watch(&mut self, name: &str) {
        self.vm.set_global("watched", name);
        self.vm.eval_text(
            r#"GuiLoadContentCtrl(MainWindow, "gui\\Recordings.gui");
            Control::setValue(RecordingsTextList, $watched);
            RecordingsGui::PlayDemo();"#,
        );
    }
    /// The next picture is for a renderer that has nothing loaded yet.
    pub fn reload(&mut self) {
        let speaker = std::mem::take(&mut self.feed.speaker);
        self.feed = Feed::default();
        self.feed.speaker = speaker;
        self.art = Art::default();
        self.vm.host.local.has_objects |= self.scene.take().is_some();
    }
    /// Scripts save the settings, as they do when the program ends.
    pub fn save(&mut self) {
        self.vm.call("onExit", &[]);
    }
    /// The window is gone.
    pub fn close(mut self) {
        self.save();
    }
    /// The player chose the size of the window, or the whole screen.
    fn set_mode(&mut self) {
        let screens = &mut self.vm.host.screens;
        let full = screens.wants_full.take().unwrap_or(screens.is_full);
        let Some(wish) = screens.wants_size.take() else {
            return;
        };
        let platform = self.vm.platform;
        let size = sizes::fitting(&sizes::of(platform), wish, full);
        self.vm.set_global(SIZE, settings::size_name(size));
        platform.set_mode(size, full);
    }
    /// How large the page of a match is, at least. The menu shows it.
    fn hud_size(&mut self) -> [i32; 2] {
        let wish = settings::size(&self.vm.global(HUD));
        let chosen = HUD_SIZES.iter().position(|size| *size == wish);
        let chosen = chosen.unwrap_or(0);
        if self.told != Some(chosen) {
            self.told = Some(chosen);
            let names = hud_sizes();
            let names = names.each_ref().map(String::as_str);
            self.vm.platform.set_menu("HUD Size", &names, chosen);
        }
        HUD_SIZES[chosen]
    }
    fn scale(&self) -> f32 {
        self.scales[usize::from(screen::shows_world(&self.vm.host))]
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
            let turned = local::direction(&self.vm.host);
            if self.vm.host.is_mirror {
                self.vm.host.net.pass_time();
                mirror::advance(&mut self.vm);
            } else {
                local::steer(&mut self.vm);
                server::advance(&mut self.vm, f64::from(TICK));
            }
            local::step(&mut self.vm);
            screen::advance(&mut self.vm, f64::from(TICK));
            sounds::tick(&mut self.vm);
            (self.before, self.turned) = (places, turned);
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
    /// Bring the scene up to date, and return where the player looks from.
    fn look(&mut self) -> Option<Aim> {
        let (_, scene) = self.scene.as_mut()?;
        let part = (self.rest / f64::from(TICK)) as f32;
        if mirror::is_recording(&self.vm.host) {
            local::turn_smoothly(&mut self.vm.host, self.turned, part);
        }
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
        Some(aim)
    }
}
impl Game for Program {
    fn event(&mut self, event: Event) {
        let mut event = event;
        if event.kind == Kind::Full {
            self.vm.host.screens.is_full = event.down != 0;
            return;
        }
        let size = HUD_SIZES.get(event.code as usize);
        match (event.kind, size) {
            (Kind::Show | Kind::Time, _) => self.vm.host.screens.meter.event(&event),
            (Kind::Choice, Some(size)) => self.vm.set_global(HUD, settings::size_name(*size)),
            _ => {}
        }
        if event.kind == Kind::Motion && event.code == 0 {
            event.x /= self.scale();
            event.y /= self.scale();
        }
        if !local::event(&mut self.vm, &event) {
            screen::event(&mut self.vm, &event);
        }
    }
    fn frame(&mut self, seconds: f64, size: [f32; 2]) -> &mut Feed {
        if self.vm.host.screens.meter.count(seconds) {
            let rate = self.vm.host.screens.meter.rate;
            self.vm
                .set_global("ConsoleWorld::FrameRate", format!("{rate:.2} fps"));
            let time = format!("{:.2}", 1000. / rate);
            self.vm.set_global("ConsoleWorld::msecsPerFrame", time);
        }
        self.set_mode();
        // As large as fits. A wider window shows a wider page.
        self.scales = [USUAL, self.hud_size()]
            .map(|least| (size[0] / least[0] as f32).min(size[1] / least[1] as f32));
        let pages = self
            .scales
            .map(|scale| size.map(|n| (n / scale).round() as i32));
        screen::set_sizes(&mut self.vm.host, pages);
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
        let aim = match screen::needs_world(&self.vm.host) {
            true => self.look(),
            false => None,
        };
        let has_world = screen::shows_world(&self.vm.host);
        if let (Some(aim), Some((_, scene))) = (aim.filter(|_| has_world), &self.scene) {
            let area = [0., 0., size[0], size[1]];
            scene.draw(&mut self.feed, aim.eye, aim.wide, area);
        }
        let eye = aim.as_ref().map(|aim| aim.eye);
        sounds::listen(&mut self.vm, eye, &mut self.feed.speaker);
        let scale = self.scale();
        let (vm, art, feed) = (&mut self.vm, &mut self.art, &mut self.feed);
        let windows = screen::draw(vm, art, feed, scale, aim);
        self.feed.close_view(0);
        if let Some((_, scene)) = &mut self.scene {
            scene.fill_windows(&mut self.vm, &mut self.feed, windows, aim);
        }
        self.feed.capture_mouse = !self.vm.host.screens.shows_cursor;
        self.feed.quit = self.vm.host.screens.wants_to_quit;
        &mut self.feed
    }
}
