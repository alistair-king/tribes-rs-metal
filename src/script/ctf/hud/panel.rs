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
fn rgb(s: &str) -> Result<[u8; 3], String> {
    s.split_whitespace()
        .map(str::parse::<u8>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "invalid objective colour")?
        .try_into()
        .map_err(|_| "invalid objective RGB".into())
}

// HudScoreCtrl loads a column of three slices. Each starts with a key
// row and has a one-pixel sampling gutter on all four sides.
fn score_window(png: &[u8], w: usize, h: usize) -> Result<Vec<u8>, String> {
    if png.len() < 24 || !png.starts_with(b"\x89PNG\r\n\x1a\n") || &png[12..16] != b"IHDR" {
        return Err("invalid score bitmap".into());
    }
    let width = u32::from_be_bytes(png[16..20].try_into().unwrap()) as usize;
    let height = u32::from_be_bytes(png[20..24].try_into().unwrap()) as usize;
    if !(3..=1024).contains(&width) || height != 3 * (h + 3) || w < 2 * (width - 2) {
        return Err("invalid score slice dimensions".into());
    }
    let mut atlas = vec![0; 4 * width * height];
    // Layout bounds the control height and the output is tightly packed.
    if unsafe {
        decode_rgba(
            png.as_ptr(),
            png.len(),
            atlas.as_mut_ptr(),
            width,
            height,
            4 * width,
        )
    } != 1
    {
        return Err("cannot decode score bitmap".into());
    }
    let cap = width - 2;
    let middle = w - 2 * cap;
    let mut pixels = vec![0; 4 * w * h];
    for (y, row) in pixels.chunks_exact_mut(4 * w).enumerate() {
        let slice = |index: usize| {
            let start = 4 * ((index * (h + 3) + 2 + y) * width + 1);
            &atlas[start..start + 4 * cap]
        };
        let (left, rest) = row.split_at_mut(4 * cap);
        let (center, right) = rest.split_at_mut(4 * middle);
        left.copy_from_slice(slice(0));
        right.copy_from_slice(slice(2));
        let source = slice(1);
        for (x, pixel) in center.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let u = (2 * x + 1) * cap / (2 * middle);
            pixel.copy_from_slice(&source[4 * u..4 * u + 4]);
        }
    }
    Ok(pixels)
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
        let style = gui_fields(&profiles, "GuiControlProfile", parent("profile")?)?;
        let path = format!("textures/{}.png", style("bitmap")?.to_ascii_lowercase());
        let png = files.get(&path).ok_or_else(|| format!("missing {path}"))?;
        let mut base = score_window(png, w, h)?;
        let border = rgb(style("borderColor")?)?;
        let columns = state
            .separators
            .split_whitespace()
            .map(str::parse::<usize>)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| "invalid score separator")?;
        let [top, bottom] = pair(parent("verticalInset")?)?;
        let [left, right] = pair(parent("horizontalInset")?)?;
        // The stock control draws the offset shadow pass first, then
        // both sets of profile-coloured lines over it at intersections.
        for offset in [1, 0] {
            let [r, g, b] = if offset == 1 {
                border.map(|v| (v as f32 * 0.75).round() as u8)
            } else {
                border
            };
            let mut plot = |x: usize, y: usize| {
                let at = 4 * (y * w + x);
                base[at..at + 4].copy_from_slice(&[r, g, b, 255]);
            };
            let y = h / 2 + 1 + offset;
            if state.horizontal && y < h {
                for x in left..w.saturating_sub(right) {
                    plot(x, y);
                }
            }
            for &x in &columns {
                if x > 0 && x < w - 2 {
                    for y in top..h.saturating_sub(bottom) {
                        plot(x + offset, y);
                    }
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
            labels.insert(
                *id,
                Label {
                    rect: [left, top, width, height],
                    center: profile("justify")? == "center",
                    color: rgb(profile("fontColor")?)?,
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

// HudClock displays whole minutes and seconds, then seconds and
// hundredths during the last minute of a countdown.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::script) struct Reading(u32, char, u32);
impl Reading {
    pub(super) fn countdown(ms: u32) -> Self {
        let seconds = ms / 1000;
        let minutes = seconds / 60 % 60;
        if minutes == 0 && ms > 0 {
            Self(seconds % 60, '.', ms / 10 % 100)
        } else {
            Self(minutes, ':', seconds % 60)
        }
    }
    fn text(self) -> String {
        format!("{:02}{}{:02}", self.0, self.1, self.2)
    }
}

#[test]
fn countdown_formats() {
    for (ms, expected) in [
        (1499992, "24:59"),
        (60000, "01:00"),
        (59999, "59.99"),
        (9995, "09.99"),
        (8, "00.00"),
        (0, "00:00"),
    ] {
        assert_eq!(Reading::countdown(ms).text(), expected);
    }
}

pub(in crate::script) struct Clock {
    pub rect: [u32; 4],
    opacity: u8,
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
        // Native HudClock overrides HudBitmapCtrl's draw. Its inherited
        // bitmap is unused. Centre the font in the subregion, with the
        // two-pixel adjustment used for the stock glyph metrics.
        let inset = rh.saturating_sub(usize::from(size).saturating_sub(2)) / 2;
        Ok(Self {
            rect: [width - x - w, y, w, h].map(|v| v as u32),
            opacity: (opacity * 255.) as u8,
            region: [left, top + inset, rw, rh - inset],
            font,
            color: rgb(profile("fontColor")?)?,
        })
    }
    pub(in crate::script) fn draw(&self, reading: Reading) -> Vec<u8> {
        let mut result = vec![0; 4 * self.rect[2] as usize * self.rect[3] as usize];
        let text = reading.text();
        self.font.draw(
            &mut result,
            self.rect[2] as usize,
            self.region,
            &text,
            self.color,
            1,
        );
        for channel in &mut result {
            *channel = ((u16::from(*channel) * u16::from(self.opacity) + 127) / 255) as u8;
        }
        result
    }
}

#[test]
#[ignore = "local installer"]
fn objective_skin() -> Result<(), String> {
    let inv = crate::Inventory::load(std::path::Path::new(crate::INSTALLER)).unwrap();
    let files = &inv.resources;
    let ready = |name: &str| {
        vec![
            Text("MsgClientReady".into()),
            Text(String::new()),
            Text(name.into()),
        ]
    };
    let hud = Hud::hunters(files, &[ready("HuntersGame")])?;
    assert_eq!(hud.rect, [8, 6, 245, 37]);
    let base = &hud.layout.as_ref().unwrap().base;
    let pixel = |bytes: &[u8], x: usize, y: usize| -> [u8; 4] {
        let i = 4 * (y * 245 + x);
        bytes[i..i + 4].try_into().unwrap()
    };
    let edge = [30, 59, 56, 255];
    let shade = [23, 44, 42, 255];
    assert_eq!(pixel(base, 0, 0), [0; 4]);
    assert_eq!(pixel(base, 244, 0), [0; 4]);
    assert_eq!(pixel(base, 160, 19)[3], 191);
    assert_ne!(pixel(base, 0, 14), pixel(base, 244, 14));
    for x in [96, 132] {
        assert_ne!(pixel(base, x, 2), edge);
        assert_eq!(pixel(base, x, 3), edge);
        assert_eq!(pixel(base, x + 1, 3), shade);
    }
    let mut ctf = Hud::client(files, false)?;
    ctf.receive(std::iter::once(ready("CTFGame").as_slice()), 0)?;
    for team in [1, 2] {
        let layout = ctf.team_layout(files, team)?;
        assert_eq!(pixel(&layout.base, 160, 19), edge);
        assert_eq!(pixel(&layout.base, 160, 20), shade);
        for x in [75, 100, 133] {
            assert_eq!(pixel(&layout.base, x, 20), edge);
            assert_eq!(pixel(&layout.base, x + 1, 19), edge);
        }
        for name in ["teamName", "teamScore", "flagLocation"] {
            for side in [1, 2] {
                let Some(Object(id)) = ctf.fields.get(HUD, &format!("{name}[{side}]")) else {
                    panic!("missing {name}")
                };
                let label = &layout.labels[id];
                assert_eq!(label.rect[1], if side == team { 3 } else { 19 });
                assert_eq!(label.color == [23, 236, 67], side == team);
            }
        }
    }
    Ok(())
}
