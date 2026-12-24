//! Text with tags such as `<color:ff0000>` and `<bitmap:flag_storm>`.
use super::{
    super::{
        methods::{this, Row},
        Sim,
    },
    art::{Font, Image},
    layout::int,
    look::{Color, Justify, Look},
    paint::{Area, Painter, Pen, WHITE},
    Rect,
};
use crate::engine::vm::{from_bytes, to_bytes, Vm};
use std::rc::Rc;

/// A stretch of text in one style.
struct Piece {
    at: [i32; 2],
    font: Rc<Font>,
    codes: Rc<[u8]>,
    color: Option<Color>,
    /// Index into the links of the page.
    link: Option<usize>,
    /// Text ends here even if it is wider.
    clip: Option<i32>,
    width: i32,
}
/// Text after its tags are read and its lines are broken.
pub(super) struct Page {
    source: Rc<str>,
    width: i32,
    look: Rc<Look>,
    pieces: Vec<Piece>,
    images: Vec<(Rect, Rc<Image>)>,
    /// Lines with a background.
    bands: Vec<Rect>,
    links: Vec<Rc<str>>,
    /// Names of places and how far down they are.
    marks: Vec<(Rc<str>, i32)>,
    pub height: i32,
}

#[derive(Clone)]
struct Style {
    font: Rc<Font>,
    color: Option<Color>,
}
/// Lays out one page.
struct Writer<'a> {
    vm: &'a mut Vm<Sim>,
    page: Page,
    spacing: i32,
    style: Style,
    kept: Vec<Style>,
    link: Option<usize>,
    justify: Justify,
    /// Where lines start and end.
    margins: [i32; 2],
    tabs: Vec<i32>,
    /// Text in `<clip>`: where it ends.
    clip: Option<i32>,
    band: bool,
    pen: [i32; 2],
    /// Where the line started, right of any picture.
    start: i32,
    line: Vec<Piece>,
    /// The first piece that is not justified yet.
    loose: usize,
}

impl Writer<'_> {
    /// The end of a free stretch that starts at `x` or right of what covers it.
    fn free(&self, mut x: i32) -> [i32; 2] {
        let y = self.pen[1];
        let mut covers = Vec::new();
        for (rect, _) in &self.page.images {
            if (rect.at[1]..rect.end()[1]).contains(&y) {
                covers.push([rect.at[0], rect.end()[0]]);
            }
        }
        covers.sort_unstable();
        for [start, end] in &covers {
            if (*start..*end).contains(&x) {
                x = *end;
            }
        }
        let next = covers.iter().map(|[start, _]| *start).filter(|s| *s > x);
        [
            x,
            next.min().unwrap_or(self.margins[1]).min(self.margins[1]),
        ]
    }
    fn begin(&mut self) {
        let [x, _] = self.free(self.margins[0]);
        self.pen[0] = x;
        self.start = x;
        self.loose = 0;
    }
    /// Justify what was written since the last change of a margin or side.
    fn settle(&mut self) {
        let end = self.free(self.start)[1];
        let shift = match self.justify {
            Justify::Left => 0,
            Justify::Center => (end - self.pen[0]) / 2,
            Justify::Right => end - self.pen[0],
        };
        for piece in &mut self.line[self.loose..] {
            piece.at[0] += shift;
            piece.clip = piece.clip.map(|x| x + shift);
        }
        if self.line.len() > self.loose {
            self.pen[0] += shift;
        }
        self.loose = self.line.len();
    }
    /// Place the line on its baseline and start another one.
    fn end_line(&mut self) {
        self.settle();
        let fonts = self.line.iter().map(|piece| &piece.font);
        let rise = fonts.clone().map(|f| f.baseline).max();
        let rise = rise.unwrap_or(self.style.font.baseline);
        let fall = fonts.map(|f| f.height - f.baseline).max();
        let fall = fall.unwrap_or(self.style.font.height - self.style.font.baseline);
        let y = self.pen[1];
        for mut piece in self.line.drain(..) {
            piece.at[1] = y + rise - piece.font.baseline;
            self.page.pieces.push(piece);
        }
        if self.band {
            let band = Rect::new(0, y, self.page.width, rise + fall);
            self.page.bands.push(band);
        }
        self.pen[1] = y + rise + fall + self.spacing;
        self.begin();
    }
    fn piece(&mut self, codes: &[u8]) {
        let width = codes.iter().map(|c| self.style.font.advance(*c)).sum();
        let loose = self.line.len() > self.loose;
        let same = self.line.last_mut().filter(|last| {
            let style = (last.color, last.link, last.clip);
            loose
                && style == (self.style.color, self.link, self.clip)
                && Rc::ptr_eq(&last.font, &self.style.font)
                && last.at[0] + last.width == self.pen[0]
        });
        match same {
            Some(last) => {
                last.codes = [&*last.codes, codes].concat().into();
                last.width += width;
            }
            None => self.line.push(Piece {
                at: self.pen,
                font: self.style.font.clone(),
                codes: codes.into(),
                color: self.style.color,
                link: self.link,
                clip: self.clip,
                width,
            }),
        }
        self.pen[0] += width;
    }
    fn words(&mut self, codes: &[u8]) {
        for word in codes.split_inclusive(|c| b" \t\n".contains(c)) {
            let (last, letters) = word.split_last().unwrap();
            let (letters, space) = match last {
                b' ' | b'\t' | b'\n' => (letters, Some(*last)),
                _ => (word, None),
            };
            let advance =
                |codes: &[u8]| -> i32 { codes.iter().map(|c| self.style.font.advance(*c)).sum() };
            let wide = advance(letters);
            let fits = |x: i32, writer: &Self| {
                writer.clip.is_some() || x + wide <= writer.free(writer.start)[1]
            };
            if !fits(self.pen[0], self) && self.pen[0] > self.start {
                self.end_line();
            }
            if fits(self.pen[0], self) {
                if !letters.is_empty() {
                    self.piece(letters);
                }
            } else {
                // A word longer than a line breaks anywhere.
                for code in letters {
                    let next = self.pen[0] + self.style.font.advance(*code);
                    if next > self.free(self.start)[1] && self.pen[0] > self.start {
                        self.end_line();
                    }
                    self.piece(&[*code]);
                }
            }
            match space {
                Some(b'\n') => self.end_line(),
                Some(b'\t') if !self.tabs.is_empty() => {
                    let from = self.pen[0] - self.margins[0];
                    let stop = self.tabs.iter().find(|stop| **stop > from);
                    if let Some(stop) = stop {
                        self.pen[0] = self.margins[0] + stop;
                    }
                }
                Some(space) => self.piece(&[space]),
                None => {}
            }
        }
    }
    /// Text flows around pictures.
    fn picture(&mut self, name: &str) {
        let Some(image) = self.vm.image(&format!("texticons/{name}")) else {
            return;
        };
        let [mut x, mut end] = self.free(self.pen[0]);
        if x + image.size[0] > end && self.pen[0] > self.start {
            self.end_line();
            [x, end] = self.free(self.start);
        }
        // Pictures next to each other may leave no room here but below.
        while x + image.size[0] > end {
            let below = self.page.images.iter().map(|(rect, _)| rect.end()[1]);
            let Some(y) = below.filter(|y| *y > self.pen[1]).min() else {
                break;
            };
            self.pen[1] = y;
            self.begin();
            [x, end] = self.free(self.start);
        }
        let room = end - x - image.size[0];
        x += match self.justify {
            Justify::Left => 0,
            Justify::Center => room.max(0) / 2,
            Justify::Right => room.max(0),
        };
        let at = [x, self.pen[1]];
        let size = image.size;
        self.page.images.push((Rect { at, size }, image));
        if self.line.is_empty() {
            self.begin();
        }
    }
    fn tag(&mut self, tag: &str) -> bool {
        let (name, value) = tag.split_once(':').unwrap_or((tag, ""));
        let whole = self.page.width;
        match &*name.to_ascii_lowercase() {
            "font" => {
                let (face, size) = value.rsplit_once(':').unwrap_or((value, "14"));
                if let Some(font) = self.vm.font(face, int(size)) {
                    self.style.font = font;
                }
            }
            "color" => {
                let part = |i: usize| {
                    let digits = value.get(i * 2..i * 2 + 2)?;
                    u8::from_str_radix(digits, 16).ok()
                };
                let [r, g, b] = [part(0), part(1), part(2)].map(|n| n.unwrap_or(0));
                self.style.color = Some([r, g, b, part(3).unwrap_or(255)]);
            }
            "spush" => self.kept.push(self.style.clone()),
            "spop" => {
                if let Some(style) = self.kept.pop() {
                    self.style = style;
                }
            }
            "just" => {
                self.settle();
                self.justify = match value {
                    "center" => Justify::Center,
                    "right" => Justify::Right,
                    _ => Justify::Left,
                };
            }
            "a" => {
                self.link = Some(self.page.links.len());
                self.page.links.push(value.into());
            }
            "/a" => self.link = None,
            "bitmap" => self.picture(value),
            "tag" => {
                let mark = (value.into(), self.pen[1]);
                self.page.marks.push(mark);
            }
            "sbreak" => {
                if !self.line.is_empty() {
                    self.end_line();
                }
                let ends = self.page.images.iter().map(|(rect, _)| rect.end()[1]);
                self.pen[1] = ends.fold(self.pen[1], i32::max);
                self.begin();
            }
            side @ ("lmargin" | "lmargin%" | "rmargin" | "rmargin%") => {
                let mut far = int(value);
                if side.ends_with('%') {
                    far = whole * far / 100;
                }
                self.settle();
                // Before any text the change counts for this line too.
                let empty = self.line.is_empty();
                match side.starts_with('l') {
                    true => self.margins[0] = far,
                    false => self.margins[1] = far,
                }
                if empty {
                    self.begin();
                } else if self.pen[0] < self.margins[0] {
                    self.pen[0] = self.margins[0];
                }
            }
            side @ ("clip" | "clip%") => {
                let mut wide = int(value);
                if side.ends_with('%') {
                    wide = whole * wide / 100;
                }
                self.clip = Some(self.pen[0] + wide);
            }
            "/clip" => {
                if let Some(end) = self.clip.take() {
                    self.pen[0] = end;
                }
            }
            "div" => self.band = int(value) != 0,
            "tab" => self.tabs = value.split(',').map(int).collect(),
            _ => return false,
        }
        true
    }
    fn write(&mut self, text: &str) {
        self.begin();
        let codes = to_bytes(text);
        let mut rest = &codes[..];
        while !rest.is_empty() {
            if rest[0] == b'<' {
                if let Some(end) = rest.iter().position(|c| *c == b'>') {
                    if self.tag(&from_bytes(&rest[1..end])) {
                        rest = &rest[end + 1..];
                        continue;
                    }
                }
            }
            // What looks like a tag but is none is text.
            let next = rest.iter().skip(1).position(|c| *c == b'<');
            let (now, later) = rest.split_at(next.map_or(rest.len(), |i| i + 1));
            self.words(now);
            rest = later;
        }
        if !self.line.is_empty() {
            self.end_line();
        }
        let ends = self.page.images.iter().map(|(rect, _)| rect.end()[1]);
        self.page.height = ends.fold(self.pen[1], i32::max);
    }
}

impl Page {
    fn link_at(&self, at: [i32; 2]) -> Option<usize> {
        let mut pieces = self.pieces.iter().filter(|piece| piece.link.is_some());
        let found = pieces.find(|p| {
            let size = [p.width, p.font.height];
            Rect { at: p.at, size }.holds(at)
        });
        found.and_then(|piece| piece.link)
    }
}

impl Vm<Sim> {
    /// The laid out text of a control. A new width or profile breaks its lines
    /// anew.
    pub(super) fn page(&mut self, id: u32) -> Option<Rc<Page>> {
        let source = self.host.screen.shown(id);
        let (width, look) = (self.host.rect(id).size[0], self.look(id));
        if let Some(page) = self.host.screen.pages.get(&id) {
            let same = Rc::ptr_eq(&page.look, &look) && page.width == width;
            if same && page.source == source {
                return Some(page.clone());
            }
        }
        let style = Style {
            font: look.font.clone()?,
            color: None,
        };
        let [spacing] = self.host.ints(id, "lineSpacing");
        let mut writer = Writer {
            page: Page {
                source: source.clone(),
                width,
                look,
                pieces: Vec::new(),
                images: Vec::new(),
                bands: Vec::new(),
                links: Vec::new(),
                marks: Vec::new(),
                height: 0,
            },
            vm: self,
            spacing,
            style,
            kept: Vec::new(),
            link: None,
            justify: Justify::Left,
            margins: [0, width],
            tabs: Vec::new(),
            clip: None,
            band: false,
            pen: [0; 2],
            start: 0,
            line: Vec::new(),
            loose: 0,
        };
        writer.write(&source);
        let page = Rc::new(writer.page);
        self.host.screen.pages.insert(id, page.clone());
        Some(page)
    }
    /// Another text, and with it another height.
    pub(super) fn set_page(&mut self, id: u32, text: &str) {
        self.host.screen.control(id).text = text.into();
        self.fit_page(id);
    }
    pub(super) fn fit_page(&mut self, id: u32) {
        if !self.host.screen.is_awake(id) {
            return;
        }
        let Some(page) = self.page(id) else { return };
        if self.look(id).auto_height {
            let rect = self.host.rect(id);
            self.resize(id, rect.at, [rect.size[0], page.height]);
            let size = [rect.size[0], page.height];
            self.notify(id, "onResize", &size.map(|n| n.to_string().into()));
        }
    }
    /// The player clicked on a page.
    pub(super) fn follow_link(&mut self, id: u32, at: [i32; 2]) {
        let page = self.page(id);
        let url = page.and_then(|page| Some(page.links[page.link_at(at)?].clone()));
        if let Some(url) = url {
            self.notify(id, "onURL", &[url]);
        }
    }
}

pub(super) fn paint(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    p.back(area);
    let Some(page) = vm.page(area.id) else { return };
    let [left, top] = area.rect.at;
    for band in &page.bands {
        p.fill(band.moved(area.rect.at), area.look.fill[1]);
    }
    for (rect, image) in &page.images {
        p.image(image, rect.moved(area.rect.at).at, WHITE);
    }
    let over = vm.pointer_in(area).and_then(|at| page.link_at(at));
    let codes = &*vm.host.text(area.id, "allowColorChars") == "1";
    let colors = if codes { &area.look.colors[..] } else { &[] };
    let whole = p.clip;
    for piece in &page.pieces {
        let at = [left + piece.at[0], top + piece.at[1]];
        if at[1] >= whole.end()[1] || at[1] + piece.font.height < whole.at[1] {
            continue;
        }
        let lit = piece.link.is_some() && piece.link == over;
        let color = match piece.color {
            _ if lit => area.look.colors[1],
            color => color.unwrap_or(area.look.colors[0]),
        };
        if let Some(end) = piece.clip {
            let [x, y] = whole.at;
            let size = [left + end - x, whole.size[1]];
            p.clip = whole.within(Rect { at: [x, y], size });
        }
        let end = p.codes(&piece.font, at, &piece.codes, &mut Pen::new(color), colors);
        if piece.link.is_some() {
            let y = at[1] + piece.font.baseline + 1;
            p.fill(Rect::new(at[0], y, end - at[0], 1), color);
        }
        p.clip = whole;
    }
}

pub(super) const CALLS: &[Row] = &[
    ("GuiMLTextCtrl", "setText", |vm, a| {
        vm.set_page(this(a), &a[1]);
        ().into()
    }),
    ("GuiMLTextCtrl", "getText", |vm, a| {
        vm.host.screen.shown(this(a)).into()
    }),
    ("GuiMLTextCtrl", "addText", |vm, a| {
        let text = format!("{}{}", vm.host.screen.shown(this(a)), a[1]);
        vm.set_page(this(a), &text);
        ().into()
    }),
    ("GuiMLTextCtrl", "scrollToTop", |vm, a| {
        vm.reveal(this(a), Rect::default());
        ().into()
    }),
    ("GuiMLTextCtrl", "scrollToTag", |vm, a| {
        let id = this(a);
        let page = vm.page(id);
        let mark = page.and_then(|page| {
            let mut marks = page.marks.iter();
            marks.find(|(name, _)| *name == a[1]).map(|(_, y)| *y)
        });
        if let (Some(y), Some(view)) = (mark, vm.view_of(id)) {
            vm.reveal(id, Rect::new(0, y, 1, view.size[1]));
        }
        ().into()
    }),
    // Only editors show the cursor, and those are not built.
    ("GuiMLTextCtrl", "setCursorPosition", |_, _| true.into()),
];
