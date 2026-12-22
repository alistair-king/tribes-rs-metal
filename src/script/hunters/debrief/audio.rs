//! GUI sound references name AudioProfiles in clientaudio.cs.
use super::*;
use crate::script::Value;
use crate::settings::equipment::gui_fields;
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Button {
    Resume,
    Leave,
    Yes,
    No,
}
struct Clip {
    bytes: Vec<u8>,
    volume: f32,
}
struct Pair {
    over: Clip,
    down: Clip,
}
pub(super) struct Feedback {
    main: Pair,
    dialog: Pair,
    pub(super) hover: Option<Button>,
    pending: Option<(Button, bool)>,
}
impl Feedback {
    pub(super) fn read(inv: &Inventory) -> Result<Self, String> {
        let files = &inv.resources;
        let mut defs = Definitions::default();
        defs.client_audio(&files["scripts/clientaudio.cs"])?;
        let src = String::from_utf8_lossy(&files["gui/guiprofiles.cs"]);
        let styles = lex(&src)?;
        let clip = |sound: &str| -> Result<Clip, String> {
            let Value::Text(file) = defs.survey.field(sound, "filename")? else {
                return Err("missing button filename".into());
            };
            let Value::Text(description) = defs.survey.field(sound, "description")? else {
                return Err("missing button description".into());
            };
            let Value::Number(volume) = defs.survey.field(description, "volume")? else {
                return Err("missing GUI volume".into());
            };
            let key = format!("audio/{file}").to_ascii_lowercase();
            let bytes = files
                .get(&key)
                .ok_or_else(|| format!("missing {key}"))?
                .clone();
            Ok(Clip {
                bytes,
                volume: *volume as f32,
            })
        };
        let read = |path: &str, button: &str| -> Result<Pair, String> {
            let src = String::from_utf8_lossy(&files[path]);
            let gui = lex(&src)?;
            let field = gui_fields(&gui, "ShellBitmapButton", button)?;
            let profile = gui_fields(&styles, "GuiControlProfile", field("profile")?)?;
            Ok(Pair {
                over: clip(profile("soundButtonOver")?)?,
                down: clip(profile("soundButtonDown")?)?,
            })
        };
        Ok(Self {
            main: read("gui/debriefgui.gui", "")?,
            dialog: read("gui/messageboxdlg.gui", "MBYesNoButtonYes")?,
            hover: None,
            pending: None,
        })
    }
    pub(super) fn hover(&mut self, hit: Option<Button>) {
        if hit != self.hover {
            self.hover = hit;
            if let Some(button) = hit {
                self.pending = Some((button, false));
            }
        }
    }
    pub(super) fn down(&mut self, hit: Option<Button>) {
        self.hover = None;
        self.pending = hit.map(|button| (button, true));
    }
    pub(super) fn take(&mut self) -> Option<(&[u8], f32)> {
        let (button, pressed) = self.pending.take()?;
        let pair = match button {
            Button::Resume | Button::Leave => &self.main,
            Button::Yes | Button::No => &self.dialog,
        };
        let clip = if pressed { &pair.down } else { &pair.over };
        Some((&clip.bytes, clip.volume))
    }
}
