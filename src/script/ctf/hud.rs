//! Client-side objective controls created by the selected mode's HUD script.
use super::*;
pub(in crate::script) mod panel;
const HUD: u32 = 1;
const PAGE: u32 = 2;
const CLOCK: u32 = 3;
#[derive(Clone, Default)]
struct Controls {
    handlers: BTreeMap<String, String>,
    children: Vec<u32>,
    controls: BTreeMap<u32, BTreeMap<String, Val>>,
    separators: String,
    horizontal: bool,
    clock_ms: u32,
    next: u32,
}
impl Native for Controls {
    fn lookup(&self, key: &str) -> Result<Val, String> {
        if key == "$tr2::debriefguiloaded" {
            return Ok(Empty);
        }
        if key.starts_with('$') {
            return Err(format!("unknown objective variable {key}"));
        }
        Ok(Text(key.into()))
    }
    fn field(&self, object: &Val, key: &str) -> Result<Val, String> {
        match object {
            Object(HUD) => Ok(Empty),
            Object(id) if self.controls.contains_key(id) => {
                Ok(self.controls[id].get(key).cloned().unwrap_or(Empty))
            }
            _ => Err(format!("unknown HUD object {object:?}.{key}")),
        }
    }
    fn create(&mut self, class: Val, fields: BTreeMap<&str, Val>) -> Result<Val, String> {
        if !class.text()?.eq_ignore_ascii_case("GuiTextCtrl") || self.controls.len() >= 64 {
            return Err("unsupported objective control".into());
        }
        self.next += 1;
        let id = 100 + self.next;
        self.controls.insert(
            id,
            fields
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
        );
        Ok(Object(id))
    }
    fn call(&mut self, id: Option<u32>, key: &str, args: &[Val]) -> Result<Val, String> {
        match (id, key, args) {
            (None, "addmessagecallback", [Text(tag), Text(handler)]) => {
                self.handlers
                    .insert(tag.to_ascii_lowercase(), handler.to_ascii_lowercase());
            }
            (None, "isobject", [Object(id)]) => {
                return Ok(Num(self.controls.contains_key(id) as u8 as f32))
            }
            (None, "isobject", [Empty]) => return Ok(Num(0.)),
            (None, "detag", [v]) => return Ok(v.clone()),
            (Some(CLOCK), "settime", [minutes]) => {
                self.clock_ms = (minutes.number()? * 60000.).round() as u32
            }
            (Some(HUD), "setseparators", [v]) => self.separators = v.text()?,
            (Some(HUD), "enablehorzseparator", []) => self.horizontal = true,
            (Some(HUD), "disablehorzseparator", []) => self.horizontal = false,
            (Some(HUD), "getcount", []) => return Ok(Num(self.children.len() as f32)),
            (Some(HUD), "getobject", [Num(i)]) => {
                return Ok(Object(
                    *self.children.get(*i as usize).ok_or("missing HUD child")?,
                ))
            }
            (Some(HUD), "add", [Object(id)]) if self.controls.contains_key(id) => {
                self.children.push(*id)
            }
            (Some(id), "delete", []) if self.controls.remove(&id).is_some() => {
                self.children.retain(|child| *child != id)
            }
            (Some(PAGE), "setvisible", [_]) => {}
            (Some(id), method @ ("setvalue" | "setprofile"), [value]) => {
                self.controls
                    .get_mut(&id)
                    .ok_or("missing text control")?
                    .insert(
                        if method == "setprofile" {
                            "profile"
                        } else {
                            "text"
                        }
                        .into(),
                        Text(value.text()?),
                    );
            }
            _ => return Err(format!("unknown objective operation {id:?}.{key} {args:?}")),
        }
        Ok(Empty)
    }
}
#[derive(Clone)]
pub(in crate::script) struct Hud {
    clock: Arc<panel::Clock>,
    clock_pixels: Arc<Vec<u8>>,
    reading: Option<panel::Reading>,
    replay_scores: Option<[u16; 2]>,
    layout: Option<Arc<panel::Layout>>,
    pub pixels: Arc<Vec<u8>>,
    second: Option<(Arc<panel::Layout>, Arc<Vec<u8>>)>,
    pub rect: [u32; 4],
    callbacks: Arc<BTreeMap<String, Program>>,
    state: Controls,
    fields: Fields,
}
impl Hud {
    pub(super) fn new(
        files: &BTreeMap<String, Vec<u8>>,
        defs: &Definitions,
        h: &mut Host,
        f: &mut Fields,
    ) -> Result<Self, String> {
        let mut hud = Self::client(files, false)?;
        Program::objects_with_deferred(
            defs,
            "CTFGame::clientMissionDropReady",
            &[
                ("Game", GAME, "CTFGame DefaultGame"),
                ("MissionGroup", ROOT, "SimGroup"),
            ],
            &[".setupclienthuds"],
        )?
        .run(h, f, &[Object(GAME), Object(CLIENT)])?;
        hud.deliver(h)?;
        h.requests.clear();
        // Both local players share the same objective updates. Resolve the
        // stock row order and profiles separately for each viewing team.
        let second = hud.team_layout(files, 2)?;
        hud.second = Some((Arc::new(second), Default::default()));
        let first = hud.team_layout(files, 1)?;
        hud.install(first)
    }
    fn team_layout(
        &self,
        files: &BTreeMap<String, Vec<u8>>,
        team: u8,
    ) -> Result<panel::Layout, String> {
        let mut state = self.state.clone();
        let mut fields = self.fields.clone();
        self.callbacks
            .get("msgcheckteamlines")
            .ok_or("missing team line callback")?
            .forward(
                &mut state,
                &mut fields,
                &[
                    Text("MsgCheckTeamLines".into()),
                    Text(String::new()),
                    Num(team.into()),
                ],
            )?;
        for (&id, control) in &mut state.controls {
            if let Some(position) = fields.get(id, "position") {
                control.insert("position".into(), position.clone());
            }
        }
        panel::Layout::read(files, &state)
    }
    pub(super) fn team_pixels(&self, team: u8) -> &[u8] {
        if let (2, Some((_, pixels))) = (team, &self.second) {
            return pixels;
        }
        &self.pixels
    }
    fn client(files: &BTreeMap<String, Vec<u8>>, hunters: bool) -> Result<Self, String> {
        let mut client = Definitions::default();
        let source = files
            .get("scripts/objectivehud.cs")
            .ok_or("missing objective HUD")?;
        client.selected_callbacks(
            &String::from_utf8_lossy(source),
            &[
                "setSystemClock",
                "clientReadyMSG",
                "clearObjHudMSG",
                "setupObjHud",
                "yourScoreIs",
                "huntYouHaveFlags",
                "ctfAddTeam",
                "ctfFlagTaken",
                "ctfFlagDropped",
                "ctfFlagCapped",
                "ctfFlagReturned",
                "teamScoreIs",
                "checkTeamLines",
                "swapTeamLines",
            ],
        )?;
        let mut state = Controls::default();
        let mut fields = Fields::default();
        client.register_messages(&mut state, &mut fields)?;
        let mut callbacks = BTreeMap::new();
        for (tag, name) in &state.handlers {
            if !hunters && matches!(name.as_str(), "yourscoreis" | "huntyouhaveflags") {
                continue;
            }
            let program = Program::objects(
                &client,
                name,
                &[
                    ("clockHud", CLOCK, "HudClock"),
                    ("objectiveHud", HUD, "HudScoreCtrl"),
                    ("chatPageDown", PAGE, "GuiControl"),
                ],
            )?;
            callbacks.insert(tag.clone(), program);
        }
        Ok(Self {
            callbacks: Arc::new(callbacks),
            clock: Arc::new(panel::Clock::read(files)?),
            clock_pixels: Default::default(),
            reading: None,
            replay_scores: None,
            layout: None,
            pixels: Default::default(),
            second: None,
            rect: [0; 4],
            state,
            fields,
        })
    }
    pub(in crate::script) fn hunters(
        files: &BTreeMap<String, Vec<u8>>,
        packets: &[Vec<Val>],
    ) -> Result<Self, String> {
        let mut hud = Self::client(files, true)?;
        hud.receive(packets.iter().map(Vec::as_slice), 0)?;
        let layout = panel::Layout::read(files, &hud.state)?;
        hud.install(layout)
    }
    fn install(mut self, layout: panel::Layout) -> Result<Self, String> {
        if self.state.children.is_empty() {
            return Err("missing objective controls".into());
        }
        self.rect = layout.rect;
        self.layout = Some(Arc::new(layout));
        self.draw_panels()?;
        Ok(self)
    }
    #[cfg(test)]
    pub fn clock_ms(&self) -> u32 {
        self.state.clock_ms
    }
    pub fn state_empty(&self) -> bool {
        self.state.children.is_empty()
    }
    pub fn clock_panel(&self) -> Option<([u32; 4], &[u8])> {
        self.reading
            .map(|_| (self.clock.rect, self.clock_pixels.as_slice()))
    }
    pub fn advance(&mut self, ms: u32) {
        self.state.clock_ms = self.state.clock_ms.saturating_sub(ms);
    }
    fn draw_clock(&mut self) {
        let reading = panel::Reading::countdown(self.state.clock_ms);
        if self.reading != Some(reading) {
            self.reading = Some(reading);
            self.clock_pixels = Arc::new(self.clock.draw(reading));
        }
    }
    pub(super) fn deliver(&mut self, h: &Host) -> Result<(), String> {
        let mut packets = Vec::new();
        for (_, name, args) in &h.requests {
            packets.push(match (name.as_str(), args.as_slice()) {
                ("messageclient", [Object(CLIENT), args @ ..]) => args,
                ("messageteam", [team, args @ ..]) if team.number()? == h.team as f32 => args,
                ("messageall", args) => args,
                _ => continue,
            });
        }
        self.receive(
            packets.into_iter(),
            h.timers.now_ms().saturating_sub(h.clock_sent),
        )
    }
    pub(in crate::script) fn receive<'a>(
        &mut self,
        packets: impl Iterator<Item = &'a [Val]>,
        age: u64,
    ) -> Result<(), String> {
        let mut changed = false;
        let mut sync = false;
        for packet in packets {
            if let Some(Text(key)) = packet.first() {
                if let Some(callback) = self.callbacks.get(&key.to_ascii_lowercase()) {
                    if key.eq_ignore_ascii_case("MsgSystemClock") {
                        sync = true;
                    } else {
                        changed = true;
                    }
                    callback.forward(&mut self.state, &mut self.fields, packet)?;
                }
            }
        }
        if sync {
            self.state.clock_ms = self
                .state
                .clock_ms
                .saturating_sub(age.try_into().unwrap_or(u32::MAX));
        }
        self.draw_clock();
        if changed {
            self.draw_panels()?;
        }
        Ok(())
    }
    pub(super) fn replay(&mut self, scores: [u16; 2]) -> Result<(), String> {
        if self.replay_scores == Some(scores) {
            return Ok(());
        }
        let mut packets = Vec::new();
        for (index, score) in scores.into_iter().enumerate() {
            let team = index + 1;
            if self.replay_scores.is_none() {
                // Use the mission's team labels. The live initial flag status
                // is not evidence of flag possession during the recording.
                let Some(Object(id)) = self.fields.get(HUD, &format!("teamName[{team}]")) else {
                    return Err("missing replay team label".into());
                };
                let name = self
                    .state
                    .controls
                    .get(id)
                    .and_then(|c| c.get("text"))
                    .ok_or("missing replay team name")?;
                packets.push(vec![
                    Text("MsgCTFAddTeam".into()),
                    Empty,
                    Num(team as f32),
                    name.clone(),
                    Text(String::new()),
                    Num(score.into()),
                ]);
            } else {
                packets.push(vec![
                    Text("MsgTeamScoreIs".into()),
                    Empty,
                    Num(team as f32),
                    Num(score.into()),
                ]);
            }
        }
        self.receive(packets.iter().map(Vec::as_slice), 0)?;
        self.replay_scores = Some(scores);
        Ok(())
    }
    fn draw_panels(&mut self) -> Result<(), String> {
        if let Some(layout) = &self.layout {
            self.pixels = Arc::new(layout.draw(&self.state)?);
        }
        if let Some((layout, pixels)) = &mut self.second {
            *pixels = Arc::new(layout.draw(&self.state)?);
        }
        Ok(())
    }
    #[cfg(test)]
    pub fn value(&self, key: &str) -> String {
        let Some(Object(id)) = self.fields.get(HUD, key) else {
            panic!("missing {key}")
        };
        self.state.controls[id]["text"].text().unwrap()
    }
}
