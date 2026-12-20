//! Original flag-toss client controls. Timers run independently of the server.
use super::*;
const HUD: u32 = 1;
const BAR: u32 = 2;
const STYLE: u32 = 3;
const OBJECTS: [(&str, u32, &str); 3] = [
    ("objectiveHud", HUD, "GuiControl"),
    ("TR2_ThrowStrength", BAR, "GuiProgressCtrl"),
    ("TR2StrengthBar", STYLE, "GuiControlProfile"),
];
#[derive(Clone, Default)]
struct Host {
    events: Events,
    visible: bool,
    level: f32,
    rect: [f32; 4],
    commands: Vec<String>,
}
impl Native for Host {
    fn lookup(&self, k: &str) -> Result<Val, String> {
        match k {
            "$tr2fgauge::hidethread" | "$tr2hidegaugethread" | "$tr2fgaugethread" => Ok(Empty),
            "guiprogressctrl" | "tr2_throwstrength" => Ok(Text(k.into())),
            _ => Err(format!("missing flag gauge symbol {k}")),
        }
    }
    fn create(&mut self, class: Val, fields: BTreeMap<&str, Val>) -> Result<Val, String> {
        if !class.text()?.eq_ignore_ascii_case("GuiProgressCtrl")
            || !fields
                .get("__name")
                .ok_or("unnamed flag control")?
                .text()?
                .eq_ignore_ascii_case("TR2_ThrowStrength")
        {
            return Err("unexpected flag control".into());
        }
        for (key, expected) in [
            ("horizsizing", "center"),
            ("vertsizing", "relative"),
            ("profile", "TR2StrengthBar"),
        ] {
            if !fields
                .get(key)
                .ok_or_else(|| format!("missing {key}"))?
                .text()?
                .eq_ignore_ascii_case(expected)
            {
                return Err(format!("unsupported gauge {key}"));
            }
        }
        let pair = |key| {
            crate::interior::vector(&fields.get(key).ok_or("missing control size")?.text()?)
                .map_err(|_| "invalid control size".to_string())
        };
        let [x, y] = pair("position")?;
        let [w, h] = pair("extent")?;
        if ![w, h].iter().all(|v| (1. ..=4096.).contains(v)) {
            return Err("invalid gauge dimensions".into());
        }
        self.rect = [x, y, w, h];
        Ok(Object(BAR))
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (None, "isobject", [_]) => return Ok(Num(u8::from(self.rect[2] > 0.) as f32)),
            (Some(BAR), "setvisible", [v]) => self.visible = v.truth(),
            (Some(BAR), "getvalue", []) => return Ok(Num(self.level)),
            (Some(BAR), "setvalue", [v]) => self.level = v.number()?.clamp(0., 1.),
            (None, "commandtoserver", [Text(cmd)]) => self.commands.push(cmd.to_lowercase()),
            (None, "cancel", [handle]) => return self.events.cancel(handle),
            (None, "iseventpending", [v]) => {
                return Ok(Num(u8::from(self.events.is_pending(v)?) as f32))
            }
            (None, "schedule", [ms, Num(0.), Text(method), args @ ..]) => {
                let event = match (method.to_lowercase().as_str(), args) {
                    ("doflaggauge", [Num(1.)]) => Action::ChargeGauge,
                    ("hideflaggauge", []) => Action::HideGauge,
                    _ => return Err(format!("unknown gauge timer {method}")),
                };
                return self.events.schedule(ms.number()?, event);
            }
            _ => return Err(format!("unknown gauge call {id:?}.{name} {args:?}")),
        }
        Ok(Empty)
    }
}
struct Programs {
    key: Program,
    charge: Program,
    hide: Program,
    grab: Program,
    drop: Program,
}
#[derive(Clone)]
pub(super) struct Gauge {
    programs: Arc<Programs>,
    host: Host,
    fields: Fields,
}
impl Gauge {
    pub fn read(defs: &Definitions) -> Result<Self, String> {
        let mut host = Host::default();
        let mut fields = Fields::default();
        fields.put(HUD, "gameType", Text("TR2Game".into()));
        let load = |name| Program::objects(defs, name, &OBJECTS);
        for name in ["__gauge", "createFlagTossGauge"] {
            Program::load(defs, name)?.run(&mut host, &mut fields, &[])?;
        }
        let programs = Arc::new(Programs {
            key: load("throwFlag")?,
            charge: load("doFlagGauge")?,
            hide: load("hideFlagGauge")?,
            grab: load("flagTossHandleGrab")?,
            drop: load("flagTossHandleDrop")?,
        });
        Ok(Self {
            programs,
            host,
            fields,
        })
    }
    pub fn message(&mut self, h: &Inventory) -> Result<(), String> {
        for (name, args) in &h.hud {
            if name != "messageclient" {
                continue;
            }
            let [Object(CLIENT), Text(tag), ..] = args.as_slice() else {
                continue;
            };
            let (p, count) = match tag.to_lowercase().as_str() {
                "msgtr2flagtaken" => (&self.programs.grab, 6),
                "msgtr2flagdropped" => (&self.programs.drop, 4),
                _ => continue,
            };
            p.run(
                &mut self.host,
                &mut self.fields,
                args.get(1..=count).ok_or("short flag message")?,
            )?;
        }
        Ok(())
    }
    pub fn key(&mut self, down: bool) -> Result<Vec<String>, String> {
        self.programs.key.run(
            &mut self.host,
            &mut self.fields,
            &[Num(u8::from(down) as f32)],
        )?;
        Ok(std::mem::take(&mut self.host.commands))
    }
    pub fn advance(&mut self, mut ms: u32) -> Result<(), String> {
        while ms > 0 {
            let dt = self.host.events.remaining().unwrap_or(ms).min(ms);
            let due: Vec<_> = self.host.events.advance(dt).collect();
            ms -= dt;
            for event in due {
                match event {
                    Action::ChargeGauge => {
                        self.programs
                            .charge
                            .run(&mut self.host, &mut self.fields, &[Num(1.)])?;
                    }
                    Action::HideGauge => {
                        self.programs
                            .hide
                            .run(&mut self.host, &mut self.fields, &[])?;
                    }
                    _ => return Err("invalid gauge event".into()),
                }
            }
        }
        Ok(())
    }
    pub fn frame(&self, height: f32) -> [f32; 5] {
        let [_, y, w, h] = self.host.rect;
        [
            w,
            y / height,
            h / height,
            u8::from(self.fields.get(STYLE, "border").is_some_and(Val::truth)) as f32,
            if self.host.visible {
                self.host.level
            } else {
                -1.
            },
        ]
    }
}

#[test]
#[ignore = "requires the local base game installer"]
fn tr2_client_gauge_timers() {
    let mut files = super::super::files(std::path::Path::new(crate::INSTALLER)).unwrap();
    let source = files.get_mut("scripts/tr2flagtoss.cs").unwrap();
    let key = b"$TR2FGauge::Increase = 0.01";
    let i = source.windows(key.len()).position(|s| s == key).unwrap();
    source[i + key.len() - 1] = b'2';
    let defs = super::super::load(&files).unwrap();
    let mut gauge = Gauge::read(&defs).unwrap();
    let scene =
        super::super::mission::Scene::read(&files["missions/treasureisland.mis"], 1).unwrap();
    let (mut h, mut f) = run(&defs, 1, 5000, None, false, None, Some(scene)).unwrap();
    super::flag::touch(&defs, &mut h, &mut f).unwrap();
    gauge.message(&h).unwrap();
    assert_eq!(gauge.key(true).unwrap(), ["startflagthrowcount"]);
    gauge.advance(11).unwrap();
    assert_eq!(gauge.host.level, 0.02);
    gauge.advance(1).unwrap();
    assert_eq!(gauge.host.level, 0.04);
    assert_eq!(
        gauge.key(false).unwrap(),
        ["endflagthrowcount", "throwflag"]
    );
    assert!(!gauge.host.visible);
    gauge.key(true).unwrap();
    gauge.advance(2499).unwrap();
    assert!(gauge.host.visible);
    gauge.advance(1).unwrap();
    assert!(!gauge.host.visible);
    assert_eq!(gauge.key(false).unwrap(), ["endflagthrowcount"]);
}
