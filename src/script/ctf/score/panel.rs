//! ScoreScreen's two ShellFieldCtrl backgrounds and GuiMLTextCtrl rows.
use super::super::hud::panel::{decode_rgba, pair, Typeface};
use super::*;
use crate::settings::equipment::gui_fields;
pub const WIDTH: usize = 640;
pub const HEIGHT: usize = 480;
pub(in crate::script) struct Style {
    pub(in crate::script) size: u8,
    pub(in crate::script) face: Typeface,
    pub(in crate::script) color: [u8; 3],
}
type Rect = [usize; 4];
pub(super) struct Layout {
    base: Vec<u8>,
    head: (Rect, Style),
    sub: (Rect, Style),
    scroll: Rect,
    body: Style,
}
impl Layout {
    pub fn read(files: &BTreeMap<String, Vec<u8>>) -> Result<Self, String> {
        let source = |path| {
            files
                .get(path)
                .map(|b| String::from_utf8_lossy(b))
                .ok_or_else(|| format!("missing {path}"))
        };
        let gui = source("gui/huddlgs.gui")?;
        let gui = lex(&gui)?;
        let styles = source("gui/guiprofiles.cs")?;
        let styles = lex(&styles)?;
        let font = |name: &str| Style::read(files, &styles, name);
        let rect = |class, name, [px, py, _, _]: Rect| -> Result<Rect, String> {
            let field = gui_fields(&gui, class, name)?;
            let [x, y] = pair(field("position")?)?;
            let [w, h] = pair(field("extent")?)?;
            if px + x + w > WIDTH || py + y + h > HEIGHT || w <= 16 || h <= 16 {
                return Err(format!("bad score geometry {name}"));
            }
            Ok([px + x, py + y, w, h])
        };
        let parent = rect("ShellPaneCtrl", "ScoreParent", [0; 4])?;
        let header = rect("ShellFieldCtrl", "ScoreHeaderField", parent)?;
        let field = rect("ShellFieldCtrl", "ScoreField", parent)?;
        let mut base = vec![0; WIDTH * HEIGHT * 4];
        for (name, [x, y, w, h]) in [("ScoreHeaderField", header), ("ScoreField", field)] {
            field_tiles(files, &gui, &styles, name, [x, y, w, h], &mut base)?;
        }
        let label = |name, parent| -> Result<_, String> {
            let field = gui_fields(&gui, "GuiMLTextCtrl", name)?;
            Ok((
                rect("GuiMLTextCtrl", name, parent)?,
                font(field("profile")?)?,
            ))
        };
        let scroll = rect("ShellScrollCtrl", "ScoreScroll", field)?;
        Ok(Self {
            base,
            head: label("ScoreHeaderText", header)?,
            sub: label("ScoreSubheaderText", field)?,
            scroll,
            body: font("ScoreTextProfile")?,
        })
    }
    pub fn draw(&self, client: Client) -> Result<Vec<u8>, String> {
        let mut pixels = self.base.clone();
        self.head.1.draw(&mut pixels, self.head.0, &client.head)?;
        self.sub.1.draw(&mut pixels, self.sub.0, &client.sub)?;
        let [left, top, _, height] = self.scroll;
        for row in client.rows {
            let [x, y] = pair(&row["position"].text()?)?;
            let [w, h] = pair(&row["extent"].text()?)?;
            if y + h > height {
                break;
            }
            self.body.draw(
                &mut pixels,
                [left + x + 10, top + y + 10, w, h],
                &row["text"].text()?,
            )?;
        }
        Ok(pixels)
    }
}
pub(in crate::script) fn field_tiles(
    files: &BTreeMap<String, Vec<u8>>,
    gui: &[&str],
    styles: &[&str],
    name: &str,
    [x, y, w, h]: Rect,
    base: &mut [u8],
) -> Result<(), String> {
    let profile = gui_fields(gui, "ShellFieldCtrl", name)?("profile")?;
    let bitmap = gui_fields(styles, "GuiControlProfile", profile)?("bitmapbase")
        .or_else(|_| gui_fields(styles, "GuiControlProfile", profile)?("bitmapBase"))?;
    field_base(files, bitmap, [x, y, w, h], base)
}

pub(in crate::script) fn field_base(
    files: &BTreeMap<String, Vec<u8>>,
    bitmap: &str,
    [x, y, w, h]: Rect,
    base: &mut [u8],
) -> Result<(), String> {
    if w <= 16 || h <= 16 || x + w > WIDTH || y + h > HEIGHT || base.len() != WIDTH * HEIGHT * 4 {
        return Err("invalid field bounds".into());
    }
    for (j, v) in ["t", "m", "b"].iter().enumerate() {
        for (i, u) in ["l", "m", "r"].iter().enumerate() {
            let path = format!("textures/{bitmap}_{v}{u}.png").to_ascii_lowercase();
            let png = files.get(&path).ok_or_else(|| format!("missing {path}"))?;
            let [left, right] = [[0, 8], [8, w - 8], [w - 8, w]][i];
            let [top, bottom] = [[0, 8], [8, h - 8], [h - 8, h]][j];
            let dest = 4 * ((y + top) * WIDTH + x + left);
            // Use a contiguous tile so CoreGraphics owns no adjacent rows or columns.
            let (tw, th) = (right - left, bottom - top);
            let mut tile = vec![0; 4 * tw * th];
            if unsafe { decode_rgba(png.as_ptr(), png.len(), tile.as_mut_ptr(), tw, th, tw * 4) }
                != 1
            {
                return Err("invalid shell bitmap".into());
            }
            for row in 0..th {
                let start = dest + row * WIDTH * 4;
                base[start..start + tw * 4]
                    .copy_from_slice(&tile[row * tw * 4..(row + 1) * tw * 4]);
            }
        }
    }

    Ok(())
}
impl Style {
    pub(in crate::script) fn read(
        files: &BTreeMap<String, Vec<u8>>,
        styles: &[&str],
        name: &str,
    ) -> Result<Self, String> {
        let resolve = |v: &str| -> Result<String, String> {
            if !v.starts_with('$') {
                return Ok(v.into());
            }
            styles
                .windows(4)
                .find(|w| w[0].eq_ignore_ascii_case(v) && w[1] == "=" && w[3] == ";")
                .map(|w| w[2].trim_matches('"').into())
                .ok_or_else(|| format!("missing {v}"))
        };

        let p = gui_fields(styles, "GuiControlProfile", name)?;
        let size = resolve(p("fontSize")?)?
            .parse::<u8>()
            .map_err(|_| "score font size")?;
        let family = resolve(p("fontType")?)?.to_ascii_lowercase();
        let color = resolve(p("fontColor")?)?
            .split_whitespace()
            .map(str::parse::<u8>)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| "bad score color")?
            .try_into()
            .map_err(|_| "bad score RGB")?;
        Ok(Style {
            size,
            face: Typeface::read(files, &format!("fonts/{family}_{size}.gft"), size)?,
            color,
        })
    }

    // Debrief headlines and awards carry a leading stack of markup tags.
    pub(in crate::script) fn wrap(
        &self,
        mut line: &str,
        width: usize,
    ) -> Result<Vec<String>, String> {
        let mut prefix = String::new();
        while let Some(tag) = line.strip_prefix('<') {
            let (tag, rest) = tag.split_once('>').ok_or("unterminated result tag")?;
            prefix.push_str(&format!("<{tag}>"));
            line = rest;
        }
        let mut result = Vec::new();
        let mut row = String::new();
        for word in line.trim_end_matches("<spop>").split_whitespace() {
            if !row.is_empty() && self.face.advance_width(&format!("{row} {word}")) > width {
                result.push(format!("{prefix}{row}"));
                row.clear();
            }
            if !row.is_empty() {
                row.push(' ');
            }
            row.push_str(word);
        }
        result.push(format!("{prefix}{row}"));
        Ok(result)
    }
    // The stock CTF messages lay out two tab stops, each with a right-aligned score.
    pub(in crate::script) fn draw(
        &self,
        pixels: &mut [u8],
        [x, y, w, h]: Rect,
        mut line: &str,
    ) -> Result<(), String> {
        let mut tabs = Vec::new();
        let mut color = self.color;
        let (mut left, mut right, mut align, mut clip) = (0usize, w, 0, w);
        while !line.is_empty() {
            if let Some(rest) = line.strip_prefix('\t') {
                left = tabs.pop().unwrap_or(left);
                line = rest;
                continue;
            }
            if let Some(rest) = line.strip_prefix('<') {
                let (tag, rest) = rest.split_once('>').ok_or("unterminated score tag")?;
                line = rest;
                let number = |v: &str| v.parse::<usize>().map_err(|_| "bad score markup");
                match tag.split_once(':').unwrap_or((tag, "")) {
                    ("tab", v) => {
                        tabs = v
                            .split(',')
                            .rev()
                            .map(number)
                            .collect::<Result<Vec<_>, _>>()?
                    }
                    ("rmargin", v) => right = number(v)?.min(w),
                    ("just", "center") => align = 1,
                    ("lmargin", v) => left = number(v)?.min(w),
                    ("lmargin%" | "lmargin%%", v) => left = w * number(v)?.min(100) / 100,
                    ("clip%" | "clip%%", v) => clip = w * number(v)?.min(100) / 100,
                    ("just", "right") => align = 2,
                    ("just", "left") => align = 0,
                    ("clip", v) => clip = number(v)?,
                    ("/clip", _) => clip = w,
                    ("color", v) => {
                        let rgb = u32::from_str_radix(v, 16).map_err(|_| "bad score colour")?;
                        color = [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8];
                    }
                    ("spop", _) => color = self.color,
                    _ => {}
                }
                continue;
            }
            let n = line.find(['<', '\t']).unwrap_or(line.len());
            if left < right {
                self.face.draw(
                    pixels,
                    WIDTH,
                    [x + left, y, clip.min(right - left), h],
                    &line[..n],
                    color,
                    align,
                );
            }
            line = &line[n..];
        }
        Ok(())
    }
}
