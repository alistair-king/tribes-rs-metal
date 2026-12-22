//! In-match MessageHud dialog. Its scripts own focus, layout and submission.
use super::*;
const HUD: u32 = 10;
const FRAME: u32 = 11;
const LABEL: u32 = 12;
const EDIT: u32 = 13;
const CANVAS: u32 = 14;

struct Dialog {
    visible: bool,
    label: String,
    caption: Style,
    draft: String,
    sent: Option<String>,
    team: bool,
}
impl Native for Dialog {
    fn call_method(
        &mut self,
        id: u32,
        name: &str,
        args: &[Val],
        fields: &mut Fields,
    ) -> Result<Val, String> {
        if let (LABEL, "setvalue", [v]) = (id, name, args) {
            self.label = v.text()?;
            let w = self.caption.face.advance_width(&self.label);
            fields.put(LABEL, "extent", Text(format!("{w} {}", self.caption.size)));
            return Ok(Empty);
        }
        self.call(Some(id), name, args)
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (Some(HUD), "isvisible", []) => return Ok(Num(self.visible as u8 as f32)),
            (Some(HUD), "setvisible", [v]) => self.visible = v.truth(),
            (Some(size::VOTE | size::VOICE), "isvisible", []) => return Ok(Num(0.)),
            (Some(CANVAS), "pushdialog" | "popdialog", [Object(HUD)])
            | (None, "deactivatekeyboard" | "activatekeyboard", [])
            | (Some(EDIT), "makefirstresponder", [_]) => {}
            (Some(EDIT), "getvalue", []) => return Ok(Text(self.draft.clone())),
            (Some(EDIT), "setvalue", [v]) => self.draft = v.text()?,
            (None, "commandtoserver", [Text(cmd), Text(text)])
                if cmd.eq_ignore_ascii_case("MessageSent")
                    || cmd.eq_ignore_ascii_case("TeamMessageSent") =>
            {
                self.team = cmd.eq_ignore_ascii_case("TeamMessageSent");
                self.sent = Some(text.clone())
            }
            _ => return Err(format!("unsupported MessageHud call {id:?} {name}")),
        }
        Ok(Empty)
    }
}

pub(super) struct Editor {
    state: Dialog,
    toggle: Program,
    team_toggle: Program,
    team_key: u8,
    submit: Program,
    cancel: Program,
    key: u8,
    limit: usize,
    capacity: usize,
    history: VecDeque<String>,
    selection: usize,
    unsent: String,
    style: Style,
    cursor: [u8; 3],
    height: usize,
}
impl Editor {
    pub(super) fn read(
        inv: &crate::Inventory,
        profiles: &[&str],
        fields: &mut Fields,
    ) -> Result<Self, String> {
        let files = &inv.resources;
        // AppKit delivers keyboard events without Windows DirectInput.
        fields.global("$enableDirectInput", Num(0.));
        let source = String::from_utf8_lossy(&files["gui/huddlgs.gui"]);
        let gui = crate::script::lex(&source)?;
        let mut objects = size::OBJECTS.to_vec();
        for (name, id, class) in [
            ("MessageHud", HUD, "GuiControl"),
            ("MessageHud_Frame", FRAME, "ShellFieldCtrl"),
            ("MessageHud_Text", LABEL, "GuiTextCtrl"),
            ("MessageHud_Edit", EDIT, "GuiTextEditCtrl"),
        ] {
            objects.push((name, id, name));
            let control = gui_fields(&gui, class, name)?;
            for k in ["position", "extent"] {
                fields.put(id, k, Text(control(k)?.into()));
            }
        }
        objects.push(("Canvas", CANVAS, "GuiCanvas"));
        let frame = gui_fields(&gui, "ShellFieldCtrl", "MessageHud_Frame")?;
        let height = pair(frame("extent")?)?[1];
        let label = gui_fields(&gui, "GuiTextCtrl", "MessageHud_Text")?;
        let edit = gui_fields(&gui, "GuiTextEditCtrl", "MessageHud_Edit")?;
        if !(17..=128).contains(&height)
            || frame("profile")? != "GuiChatBackProfile"
            || edit("altCommand")? != "$ThisControl.eval();"
            || edit("escapeCommand")? != "MessageHud_Edit.onEscape();"
        {
            return Err("unexpected MessageHud controls".into());
        }
        let profile = edit("profile")?;
        let cursor = rgb(gui_fields(profiles, "GuiControlProfile", profile)?(
            "cursorColor",
        )?)?;
        let defaults = String::from_utf8_lossy(&files["scripts/controldefaults.cs"]);
        let bindings = crate::script::lex(&defaults)?;
        let binding = |name: &str| -> Result<u8, String> {
            Ok(bindings
                .windows(10)
                .rev()
                .find(|w| {
                    w[..6] == ["moveMap", ".", "bind", "(", "keyboard", ","]
                        && w[7] == ","
                        && w[8].eq_ignore_ascii_case(name)
                        && w[9] == ")"
                })
                .map(|w| w[6].trim_matches('"'))
                .filter(|s| s.len() == 1)
                .ok_or("missing chat key")?
                .as_bytes()[0])
        };
        let mut defs = Definitions::default();
        defs.selected_callbacks(
            &String::from_utf8_lossy(&files["scripts/hud.cs"]),
            &[
                "ToggleMessageHud",
                "TeamMessageHud",
                "MessageHud::open",
                "MessageHud::close",
                "MessageHud::toggleState",
                "MessageHud_Edit::eval",
                "MessageHud_Edit::onEscape",
            ],
        )?;
        let link = |entry| Program::objects(&defs, entry, &objects);
        Ok(Self {
            state: Dialog {
                visible: false,
                label: String::new(),
                draft: String::new(),
                sent: None,
                team: false,
                caption: Style::read(files, profiles, label("profile")?)?,
            },
            toggle: link("ToggleMessageHud")?,
            submit: link("MessageHud_Edit::eval")?,
            cancel: link("MessageHud_Edit::onEscape")?,
            key: binding("ToggleMessageHud")?,
            team_key: binding("TeamMessageHud")?,
            team_toggle: link("TeamMessageHud")?,
            capacity: edit("historySize")?
                .parse()
                .map_err(|_| "invalid chat history size")?,
            history: VecDeque::new(),
            selection: 0,
            unsent: String::new(),
            limit: edit("maxLength")?
                .parse()
                .map_err(|_| "invalid chat limit")?,
            style: Style::read(files, profiles, profile)?,
            cursor,
            height,
        })
    }
}

impl Chat {
    pub fn team_key(&self) -> u8 {
        self.editor.team_key
    }
    pub fn team_message(&self) -> bool {
        self.editor.state.team
    }
    pub fn chat_input(&self) -> (u8, bool) {
        (self.editor.key, self.editor.state.visible)
    }
    pub fn key(&mut self, key: &str) -> Result<Option<String>, String> {
        let e = &mut self.editor;
        if !e.state.visible {
            let program = if key.as_bytes().eq_ignore_ascii_case(&[e.key]) {
                &e.toggle
            } else if key.as_bytes().eq_ignore_ascii_case(&[e.team_key]) {
                &e.team_toggle
            } else {
                return Ok(None);
            };
            e.selection = e.history.len();
            e.unsent.clear();
            program.run(&mut e.state, &mut self.fields, &[Num(1.)])?;
        } else {
            match key {
                "\u{f700}" | "\u{f701}" => {
                    if e.selection == e.history.len() {
                        e.unsent.clone_from(&e.state.draft);
                    }
                    if key == "\u{f700}" {
                        e.selection = e.selection.saturating_sub(1);
                    } else {
                        e.selection = (e.selection + 1).min(e.history.len());
                    }
                    e.state
                        .draft
                        .clone_from(e.history.get(e.selection).unwrap_or(&e.unsent));
                }
                "\r" | "\n" => {
                    e.submit
                        .run(&mut e.state, &mut self.fields, &[Object(EDIT)])?;
                }
                "\u{1b}" => {
                    e.cancel
                        .run(&mut e.state, &mut self.fields, &[Object(EDIT)])?;
                }
                "\u{7f}" | "\u{8}" => {
                    e.state.draft.pop();
                }
                _ => {
                    let left = e.limit.saturating_sub(e.state.draft.chars().count());
                    e.state
                        .draft
                        .extend(key.chars().filter(|c| !c.is_control()).take(left));
                }
            }
        }
        self.width = 0;
        let sent = e.state.sent.take();
        if let Some(text) = &sent {
            e.history.push_back(text.clone());
            if e.history.len() > e.capacity {
                e.history.pop_front();
            }
        }
        Ok(sent)
    }
    pub(super) fn draw_editor(&mut self, width: usize, h: usize) {
        let e = &self.editor;
        if !e.state.visible {
            return;
        }
        let pos = |id| {
            self.fields
                .get(id, "position")
                .and_then(|v| pair(&v.text().ok()?).ok())
        };
        let Some([_, y]) = pos(FRAME) else { return };
        let Some(top) = y
            .checked_sub(self.origin[1])
            .filter(|t| *t >= h && *t <= h + 128)
        else {
            return;
        };
        self.pixels.resize(width * (top + e.height) * 4, 0);
        let (chat, entry) = self.pixels.split_at_mut(top * width * 4);
        for y in 0..e.height {
            let row = if y < 8 {
                y
            } else if y >= e.height - 8 {
                h - (e.height - y)
            } else {
                h / 2
            };
            // Sample the frame before drawing any chat text.
            entry[y * width * 4..(y + 1) * width * 4]
                .copy_from_slice(&chat[row * width * 4..(row + 1) * width * 4]);
        }
        let Some([lx, ly]) = pos(LABEL) else { return };
        let Some([x, y]) = pos(EDIT) else { return };
        if y >= e.height || ly >= e.height || x.saturating_add(lx) >= width {
            return;
        }
        let caption = &e.state.caption;
        caption.face.draw(
            entry,
            width,
            [lx, ly, width - lx, e.height - ly],
            &e.state.label,
            caption.color,
            0,
        );
        let mut text = e.state.draft.as_str();
        let available = width - x - lx;
        while !text.is_empty() && e.style.face.advance_width(text) >= available {
            text = &text[text.chars().next().unwrap().len_utf8()..];
        }
        e.style.face.draw(
            entry,
            width,
            [x, y, available, e.height - y],
            text,
            e.style.color,
            0,
        );
        let cx = x + e.style.face.advance_width(text);
        for row in y..(y + e.style.size as usize).min(e.height) {
            let p = 4 * (row * width + cx);
            entry[p..p + 3].copy_from_slice(&e.cursor);
            entry[p + 3] = 255;
        }
    }
}
