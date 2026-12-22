//! The shell constructs the two button commands each time it opens the dialog.
//! Run those commands in an isolated GUI host with no network connection.
use super::*;
use crate::settings::equipment::gui_fields;
const FRAME: u32 = 1;
const MESSAGE: u32 = 2;
const YES: u32 = 3;
const NO: u32 = 4;
const CANVAS_ID: u32 = 5;
const BOX: u32 = 6;
const OBJECTS: &[(&str, u32, &str)] = &[
    ("MBYesNoFrame", FRAME, "ShellPaneCtrl"),
    ("MBYesNoText", MESSAGE, "GuiMLTextCtrl"),
    ("MBYesNoButtonYes", YES, "ShellBitmapButton"),
    ("MBYesNoButtonNo", NO, "ShellBitmapButton"),
    ("Canvas", CANVAS_ID, "GuiCanvas"),
    ("MessageBoxYesNoDlg", BOX, "GuiControl"),
];
#[derive(Default)]
struct Host {
    title: String,
    text: String,
    opened: bool,
    cleaned: bool,
    stopped: bool,
}
impl Native for Host {
    fn lookup(&self, key: &str) -> Result<Val, String> {
        if key == "serverconnection" {
            Ok(Empty)
        } else {
            Err(format!("unknown confirmation symbol {key}"))
        }
    }
    fn call(&mut self, id: Option<u32>, key: &str, args: &[Val]) -> Result<Val, String> {
        match (id, key, args) {
            (Some(FRAME), "settitle", [value]) => self.title = value.text()?,
            (Some(MESSAGE), "settext", [value]) => self.text = value.text()?,
            (Some(CANVAS_ID), "pushdialog", [Object(BOX)]) => self.opened = true,
            (Some(CANVAS_ID), "popdialog", [Object(BOX)]) => self.opened = false,
            (None, "isobject", [Empty]) => return Ok(Num(0.)),
            (None, "disconnectedcleanup", []) => self.cleaned = true,
            (None, "destroyserver", []) => self.stopped = true,
            _ => {
                return Err(format!(
                    "unsupported confirmation call {id:?}.{key}{args:?}"
                ))
            }
        }
        Ok(Empty)
    }
}
pub(super) struct Confirm {
    open: Program,
    disconnect: String,
    pub(super) yes: ButtonArt,
    pub(super) no: ButtonArt,
    frame: Rect,
    label: Rect,
    spacing: usize,
    title: Style,
    body: Style,
    pub(super) panel: Vec<u8>,
    shade: [u8; 4],
    fields: Fields,
    host: Host,
}
pub(super) fn contains([x, y, w, h]: Rect, [px, py]: [usize; 2]) -> bool {
    (x..x + w).contains(&px) && (y..y + h).contains(&py)
}
impl Confirm {
    pub(super) fn read(inv: &Inventory, styles: &[&str]) -> Result<Self, String> {
        let files = &inv.resources;
        let mut defs = Definitions::default();
        for (file, name) in [
            ("scripts/debriefgui.cs", "debriefDisconnect"),
            ("scripts/commondialogs.cs", "MessageBoxYesNo"),
        ] {
            defs.selected_callbacks(&String::from_utf8_lossy(&files[file]), &[name])?;
        }
        let open = Program::objects(&defs, "debriefDisconnect", OBJECTS)?;
        let src = String::from_utf8_lossy(&files["gui/messageboxdlg.gui"]);
        let gui = lex(&src)?;
        let control = |name: &str| -> Result<&[&str], String> {
            let i = gui
                .windows(4)
                .position(|w| w == ["(", name, ")", "{"])
                .ok_or_else(|| format!("missing {name}"))?;
            Ok(&gui[i + 3..])
        };
        let profile = |name| gui_fields(styles, "GuiControlProfile", name);
        let backdrop = control("MessageBoxYesNoDlg")?;
        let shade = components(profile(field(backdrop, "profile")?)?("fillColor")?)?;
        let pane = control("MBYesNoFrame")?;
        let frame = bounds(pane, [0; 4])?;
        let message = control("MBYesNoText")?;
        let label = bounds(message, frame)?;
        let mut panel = vec![0; WIDTH * HEIGHT * 4];
        let pane_style = field(pane, "profile")?;
        let base = profile(pane_style)?("bitmapBase")?;
        let key = format!("textures/{base}_box.png");
        frame_tiles(
            files.get(&key).ok_or("missing confirmation frame")?,
            frame,
            &mut panel,
        )?;
        let yes = control("MBYesNoButtonYes")?;
        let no = control("MBYesNoButtonNo")?;
        if field(yes, "accelerator")? != "enter" || field(no, "accelerator")? != "escape" {
            return Err("unsupported confirmation accelerators".into());
        }
        Ok(Self {
            open,
            disconnect: String::from_utf8_lossy(&files["scripts/server.cs"]).into_owned(),
            yes: draw_button(files, styles, yes, frame, &mut panel)?,
            no: draw_button(files, styles, no, frame, &mut panel)?,
            frame,
            label,
            spacing: field(message, "lineSpacing")?
                .parse()
                .map_err(|_| "bad confirm spacing")?,
            shade,
            panel,
            title: Style::read(files, styles, pane_style)?,
            body: Style::read(files, styles, field(message, "profile")?)?,
            fields: Fields::default(),
            host: Host::default(),
        })
    }
    pub(super) fn active(&self) -> bool {
        self.host.opened
    }
    pub(super) fn closed_match(&self) -> bool {
        self.host.cleaned && self.host.stopped
    }
    pub(super) fn open(&mut self, pixels: &mut [u8]) -> Result<(), String> {
        self.open.run(&mut self.host, &mut self.fields, &[])?;
        if !self.active() {
            return Err("confirmation did not open".into());
        }
        let [x, y, w, h] = self.frame;
        let tint = premultiply(self.shade);
        for (pixel, panel) in pixels
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(self.panel.as_chunks::<4>().0)
        {
            over(pixel, &tint);
            over(pixel, panel);
        }
        self.title.draw(
            pixels,
            [x, y + 7, w, self.title.size as usize],
            &format!("<just:center>{}", self.host.title),
        )?;
        let mut rect = self.label;
        for row in self.body.wrap(&self.host.text, rect[2])? {
            if rect[1] + rect[3] > y + h {
                break;
            }
            self.body.draw(pixels, rect, &row)?;
            rect[1] += rect[3] + self.spacing;
        }
        Ok(())
    }
    pub(super) fn click(&self, p: [usize; 2]) -> Option<bool> {
        if contains(self.yes.rect, p) {
            Some(true)
        } else if contains(self.no.rect, p) {
            Some(false)
        } else {
            None
        }
    }
    pub(super) fn answer(&mut self, yes: bool) -> Result<(), String> {
        if !self.active() {
            return Ok(());
        }
        let id = if yes { YES } else { NO };
        let command = self
            .fields
            .get(id, "command")
            .ok_or("missing dialog command")?
            .text()?;
        let mut defs = Definitions::default();
        defs.selected_callbacks(&self.disconnect, &["Disconnect"])?;
        let body = format!("() {{ {command} }}");
        defs.register("answer", &lex(&body)?);
        Program::objects(&defs, "answer", OBJECTS)?.run(&mut self.host, &mut self.fields, &[])?;
        Ok(())
    }
}
// The atlas has magenta separator rows before each of nine pieces.
// The first row of pieces includes the title strip.
fn frame_tiles(png: &[u8], [x, y, w, h]: Rect, pixels: &mut [u8]) -> Result<(), String> {
    let mut data = vec![0; 18 * 219 * 4];
    if w < 36
        || h < 52
        || unsafe {
            crate::script::ctf::hud::panel::decode_rgba(
                png.as_ptr(),
                png.len(),
                data.as_mut_ptr(),
                18,
                219,
                18 * 4,
            )
        } != 1
    {
        return Err("invalid dialog frame".into());
    }
    for row in 0..h {
        let (base, height, v) = if row < 34 {
            (1, 35, row)
        } else if row >= h - 18 {
            (163, 19, row + 18 - h)
        } else {
            (106, 19, (row - 34) % 18)
        };
        for col in 0..w {
            let (piece, u) = if col < 18 {
                (0, col)
            } else if col >= w - 18 {
                (2, col + 18 - w)
            } else {
                (1, col % 18)
            };
            let src = 4 * ((base + height * piece + v) * 18 + u);
            let dst = 4 * ((y + row) * WIDTH + x + col);
            pixels[dst..dst + 4].copy_from_slice(&data[src..src + 4]);
        }
    }
    Ok(())
}
