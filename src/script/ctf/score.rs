use super::*;
pub(in crate::script) mod panel;
const SCREEN: u32 = 1;
const CONTENT: u32 = 2;
const HEADER: u32 = 3;
const SUBHEADER: u32 = 4;
const FIELD: u32 = 5;
const HEADER_FIELD: u32 = 6;
#[derive(Default)]
struct Client {
    rows: Vec<BTreeMap<String, Val>>,
    head: String,
    sub: String,
}
impl Native for Client {
    fn lookup(&self, key: &str) -> Result<Val, String> {
        match key {
            "guimltextctrl" => Ok(Text(key.into())),
            _ => Err(format!("unknown score symbol {key}")),
        }
    }
    fn field(&self, obj: &Val, key: &str) -> Result<Val, String> {
        match (obj, key) {
            (Object(SCREEN), "count") => Ok(Empty),
            _ => Err(format!("unknown score field {obj:?} {key}")),
        }
    }
    fn create(&mut self, class: Val, fields: BTreeMap<&str, Val>) -> Result<Val, String> {
        if !class.text()?.eq_ignore_ascii_case("GuiMLTextCtrl") || self.rows.len() >= 128 {
            return Err("invalid score row".into());
        }
        self.rows
            .push(fields.into_iter().map(|(k, v)| (k.into(), v)).collect());
        Ok(Object(100 + self.rows.len() as u32))
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (None, "detag", [v]) => return Ok(v.clone()),
            (Some(HEADER), "setvalue", [v]) => self.head = v.text()?,
            (Some(SUBHEADER), "setvalue", [v]) => self.sub = v.text()?,
            (Some(HEADER_FIELD), "setvisible", [_])
            | (Some(FIELD | CONTENT), "resize", [_, _, _, _]) => {}
            _ => return Err(format!("unknown score client call {id:?}.{name} {args:?}")),
        }
        Ok(Empty)
    }
}
pub(in crate::script) fn expand(template: &Val, values: &[Val]) -> Result<Val, String> {
    let mut text = String::new();
    let source = template.text()?;
    let mut iter = source.chars().peekable();
    while let Some(c) = iter.next() {
        if c == '%' {
            if let Some(i) = iter.peek().and_then(|c| c.to_digit(10)).filter(|i| *i > 0) {
                if let Some(v) = values.get(i as usize - 1) {
                    text.push_str(&v.text()?);
                    iter.next();
                    continue;
                }
            }
        }
        text.push(c);
    }
    Ok(Text(text))
}

struct Callbacks {
    layout: panel::Layout,
    load: Program,
    row: Program,
    head: Program,
    sub: Program,
    show: Program,
    hide: Program,
    update: Program,
    toggle: Program,
}
#[derive(Clone)]
pub(in crate::script) struct Board {
    callbacks: Arc<Callbacks>,
    pub open: bool,
    pub pixels: Arc<Vec<u8>>,
    pub updates: u32,
}
#[derive(Default)]
struct Toggle(Option<Val>);
impl Native for Toggle {
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (None, "togglecursorhuds", [tag]) => {
                self.0 = Some(tag.clone());
                Ok(Empty)
            }
            _ => Err(format!("unknown score input {name}")),
        }
    }
}
impl Board {
    pub fn new(defs: &Definitions, files: &BTreeMap<String, Vec<u8>>) -> Result<Self, String> {
        Self::with_objects(
            defs,
            files,
            &[
                ("Game", GAME, "CTFGame DefaultGame"),
                ("MissionGroup", ROOT, "SimGroup"),
            ],
        )
    }
    pub(in crate::script) fn with_objects(
        defs: &Definitions,
        files: &BTreeMap<String, Vec<u8>>,
        objects: &[(&str, u32, &str)],
    ) -> Result<Self, String> {
        let link = |name| {
            Program::objects_with_deferred(
                defs,
                name,
                objects,
                &[
                    "inventoryscreen::updatehud",
                    "vehiclehud::updatehud",
                    ".formattime",
                ],
            )
        };
        let client = |name| {
            Program::objects(
                defs,
                name,
                &[
                    ("ScoreScreen", SCREEN, "GuiControl"),
                    ("ScoreContent", CONTENT, "GuiControl"),
                    ("ScoreParent", 7, "ShellPaneCtrl"),
                    ("ScoreHeaderText", HEADER, "GuiMLTextCtrl"),
                    ("ScoreSubheaderText", SUBHEADER, "GuiMLTextCtrl"),
                    ("ScoreField", FIELD, "ShellFieldCtrl"),
                    ("ScoreHeaderField", HEADER_FIELD, "ShellFieldCtrl"),
                ],
            )
        };
        Ok(Self {
            pixels: Default::default(),
            callbacks: Arc::new(Callbacks {
                layout: panel::Layout::read(files)?,
                load: client("ScoreScreen::loadHud")?,
                row: client("ScoreScreen::addLine")?,
                head: client("setScoreHudHeader")?,
                sub: client("setScoreHudSubheader")?,
                show: link("serverCmdShowHud")?,
                hide: link("serverCmdHideHud")?,
                update: link("updateScoreHudThread")?,
                toggle: link("toggleScoreScreen")?,
            }),
            open: false,
            updates: 0,
        })
    }
    pub fn close(&mut self) {
        self.open = false;
    }
    pub(in crate::script) fn request(
        &self,
        host: &mut dyn Native,
        fields: &mut Fields,
        client: u32,
    ) -> Result<(), String> {
        let mut input = Toggle::default();
        self.callbacks
            .toggle
            .run(&mut input, &mut Fields::default(), &[Num(1.)])?;
        let Some(tag) = input.0 else { return Ok(()) };
        let p = if self.open {
            &self.callbacks.hide
        } else {
            &self.callbacks.show
        };
        p.run(host, fields, &[Object(client), tag])?;
        Ok(())
    }
    pub(super) fn toggle(&mut self, h: &mut Host, f: &mut Fields) -> Result<(), String> {
        let start = h.requests.len();
        self.request(h, f, CLIENT)?;
        self.consume(h, start)
    }
    pub(super) fn refresh(&mut self, h: &mut Host, f: &mut Fields) -> Result<(), String> {
        let start = h.requests.len();
        self.callbacks
            .update
            .run(h, f, &[Object(CLIENT), Text("scoreScreen".into())])?;
        self.consume(h, start)
    }
    fn consume(&mut self, h: &mut Host, start: usize) -> Result<(), String> {
        let packets = h.requests.drain(start..).filter_map(|(_, _, mut packet)| {
            if packet.first() != Some(&Object(CLIENT)) {
                return None;
            }
            packet.remove(0);
            Some(packet)
        });
        self.receive(packets)
    }
    pub(in crate::script) fn receive(
        &mut self,
        packets: impl Iterator<Item = Vec<Val>>,
    ) -> Result<(), String> {
        let mut client = Client::default();
        let mut f = Fields::default();
        let cb = &self.callbacks;
        cb.load.run(
            &mut client,
            &mut f,
            &[Object(SCREEN), Text("scoreScreen".into())],
        )?;
        for packet in packets {
            let [Text(key), msg, args @ ..] = packet.as_slice() else {
                continue;
            };
            match (key.to_ascii_lowercase().as_str(), args) {
                ("openhud", _) => self.open = true,
                ("closehud", _) => self.open = false,
                (k @ ("setscorehudheader" | "setscorehudsubheader"), [template, values @ ..]) => {
                    let p = if k == "setscorehudheader" {
                        &cb.head
                    } else {
                        &cb.sub
                    };
                    p.run(
                        &mut client,
                        &mut f,
                        &[Text(key.clone()), msg.clone(), expand(template, values)?],
                    )?;
                }
                ("setlinehud", [tag, index, template, values @ ..]) => {
                    cb.row.run(
                        &mut client,
                        &mut f,
                        &[Object(SCREEN), tag.clone(), index.clone(), Empty],
                    )?;
                    client
                        .rows
                        .last_mut()
                        .ok_or("missing score row")?
                        .insert("text".into(), expand(template, values)?);
                }
                ("clearhud", _) => {
                    self.pixels = Arc::new(cb.layout.draw(client)?);
                    self.updates = self.updates.wrapping_add(1);
                    return Ok(());
                }
                _ => {}
            }
        }
        Ok(())
    }
}
