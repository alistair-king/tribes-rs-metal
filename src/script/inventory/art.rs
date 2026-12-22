use super::*;
use crate::script::{
    ctf::{
        hud::panel::pair,
        score::panel::{field_tiles, Style, HEIGHT, WIDTH},
    },
    hunters::debrief::{bounds, over, shell},
    lex,
    mission::{field, object_bodies},
};

struct Image {
    w: usize,
    h: usize,
    data: Vec<u8>,
}
impl Image {
    fn read(inv: &Inventory, name: &str) -> Result<Self, String> {
        let png = inv
            .resources
            .get(&format!("textures/gui/shll_{name}.png"))
            .filter(|p| p.len() >= 24)
            .ok_or_else(|| format!("missing {name}"))?;
        let size = |i| u32::from_be_bytes(png[i..i + 4].try_into().unwrap()) as usize;
        let (w, h) = (size(16), size(20));
        if !(1..=1024).contains(&w) || !(1..=1024).contains(&h) {
            return Err("bad shell size".into());
        }
        let mut data = vec![0; 4 * w * h];
        if unsafe { shell::decode_shell(png.as_ptr(), png.len(), data.as_mut_ptr(), w, h, w * 4) }
            != 1
        {
            return Err("bad inventory image".into());
        }
        Ok(Self { w, h, data })
    }
    fn blit(&self, out: &mut [u8], [x, y, w, h]: Rect, [sx, sy, sw, sh]: Rect) {
        for j in 0..h.min(HEIGHT.saturating_sub(y)) {
            for i in 0..w.min(WIDTH.saturating_sub(x)) {
                let s = 4 * ((sy + j * sh / h) * self.w + sx + i * sw / w);
                let d = 4 * ((y + j) * WIDTH + x + i);
                over(&mut out[d..d + 4], &self.data[s..s + 4]);
            }
        }
    }
    fn stretch(&self, out: &mut [u8], rect: Rect) {
        self.blit(out, rect, [0, 0, self.w, self.h]);
    }
    // Each state occupies one column, with left, centre and right pieces stacked vertically.
    fn strip(&self, out: &mut [u8], [x, y, w, h]: Rect, states: usize, state: usize) {
        let cw = self.w / states;
        let ch = self.h / 3;
        let left = 18.min(w / 2);
        let end = cw.min(w - left);
        for (k, (offset, width)) in [(0, left), (left, w - left - end), (w - end, end)]
            .into_iter()
            .enumerate()
        {
            let cw = if k == 2 { cw } else { 18 };
            self.blit(
                out,
                [x + offset, y, width, h],
                [state.min(states - 1) * cw, k * ch + 1, cw, ch - 1],
            );
        }
    }
}
pub(super) struct Art {
    base: Vec<u8>,
    root: Rect,
    pub done: Rect,
    caption: String,
    fonts: BTreeMap<String, Style>,
    button: Image,
    tab: Image,
    entry: Image,
    popup: Image,
    highlight: Image,
    back: Vec<Image>,
}
fn label(font: &Style, out: &mut [u8], [x, y, w, h]: Rect, s: &str, align: u8) {
    let dy = h.saturating_sub(font.size as usize) / 2;
    font.face
        .draw(out, WIDTH, [x, y + dy, w, h - dy], s, font.color, align);
}
pub(super) fn contains([x, y, w, h]: Rect, [a, b]: [usize; 2]) -> bool {
    (x..x + w).contains(&a) && (y..y + h).contains(&b)
}
impl Art {
    pub fn read(inv: &Inventory) -> Result<Self, String> {
        let files = &inv.resources;
        let src = String::from_utf8_lossy(&files["gui/huddlgs.gui"]);
        let gui = lex(&src)?;
        let src = String::from_utf8_lossy(&files["gui/guiprofiles.cs"]);
        let styles = lex(&src)?;
        let screen = object_bodies(&gui, "GuiControl")?
            .into_iter()
            .find(|b| b.contains(&"INV_Root"))
            .ok_or("missing inventory")?;
        let body = |name| {
            object_bodies(screen, name)?
                .into_iter()
                .next()
                .ok_or_else(|| format!("missing {name}"))
        };
        let pane = body("ShellPaneCtrl")?;
        let panel = bounds(pane, [0; 4])?;
        let root = bounds(body("ShellFieldCtrl")?, panel)?;
        let done = bounds(body("ShellBitmapButton")?, panel)?;
        let caption = field(body("ShellBitmapButton")?, "text")?.into();
        let mut base = vec![0; WIDTH * HEIGHT * 4];
        let title_h = shell::pane(files, &styles, pane, &mut base)?;
        let header = Style::read(files, &styles, field(pane, "profile")?)?;
        let title = [panel[0], panel[1] + 1, panel[2], title_h];
        label(&header, &mut base, title, field(pane, "text")?, 1);
        let mut window = vec![0; base.len()];
        field_tiles(files, &gui, &styles, "INV_Root", root, &mut window)?;
        for (dst, src) in base
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(window.as_chunks::<4>().0)
        {
            over(dst, src);
        }
        let [x, y, w, h] = bounds(body("ShellTabFrame")?, root)?;
        let grad = Image::read(inv, "tabframegrad")?;
        // The first rows contain the rounded left corner. Mirror those at
        // the bottom and extend only the straight final scanline in between.
        let cap = grad.h - 1;
        if grad.w != w || 2 * cap > h {
            return Err("invalid tab frame".into());
        }
        grad.blit(&mut base, [x, y, w, cap], [0, 0, w, cap]);
        grad.blit(&mut base, [x, y + cap, w, h - 2 * cap], [0, cap, w, 1]);
        for j in 0..cap {
            grad.blit(&mut base, [x, y + h - 1 - j, w, 1], [0, j, w, 1]);
        }
        let mut fonts = BTreeMap::new();
        for name in [
            "ShellTabProfile",
            "ShellButtonProfile",
            "ShellTextRightProfile",
            "NewTextEditProfile",
            "ShellPopupProfile",
        ] {
            fonts.insert(name.into(), Style::read(files, &styles, name)?);
        }
        let mut back = vec![];
        for k in ["tl", "tm", "tr", "ml", "mm", "mr", "bl", "bm", "br"] {
            back.push(Image::read(inv, &format!("pulldown_{k}"))?);
        }
        Ok(Self {
            base,
            root,
            done,
            caption,
            fonts,
            back,
            tab: Image::read(inv, "tabbutton")?,
            button: Image::read(inv, "button")?,
            entry: Image::read(inv, "entryfield")?,
            popup: Image::read(inv, "pulldown")?,
            highlight: Image::read(inv, "pulldownbar_rol")?,
        })
    }
    pub fn rect(&self, c: &Control) -> Result<Rect, String> {
        let get = |k: &str| pair(&c.props.get(k).ok_or("missing control property")?.text()?);
        let [dx, dy] = get("position")?;
        let [w, h] = get("extent")?;
        let (x, y) = (self.root[0] + dx, self.root[1] + dy);
        if x + w > WIDTH || y + h > HEIGHT || w < 36 || h < 16 {
            return Err("invalid inventory bounds".into());
        }
        Ok([x, y, w, h])
    }
    pub fn draw(&self, screen: &Screen) -> Result<Vec<u8>, String> {
        let mut pixels = self.base.clone();
        let out = &mut pixels;
        self.button
            .strip(out, self.done, 3, usize::from(screen.hover == Some(0)));
        label(
            &self.fonts["ShellButtonProfile"],
            out,
            self.done,
            &self.caption,
            1,
        );
        for (&id, c) in &screen.dialog.host.controls {
            let rect = self.rect(c)?;
            let [x, y, w, h] = rect;
            let font = self
                .fonts
                .get(&c.props["profile"].text()?)
                .ok_or("unknown inventory profile")?;
            if screen.paired
                && id != LIST
                && matches!(
                    c.class.as_str(),
                    "shellbitmapbutton" | "shellpopupmenu" | "shelltexteditctrl"
                )
            {
                if c.class != "shellbitmapbutton" {
                    label(&self.fonts["ShellTextRightProfile"], out, rect, &c.text, 1);
                }
                continue;
            }
            let hot = usize::from(screen.hover == Some(id));
            let (r, align) = match c.class.as_str() {
                "shelltabbutton" => {
                    // Tab columns are normal, selected (solid join), rollover.
                    self.tab
                        .strip(out, rect, 3, if c.selected { 1 } else { hot * 2 });
                    (rect, 1)
                }
                "shellbitmapbutton" => {
                    self.button.strip(out, rect, 3, hot);
                    (rect, 1)
                }
                "shellpopupmenu" => {
                    self.popup
                        .strip(out, rect, 3, if screen.popup == Some(id) { 2 } else { hot });
                    ([x + 9, y, w - 34, h], 1)
                }
                "shelltexteditctrl" => {
                    self.entry.strip(out, rect, 2, usize::from(screen.editing));
                    ([x + 14, y, w - 28, h], 0)
                }
                "guitextctrl" => (rect, 2),
                _ => return Err("unexpected inventory control".into()),
            };
            label(font, out, r, &c.text, align);
            if screen.editing && c.class == "shelltexteditctrl" {
                let col = r[0] + font.face.advance_width(&c.text).min(r[2]);
                for row in y + 11..y + h - 11 {
                    let d = 4 * (row * WIDTH + col);
                    out[d..d + 4].copy_from_slice(&[
                        font.color[0],
                        font.color[1],
                        font.color[2],
                        255,
                    ]);
                }
            }
        }
        if let Some((c, [x, y, w, h])) = screen.list()? {
            for (i, p) in self.back.iter().enumerate() {
                let (l, a) = [(x, 4), (x + 4, w - 8), (x + w - 4, 4)][i % 3];
                let (t, b) = [(y, 4), (y + 4, h - 8), (y + h - 4, 4)][i / 3];
                p.stretch(out, [l, t, a, b]);
            }
            for (i, (_, text)) in c
                .choices
                .iter()
                .skip(screen.offset)
                .take((h - 8) / ROW)
                .enumerate()
            {
                let r = [x + 4, y + 4 + i * ROW, w - 8, ROW];
                if screen.highlight == Some(screen.offset + i) {
                    self.highlight.stretch(out, r);
                }
                label(&self.fonts["ShellPopupProfile"], out, r, text, 1);
            }
        }
        Ok(pixels)
    }
}
