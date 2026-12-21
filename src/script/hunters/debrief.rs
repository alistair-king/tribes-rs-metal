//! Run the supplied debrief message handlers before replacing the offline mission.
use super::*;
use crate::script::{
    ctf::{
        hud::panel::pair,
        score::{
            expand,
            panel::{field_tiles, Style, HEIGHT, WIDTH},
        },
    },
    lex,
    mission::{field, object_bodies},
};
use std::collections::BTreeMap;
const RESULT: u32 = 1;
const ROWS: u32 = 2;
const CANVAS: u32 = 3;
const GUI: u32 = 4;
const LOADING: u32 = 5;
#[derive(Default)]
struct Controls {
    handlers: BTreeMap<String, String>,
    result: String,
    rows: String,
    content: Option<u32>,
}
impl Native for Controls {
    fn lookup(&self, name: &str) -> Result<Val, String> {
        Ok(Text(name.into()))
    }
    fn call(&mut self, id: Option<u32>, key: &str, args: &[Val]) -> Result<Val, String> {
        match (id, key, args) {
            (None, "addmessagecallback", [Text(tag), Text(handler)]) => {
                self.handlers.insert(tag.to_lowercase(), handler.clone());
            }
            (None, "detag", [v]) => return Ok(v.clone()),
            (Some(RESULT), "gettext", []) => return Ok(Text(self.result.clone())),
            (Some(ROWS), "gettext", []) => return Ok(Text(self.rows.clone())),
            (Some(RESULT), "settext", [v]) => self.result = v.text()?,
            (Some(ROWS), "settext", [v]) => self.rows = v.text()?,
            (Some(CANVAS), "setcontent", [Object(page)]) => self.content = Some(*page),
            (Some(6 | 7), "clearall", []) => {}
            _ => return Err(format!("unsupported debrief control {id:?}.{key} {args:?}")),
        }
        Ok(Empty)
    }
}
pub(super) struct Debrief {
    programs: BTreeMap<String, Program>,
    resume: Program,
    controls: Controls,
    fields: Fields,
    layout: Layout,
    pub pixels: Option<Vec<u8>>,
}
impl Debrief {
    pub fn read(inv: &Inventory) -> Result<Self, String> {
        let mut defs = Definitions::default();
        defs.selected_callbacks(
            &String::from_utf8_lossy(&inv.resources["scripts/debriefgui.cs"]),
            &[
                "handleGameOverMessage",
                "handleClearDebriefMessage",
                "handleDebriefResultMessage",
                "handleDebriefLineMessage",
                "debriefContinue",
            ],
        )?;
        defs.selected_callbacks(
            &String::from_utf8_lossy(&inv.resources["console_end.cs"]),
            &["checkGotLoadInfo"],
        )?;
        let mut controls = Controls::default();
        let mut fields = Fields::default();
        defs.register_messages(&mut controls, &mut fields)?;
        let link = |name| {
            Program::objects(
                &defs,
                name,
                &[
                    ("DebriefResultText", RESULT, "GuiMLTextCtrl"),
                    ("DebriefText", ROWS, "GuiMLTextCtrl"),
                    ("Canvas", CANVAS, "GuiCanvas"),
                    ("DebriefGui", GUI, "GuiChunkedBitmapCtrl"),
                    ("LoadingGui", LOADING, "GuiControl"),
                    ("weaponsHud", 6, "GuiControl"),
                    ("inventoryHud", 7, "GuiControl"),
                ],
            )
        };
        let mut programs = BTreeMap::new();
        for (tag, name) in &controls.handlers {
            programs.insert(tag.clone(), link(name)?);
        }
        // The local replay already has the mission in memory.
        fields.put(LOADING, "gotLoadInfo", Num(1.));
        Ok(Self {
            programs,
            resume: link("debriefContinue")?,
            controls,
            fields,
            layout: Layout::read(inv)?,
            pixels: None,
        })
    }
    pub fn show(&mut self, messages: &[Vec<Val>]) -> Result<(), String> {
        for packet in messages {
            let Some(Text(tag)) = packet.first() else {
                continue;
            };
            let Some(program) = self.programs.get(&tag.to_lowercase()) else {
                continue;
            };
            let mut args = packet[..packet.len().min(2)].to_vec();
            if let Some(template) = packet.get(2) {
                args.push(expand(template, &packet[3..])?);
            }
            program.run(&mut self.controls, &mut self.fields, &args)?;
        }
        if self.controls.content != Some(GUI) {
            return Err("missing Hunters debrief".into());
        }
        self.pixels = Some(self.layout.draw(&self.controls)?);
        Ok(())
    }
    #[cfg(test)]
    pub fn text(&self) -> (&str, &str) {
        (&self.controls.result, &self.controls.rows)
    }
    pub fn button(&self) -> Option<[u32; 4]> {
        self.pixels
            .as_ref()
            .map(|_| self.layout.button.map(|n| n as u32))
    }
    pub fn proceed(&mut self) -> Result<(), String> {
        if self.pixels.is_some() {
            self.resume.run(&mut self.controls, &mut self.fields, &[])?;
            if self.controls.content == Some(LOADING) {
                self.pixels = None;
            }
        }
        Ok(())
    }
}
type Rect = [usize; 4];
struct Layout {
    base: Vec<u8>,
    headline: (Rect, Style),
    table: (Rect, Style),
    spacing: usize,
    button: Rect,
}
fn bounds(tokens: &[&str], parent: Rect) -> Result<Rect, String> {
    let [x, y] = pair(field(tokens, "position")?)?;
    let [w, h] = pair(field(tokens, "extent")?)?;
    let (x, y) = (parent[0] + x, parent[1] + y);
    if x + w > WIDTH || y + h > HEIGHT || w == 0 || h == 0 {
        return Err("invalid debrief bounds".into());
    }
    Ok([x, y, w, h])
}
impl Layout {
    fn read(inv: &Inventory) -> Result<Self, String> {
        let files = &inv.resources;
        let src = String::from_utf8_lossy(&files["gui/debriefgui.gui"]);
        let gui = lex(&src)?;
        let src = String::from_utf8_lossy(&files["gui/guiprofiles.cs"]);
        let styles = lex(&src)?;
        let child = |class: &str, name: &str| -> Result<&[&str], String> {
            let i = gui
                .windows(6)
                .position(|w| w[..3] == ["new", class, "("] && w[3] == name && w[4..] == [")", "{"])
                .ok_or_else(|| format!("missing {name}"))?;
            Ok(&gui[i + 5..])
        };
        let parent = object_bodies(&gui, "GuiControl")?
            .into_iter()
            .find(|t| t.contains(&"DB_ResultPane"))
            .ok_or("missing result parent")?;
        let pane = bounds(
            child("ShellFieldCtrl", "DB_ResultPane")?,
            bounds(parent, [0; 4])?,
        )?;
        let mut base = vec![0; WIDTH * HEIGHT * 4];
        field_tiles(files, &gui, &styles, "DB_ResultPane", pane, &mut base)?;
        let title = child("GuiMLTextCtrl", "DebriefResultText")?;
        let scroll = child("ShellScrollCtrl", "DB_ResultScroll")?;
        let content = object_bodies(scroll, "GuiScrollContentCtrl")?
            .into_iter()
            .next()
            .ok_or("missing result scroll content")?;
        let origin = bounds(content, bounds(scroll, pane)?)?;
        let rows = child("GuiMLTextCtrl", "DebriefText")?;
        let style = |t: &[&str]| Style::read(files, &styles, field(t, "profile")?);
        let button = object_bodies(&gui, "ShellBitmapButton")?
            .into_iter()
            .find(|t| field(t, "accelerator") == Ok("escape"))
            .ok_or("missing continue binding")?;
        if field(button, "command")? != "debriefContinue();" {
            return Err("unexpected continue command".into());
        }
        let rect = bounds(button, [0; 4])?;
        draw_button(files, &mut base, rect)?;
        style(button)?.draw(
            &mut base,
            {
                let profile = crate::settings::equipment::gui_fields(
                    &styles,
                    "GuiControlProfile",
                    field(button, "profile")?,
                )?;
                let [dx, dy] = pair(profile("textOffset")?)?;
                [
                    rect[0] + dx,
                    rect[1] + dy,
                    rect[2].saturating_sub(dx),
                    rect[3].saturating_sub(dy),
                ]
            },
            &format!("<just:center>{}", field(button, "text")?),
        )?;
        Ok(Self {
            base,
            button: rect,
            headline: (bounds(title, pane)?, style(title)?),
            table: (bounds(rows, origin)?, style(rows)?),
            spacing: field(rows, "lineSpacing")?
                .parse()
                .map_err(|_| "invalid debrief spacing")?,
        })
    }
    fn draw(&self, state: &Controls) -> Result<Vec<u8>, String> {
        let mut pixels = self.base.clone();
        let mut area = self.headline.0;
        for (i, line) in state.result.lines().enumerate() {
            let style = if i == 0 {
                &self.headline.1
            } else {
                area[3] = self.table.0[3];
                &self.table.1
            };
            for row in style.wrap(line, area[2])? {
                style.draw(&mut pixels, area, &row)?;
                area[1] += area[3] + self.spacing;
            }
        }
        area[1] = area[1].max(self.table.0[1]);
        let [x, _, w, h] = self.table.0;
        for line in state.rows.lines() {
            if area[1] + h > HEIGHT {
                break;
            }
            self.table.1.draw(&mut pixels, [x, area[1], w, h], line)?;
            area[1] += h + self.spacing;
        }
        Ok(pixels)
    }
}
// The supplied button atlas has three horizontal pieces per state.
fn draw_button(
    files: &BTreeMap<String, Vec<u8>>,
    base: &mut [u8],
    [x, y, w, h]: Rect,
) -> Result<(), String> {
    let png = &files["textures/gui/shll_button.png"];
    let mut atlas = vec![0; 54 * 123 * 4];
    if unsafe {
        crate::script::ctf::hud::panel::decode_rgba(
            png.as_ptr(),
            png.len(),
            atlas.as_mut_ptr(),
            54,
            123,
            54 * 4,
        )
    } != 1
    {
        return Err("bad shell button".into());
    }
    for row in 0..h {
        for col in 0..w {
            let (piece, u) = if col < 18 {
                (0, col)
            } else if w - col <= 18 {
                (2, 18 - (w - col))
            } else {
                (1, col % 18)
            };
            let offset = 4 * ((41 * piece + row * 40 / h) * 54 + u);
            let dst = 4 * ((y + row) * WIDTH + x + col);
            base[dst..dst + 4].copy_from_slice(&atlas[offset..offset + 4]);
        }
    }
    Ok(())
}
