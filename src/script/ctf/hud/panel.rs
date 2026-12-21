//! Rasterize only on objective messages. The view copies the finished RGBA
//! panel, so GUI evaluation and glyph tests need neither AppKit nor Metal.
use super::*;
use crate::settings::equipment::{font::Page, gui_fields};
extern "C" {
    pub(in crate::script) fn decode_rgba(
        bytes: *const u8,
        size: usize,
        pixels: *mut u8,
        width: usize,
        height: usize,
        stride: usize,
    ) -> i32;
}
struct Label {
    rect: [usize; 4],
    center: bool,
    color: [u8; 3],
}
pub(super) struct Layout {
    pub rect: [u32; 4],
    labels: BTreeMap<u32, Label>,
    base: Vec<u8>,
    font: Typeface,
}
pub(in crate::script) struct Typeface {
    atlas: Vec<u8>,
    stride: usize,
    baseline: i32,
    glyphs: [Option<[u8; 7]>; 128],
}
pub(in crate::script) fn pair(s: &str) -> Result<[usize; 2], String> {
    let [x, y] = crate::interior::vector(s).map_err(|e| e.to_string())?;
    if [x, y]
        .into_iter()
        .any(|v| !(0. ..=4096.).contains(&v) || v.fract() != 0.)
    {
        return Err("invalid HUD dimensions".into());
    }
    Ok([x as usize, y as usize])
}
fn color(s: &str) -> Result<[u8; 4], String> {
    let [r, g, b, a] = crate::interior::vector(s).map_err(|e| e.to_string())?;
    Ok([r * a, g * a, b * a, a].map(|v| (v * 255.).round() as u8))
}
impl Layout {
    pub(super) fn read(
        files: &BTreeMap<String, Vec<u8>>,
        state: &Controls,
    ) -> Result<Self, String> {
        let source = |path| {
            files
                .get(path)
                .map(|data| String::from_utf8_lossy(data))
                .ok_or_else(|| format!("missing {path}"))
        };
        let gui = source("gui/playgui.gui")?;
        let gui = lex(&gui)?;
        let profiles = source("gui/guiprofiles.cs")?;
        let profiles = lex(&profiles)?;
        let root = gui_fields(&gui, "GameTSCtrl", "PlayGui")?;
        let parent = gui_fields(&gui, "HudScoreCtrl", "objectiveHud")?;
        let [x, y] = pair(parent("position")?)?;
        let [w, h] = pair(parent("extent")?)?;
        let height = pair(root("extent")?)?[1];
        if !(2..=1024).contains(&w)
            || !(2..=256).contains(&h)
            || y + h > height
            || parent("vertSizing")? != "top"
            || parent("horizSizing")? != "right"
        {
            return Err("invalid objective panel".into());
        }
        let rect = [x, height - y - h, w, h].map(|v| v as u32);
        let mut base = color(parent("fillColor")?)?.repeat(w * h);
        let edge = color(parent("frameColor")?)?;
        let mut columns = vec![0, w - 1];
        for word in state.separators.split_whitespace() {
            columns.push(word.parse::<usize>().map_err(|_| "invalid separator")?);
        }
        let [vx, vy] = pair(parent("verticalInset")?)?;
        let [hx, hy] = pair(parent("horizontalInset")?)?;
        for row in 0..h {
            for col in 0..w {
                if row == 0
                    || row == h - 1
                    || col == 0
                    || col == w - 1
                    || (columns.contains(&col) && row >= vx && row + vy < h)
                    || (state.horizontal && row == h / 2 && col >= hx && col + hy < w)
                {
                    let i = (row * w + col) * 4;
                    base[i..i + 4].copy_from_slice(&edge);
                }
            }
        }
        let mut labels = BTreeMap::new();
        let mut font = None;
        for id in &state.children {
            let control = &state.controls[id];
            let field = |k: &str| {
                control
                    .get(k)
                    .ok_or_else(|| format!("missing objective {k}"))?
                    .text()
            };
            if field("visible")? == "0" {
                continue;
            }
            let name = field("profile")?;
            let profile = gui_fields(&profiles, "GuiControlProfile", &name)?;
            let size = profile("fontSize")?
                .parse::<u8>()
                .map_err(|_| "bad objective font size")?;
            let key = (
                format!(
                    "fonts/{}_{size}.gft",
                    profile("fontType")?.to_ascii_lowercase()
                ),
                size,
            );
            if font.get_or_insert_with(|| key.clone()) != &key {
                return Err("mixed objective fonts".into());
            }
            let [left, top] = pair(&field("position")?)?;
            let [width, height] = pair(&field("extent")?)?;
            let rgb = profile("fontColor")?
                .split_whitespace()
                .map(str::parse::<u8>)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| "invalid text color")?;
            labels.insert(
                *id,
                Label {
                    rect: [left, top, width, height],
                    center: profile("justify")? == "center",
                    color: rgb.try_into().map_err(|_| "invalid RGB")?,
                },
            );
        }
        let (path, size) = font.ok_or("no objective font")?;
        Ok(Self {
            rect,
            labels,
            base,
            font: Typeface::read(files, &path, size)?,
        })
    }
    pub(super) fn draw(&self, state: &Controls) -> Result<Vec<u8>, String> {
        let mut pixels = self.base.clone();
        let [_, _, w, _] = self.rect.map(|v| v as usize);
        for (id, label) in &self.labels {
            let Some(value) = state.controls.get(id).and_then(|c| c.get("text")) else {
                continue;
            };
            let text = value.text()?;
            self.font.draw(
                &mut pixels,
                w,
                label.rect,
                &text,
                label.color,
                if label.center { 1 } else { 0 },
            );
        }
        Ok(pixels)
    }
}
impl Typeface {
    pub(in crate::script) fn read(
        files: &BTreeMap<String, Vec<u8>>,
        path: &str,
        size: u8,
    ) -> Result<Self, String> {
        let page = Page::read(
            files.get(path).ok_or_else(|| format!("missing {path}"))?,
            size,
        )?;
        let mut atlas = vec![0; page.width * page.height * 4];
        // Page validates the PNG dimensions. The decoder receives a tightly packed buffer.
        if unsafe {
            decode_rgba(
                page.png.as_ptr(),
                page.png.len(),
                atlas.as_mut_ptr(),
                page.width,
                page.height,
                page.width * 4,
            )
        } != 1
        {
            return Err("invalid objective atlas".into());
        }
        Ok(Self {
            atlas,
            stride: page.width,
            baseline: page.baseline.into(),
            glyphs: std::array::from_fn(|i| page.glyph(i as u8)),
        })
    }
    pub(in crate::script) fn advance_width(&self, text: &str) -> usize {
        text.bytes()
            .filter_map(|b| self.glyphs.get(b as usize).copied().flatten())
            .map(|g| g[6] as usize)
            .sum()
    }
    pub(in crate::script) fn draw(
        &self,
        pixels: &mut [u8],
        w: usize,
        [left, top, width, height]: [usize; 4],
        text: &str,
        color: [u8; 3],
        alignment: u8,
    ) {
        let h = pixels.len() / (w * 4);
        let glyphs = text
            .bytes()
            .filter_map(|b| self.glyphs.get(b as usize).copied().flatten());
        let advance = self.advance_width(text);
        let mut x = left
            + if alignment == 2 {
                width.saturating_sub(advance)
            } else if alignment == 1 {
                width.saturating_sub(advance) / 2
            } else {
                0
            };
        for [u, v, gw, gh, dx, dy, step] in glyphs {
            for j in 0..gh as usize {
                let row = (top as i32 + self.baseline - dy as i8 as i32 + j as i32) as usize;
                if row < top || row >= (top + height).min(h) {
                    continue;
                }
                for i in 0..gw as usize {
                    let col = (x as i32 + dx as i8 as i32 + i as i32) as usize;
                    if col < left || col >= (left + width).min(w) {
                        continue;
                    }
                    let a =
                        self.atlas[4 * ((v as usize + j) * self.stride + u as usize + i)] as u32;
                    let start = 4 * (row * w + col);
                    for (dst, src) in pixels[start..start + 4]
                        .iter_mut()
                        .zip(color.into_iter().chain([255]))
                    {
                        *dst = ((src as u32 * a + *dst as u32 * (255 - a) + 127) / 255) as u8;
                    }
                }
            }
            x += step as usize;
        }
    }
}

pub(in crate::script) struct Clock {
    pub rect: [u32; 4],
    base: Vec<u8>,
    region: [usize; 4],
    font: Typeface,
    color: [u8; 3],
}
impl Clock {
    pub fn read(files: &BTreeMap<String, Vec<u8>>) -> Result<Self, String> {
        let gui = String::from_utf8_lossy(files.get("gui/playgui.gui").ok_or("missing play GUI")?);
        let gui = lex(&gui)?;
        let profiles =
            String::from_utf8_lossy(files.get("gui/guiprofiles.cs").ok_or("missing profiles")?);
        let profiles = lex(&profiles)?;
        let root = gui_fields(&gui, "GameTSCtrl", "PlayGui")?;
        let clock = gui_fields(&gui, "HudClock", "clockHUD")?;
        let profile = gui_fields(&profiles, "GuiControlProfile", clock("profile")?)?;
        let [x, y] = pair(clock("position")?)?;
        let [w, h] = pair(clock("extent")?)?;
        let [width, height] = pair(root("extent")?)?;
        if !(1..=1024).contains(&w)
            || !(1..=256).contains(&h)
            || x + w > width
            || y + h > height
            || clock("horizSizing")? != "left"
            || clock("vertSizing")? != "bottom"
        {
            return Err("invalid clock layout".into());
        }
        let opacity = clock("opacity")?
            .parse::<f32>()
            .ok()
            .filter(|v| (0. ..=1.).contains(v))
            .ok_or("invalid clock opacity")?;
        let region = clock("subRegion")?
            .split_whitespace()
            .map(str::parse::<usize>)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| "invalid clock region")?;
        let [left, top, rw, rh]: [usize; 4] = region
            .try_into()
            .map_err(|_| "clock region needs four dimensions")?;
        if left > w || top > h || rw > w - left || rh > h - top {
            return Err("clock text outside control".into());
        }
        let path = format!("textures/{}.png", clock("bitmap")?.to_ascii_lowercase());
        let png = files.get(&path).ok_or_else(|| format!("missing {path}"))?;
        let mut base = vec![0; 4 * w * h];
        if unsafe { decode_rgba(png.as_ptr(), png.len(), base.as_mut_ptr(), w, h, 4 * w) } != 1 {
            return Err("invalid clock bitmap".into());
        }
        for channel in &mut base {
            *channel = (*channel as f32 * opacity).round() as u8;
        }
        let size = profile("fontSize")?
            .parse::<u8>()
            .map_err(|_| "invalid clock font")?;
        let font = Typeface::read(
            files,
            &format!(
                "fonts/{}_{size}.gft",
                profile("fontType")?.to_ascii_lowercase()
            ),
            size,
        )?;
        let color = profile("fontColor")?
            .split_whitespace()
            .map(str::parse::<u8>)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| "invalid clock color")?
            .try_into()
            .map_err(|_| "missing clock RGB")?;
        Ok(Self {
            rect: [width - x - w, y, w, h].map(|v| v as u32),
            base,
            region: [left, top, rw, rh],
            font,
            color,
        })
    }
    pub fn draw(&self, seconds: u32) -> Vec<u8> {
        let mut result = self.base.clone();
        let text = format!("{:02}:{:02}", seconds / 60, seconds % 60);
        self.font.draw(
            &mut result,
            self.rect[2] as usize,
            self.region,
            &text,
            self.color,
            1,
        );
        result
    }
}
