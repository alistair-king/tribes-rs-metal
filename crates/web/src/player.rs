//! The game on a canvas. The page tells what the player presses, and plays what
//! is to be heard.
use crate::{is_first, keys, screen::Screen, worker::told, GAME, USER};
use std::{
    io,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
use tribes_engine::{
    boot, disk,
    first::program::{self, Program},
    play::Play,
    prefs,
};
use tribes_frame::{
    speaker::{Music, Speaker},
    Event, Game, Kind, Platform,
};
use tribes_gpu::wgpu::web_sys::OffscreenCanvas;
use wasm_bindgen::prelude::*;

struct Browser;
impl Platform for Browser {
    fn local_time(&self, time: SystemTime) -> Option<String> {
        let since = time.duration_since(UNIX_EPOCH).ok()?;
        let date = js_sys::Date::new(&(since.as_millis() as f64).into());
        let hour = date.get_hours();
        Some(format!(
            "{:02}/{:02}/{} {:02}:{:02}:{:02} {}",
            date.get_month() + 1,
            date.get_date(),
            date.get_full_year(),
            (hour + 11) % 12 + 1,
            date.get_minutes(),
            date.get_seconds(),
            if hour < 12 { "AM" } else { "PM" },
        ))
    }
}

const SETTINGS: &str = "base/prefs/clientPrefs.cs";
const SAVE: &str = r#"if (!isPlayingDemo()) export("$pref::*", "prefs/ClientPrefs.cs", false);"#;

enum Running {
    First(Box<Program>),
    Second(Box<Play>),
}
impl Running {
    fn game(&mut self) -> &mut dyn Game {
        match self {
            Self::First(program) => &mut **program,
            Self::Second(play) => &mut **play,
        }
    }
}
/// `options` are the same as on a Mac, where `-1` starts the first game.
/// `recording` is the path of one to watch.
fn start(options: &[String], recording: Option<&Path>) -> io::Result<Running> {
    let (game, user) = (Path::new(GAME), Path::new(USER));
    if is_first() {
        let options: Vec<_> = options.iter().map(String::as_str).collect();
        let mut program = Program::start(game, user, &options)?;
        program.vm.platform = &Browser;
        if let Some(name) = recording.and_then(Path::file_stem) {
            program.watch(&name.to_string_lossy());
        }
        return Ok(Running::First(program.into()));
    }
    let mut vm = boot::boot(&Browser, game, user, &boot::complete(options))?;
    if let Some(file) = recording {
        vm.watch(file);
    }
    Ok(Running::Second(Play::new(vm).into()))
}
/// What `hud` of `Player` takes the numbers of.
#[wasm_bindgen]
pub fn hud_sizes() -> Vec<String> {
    program::hud_sizes().into()
}

/// The licence of the game, if the player has not accepted it yet, as a text of
/// Windows. The first game never asked.
#[wasm_bindgen]
pub fn licence() -> Result<Option<Vec<u8>>, JsError> {
    if is_first() {
        return Ok(None);
    }
    let settings = prefs::read(&Path::new(USER).join(SETTINGS)).map_err(told)?;
    if prefs::has_accepted(&settings) {
        return Ok(None);
    }
    let text = disk::read(&Path::new(GAME).join("base/EULA.txt"));
    Ok(Some(text.map_err(told)?))
}
#[wasm_bindgen]
pub fn accept_licence() -> Result<(), JsError> {
    let file = Path::new(USER).join(SETTINGS);
    let settings = prefs::read(&file).map_err(told)?;
    prefs::accept(&file, settings).map_err(told)
}

#[wasm_bindgen]
pub struct Player {
    running: Running,
    screen: Screen,
    size: [f32; 2],
    /// Of the last picture.
    speaker: Speaker,
    captures: bool,
    quits: bool,
}
#[wasm_bindgen]
impl Player {
    pub async fn open(
        canvas: OffscreenCanvas,
        options: Vec<String>,
        recording: Option<String>,
    ) -> Result<Player, JsError> {
        // Without WebGPU there is no need to load anything.
        let screen = Screen::open(canvas).await.map_err(|e| JsError::new(&e))?;
        let running = start(&options, recording.as_ref().map(Path::new));
        Ok(Self {
            running: running.map_err(told)?,
            screen,
            size: [1.; 2],
            speaker: Speaker::default(),
            captures: false,
            quits: false,
        })
    }
    /// Let the game go on and draw it. `seconds` have passed since the last time.
    pub fn frame(&mut self, seconds: f64, width: u32, height: u32) {
        self.size = [width as f32, height as f32];
        let feed = self.running.game().frame(seconds, self.size);
        self.captures = feed.capture_mouse;
        self.quits = feed.quit;
        // Files come only once. The rest stays with the engine.
        let speaker = &mut feed.speaker;
        self.speaker = Speaker {
            voices: speaker.voices.clone(),
            echo: speaker.echo,
            music: Music {
                track: std::mem::take(&mut speaker.music.track),
                ..speaker.music
            },
            new_clips: std::mem::take(&mut speaker.new_clips),
        };
        self.screen.draw(feed, [width, height]);
    }
    /// The mouse turns the view, so its pointer has to go.
    pub fn captures(&self) -> bool {
        self.captures
    }
    pub fn quits(&self) -> bool {
        self.quits
    }

    /// Number, clip, whether it is endless, seconds since the start, gain and
    /// pan of each voice.
    pub fn voices(&self) -> Vec<f64> {
        let voices = self.speaker.voices.iter().flat_map(|v| {
            let [since, gain, pan] = [v.since, v.gain, v.pan].map(f64::from);
            [
                v.id.into(),
                v.clip.into(),
                v.endless.into(),
                since,
                gain,
                pan,
            ]
        });
        voices.collect()
    }
    /// Water, stone and hall.
    pub fn echo(&self) -> Vec<f32> {
        let echo = self.speaker.echo;
        vec![echo.water, echo.stone, echo.hall]
    }
    /// Number and volume.
    pub fn music(&self) -> Vec<f64> {
        let music = &self.speaker.music;
        vec![music.id.into(), music.volume.into()]
    }
    /// The file of the music, or nothing if it is known.
    pub fn track(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.speaker.music.track)
    }
    /// A sound that is new since the last picture, or nothing after the last one.
    pub fn new_clip(&mut self) -> Option<Clip> {
        let clip = self.speaker.new_clips.pop()?;
        Some(Clip {
            id: clip.id,
            wav: clip.wav,
        })
    }

    pub fn key(&mut self, code: &str, down: bool, modifiers: u32) {
        // Any number will do that no other key has.
        let number = code.bytes().fold(0, |sum: u32, byte| {
            sum.wrapping_mul(31).wrapping_add(byte.into())
        });
        let name = keys::name(code).unwrap_or_default();
        self.tell(Event {
            name,
            code: number,
            down: down.into(),
            modifiers,
            ..event(Kind::Key)
        });
    }
    pub fn text(&mut self, code: u32) {
        self.tell(Event {
            code,
            ..event(Kind::Text)
        });
    }
    /// Left is 0, right 1 and the middle 2.
    pub fn button(&mut self, code: u32, down: bool, modifiers: u32) {
        self.tell(Event {
            code,
            down: down.into(),
            modifiers,
            ..event(Kind::Button)
        });
    }
    /// The mouse turned the view.
    pub fn turn(&mut self, x: f32, y: f32) {
        self.tell(Event {
            code: 1,
            x,
            y,
            ..event(Kind::Motion)
        });
    }
    /// The pointer is at a place, from 0 to 1.
    pub fn point(&mut self, x: f32, y: f32) {
        let [width, height] = self.size;
        self.tell(Event {
            x: x * width,
            y: y * height,
            ..event(Kind::Motion)
        });
    }
    pub fn wheel(&mut self, up: f32) {
        self.tell(Event {
            y: up,
            ..event(Kind::Wheel)
        });
    }
    /// Let go of everything.
    pub fn release(&mut self) {
        self.tell(event(Kind::Focus));
    }
    /// How large the display of the first game is, as one of `hud_sizes`.
    pub fn hud(&mut self, code: u32) {
        self.tell(Event {
            code,
            ..event(Kind::Choice)
        });
    }
    pub fn music_ended(&mut self) {
        self.tell(event(Kind::MusicEnd));
    }

    /// Save all settings, as scripts do when the game quits. A page may close
    /// without a word. What a recording has set isn't the player's.
    pub fn save(&mut self) {
        match &mut self.running {
            Running::First(program) => program.save(),
            Running::Second(play) => {
                play.ask(SAVE);
            }
        }
    }
    pub fn close(self) {
        match self.running {
            Running::First(program) => program.close(),
            Running::Second(play) => {
                play.close();
            }
        }
    }

    pub fn is_lost(&self) -> bool {
        self.screen.is_lost()
    }
    pub async fn restore(&mut self) -> Result<(), JsError> {
        let restored = self.screen.restore().await;
        match &mut self.running {
            Running::First(program) => program.reload(),
            Running::Second(play) => play.reload(),
        }
        restored.map_err(|e| JsError::new(&e))
    }
    /// Run a script, as the console does.
    pub fn ask(&mut self, script: &str) -> String {
        match &mut self.running {
            Running::First(program) => program.vm.eval_text(script).to_string(),
            Running::Second(play) => play.ask(script),
        }
    }
}
impl Player {
    fn tell(&mut self, event: Event) {
        self.running.game().event(event);
    }
}
fn event(kind: Kind) -> Event {
    Event {
        kind,
        name: "",
        code: 0,
        down: 0,
        modifiers: 0,
        x: 0.,
        y: 0.,
    }
}

/// A whole WAV file.
#[wasm_bindgen(getter_with_clone)]
pub struct Clip {
    pub id: u32,
    pub wav: Vec<u8>,
}
