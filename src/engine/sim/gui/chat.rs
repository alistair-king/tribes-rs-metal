//! Lists of messages, and the controls that show them.
use super::{
    super::{
        methods::{add_rows, this, Row},
        Sim,
    },
    art::Font,
    layout::int,
    paint::{Area, Painter, Pen},
    Rect,
};
use crate::engine::vm::{from_bytes, to_bytes, Objects, Value, Vm};
use std::rc::Rc;

/// Text and the number that a script gave it.
pub(super) type Line = (Rc<str>, i32);

/// Break text into lines. All but the first are `indent` pixels shorter.
fn wrap(font: &Font, codes: &[u8], width: i32, indent: i32) -> Vec<[usize; 2]> {
    let mut lines = Vec::new();
    let (mut start, mut space, mut wide) = (0, None, 0);
    let mut i = 0;
    while i < codes.len() {
        if codes[i] == b'\n' {
            lines.push([start, i]);
            (start, space, wide) = (i + 1, None, 0);
            i += 1;
            continue;
        }
        wide += font.advance(codes[i]);
        let room = if lines.is_empty() {
            width
        } else {
            width - indent
        };
        if wide > room && i > start && codes[i] != b' ' {
            // Without a space the word breaks here.
            let end = space.map_or(i, |space| space + 1);
            lines.push([start, end]);
            (start, space, wide) = (end, None, 0);
            i = end;
            continue;
        }
        if codes[i] == b' ' {
            space = Some(i);
        }
        i += 1;
    }
    lines.push([start, codes.len()]);
    lines
}

impl Vm<Sim> {
    fn lines(&mut self, vector: u32) -> &mut Vec<Line> {
        self.host.screen.vectors.entry(vector).or_default()
    }
    /// Show a change in all controls that belong to a list.
    fn messages_changed(&mut self, vector: u32) {
        let views = self.host.screen.attached.iter();
        let views = views.filter(|(_, other)| **other == vector);
        for id in views.map(|(id, _)| *id).collect::<Vec<_>>() {
            let bottom = self.is_at_bottom(id);
            self.fit_messages(id);
            if bottom {
                self.show_bottom(id);
            }
        }
    }
    pub(super) fn fit_messages(&mut self, id: u32) {
        let rect = self.host.rect(id);
        let Some(font) = self.look(id).font.clone() else {
            return;
        };
        let [spacing, indent] =
            ["lineSpacing", "lineContinuedIndex"].map(|name| self.host.ints::<1>(id, name)[0]);
        let count: usize = self
            .messages(id)
            .iter()
            .map(|(text, _)| wrap(&font, &to_bytes(text), rect.size[0], indent).len())
            .sum();
        let height = count as i32 * (font.height + spacing);
        self.resize(id, rect.at, [rect.size[0], height]);
    }
    fn messages(&mut self, id: u32) -> Vec<Line> {
        let vector = self.host.screen.attached.get(&id).copied();
        vector.map(|v| self.lines(v).clone()).unwrap_or_default()
    }
}

pub(super) fn paint(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    p.back(area);
    let Some(font) = area.look.font.clone() else {
        return;
    };
    let [spacing, indent] =
        ["lineSpacing", "lineContinuedIndex"].map(|name| vm.host.ints::<1>(area.id, name)[0]);
    let matches = (0..16).map(|i| vm.host.text_at(area.id, "allowedmatches", &i.to_string()));
    let matches: Vec<_> = matches.filter(|m| !m.is_empty()).collect();
    let [x, mut y] = area.rect.at;
    for (text, _) in vm.messages(area.id) {
        let codes = to_bytes(&text);
        let mut pen = Pen::new(area.look.colors[0]);
        for (i, [start, end]) in wrap(&font, &codes, area.rect.size[0], indent)
            .into_iter()
            .enumerate()
        {
            let x = if i > 0 { x + indent } else { x };
            let seen = y < p.clip.end()[1] && y + font.height > p.clip.at[1];
            if seen {
                p.codes(
                    &font,
                    [x, y],
                    &codes[start..end],
                    &mut pen,
                    &area.look.colors,
                );
                for (from, to) in links(&codes[start..end], &matches) {
                    let part = |codes: &[u8]| font.width(&from_bytes(codes));
                    let left = x + part(&codes[start..start + from]);
                    let wide = part(&codes[start + from..start + to]);
                    let line = Rect::new(left, y + font.baseline + 1, wide, 1);
                    p.fill(line, vm.color(area.id, "matchColor"));
                }
            } else {
                pen.pass(&codes[start..end], &area.look.colors);
            }
            y += font.height + spacing;
        }
    }
}
/// Words that start like `http:`.
fn links(codes: &[u8], starts: &[Rc<str>]) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut from = 0;
    for word in codes.split(|c| b" \t\n".contains(c)) {
        let text = from_bytes(word).to_ascii_lowercase();
        let link = starts
            .iter()
            .find_map(|start| text.find(&format!("{}:", start.to_ascii_lowercase())));
        if let Some(at) = link {
            found.push((from + at, from + word.len()));
        }
        from += word.len() + 1;
    }
    found
}

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}
fn line(vm: &mut Vm<Sim>, a: &[Rc<str>]) -> Option<Line> {
    let i = usize::try_from(int(&a[1])).ok()?;
    vm.lines(this(a)).get(i).cloned()
}
/// Put a line before the line `at`.
fn insert(vm: &mut Vm<Sim>, id: u32, at: usize, text: &Rc<str>, tag: Option<&Rc<str>>) {
    let line = (text.clone(), tag.map_or(0, |tag| int(tag)));
    vm.lines(id).insert(at, line);
    vm.messages_changed(id);
}
fn remove(vm: &mut Vm<Sim>, id: u32, at: Option<usize>) -> Value {
    let count = vm.lines(id).len();
    let at = at.filter(|at| *at < count);
    if let Some(at) = at {
        vm.lines(id).remove(at);
        vm.messages_changed(id);
    }
    at.is_some().into()
}

const CALLS: &[Row] = &[
    ("MessageVector", "clear", |vm, a| {
        vm.lines(this(a)).clear();
        vm.messages_changed(this(a));
        ().into()
    }),
    ("MessageVector", "pushBackLine", |vm, a| {
        let count = vm.lines(this(a)).len();
        insert(vm, this(a), count, &a[1], a.get(2));
        ().into()
    }),
    ("MessageVector", "pushFrontLine", |vm, a| {
        insert(vm, this(a), 0, &a[1], a.get(2));
        ().into()
    }),
    ("MessageVector", "insertLine", |vm, a| {
        let count = vm.lines(this(a)).len();
        let at = usize::try_from(int(&a[1])).ok().filter(|at| *at <= count);
        if let (Some(at), Some(text)) = (at, a.get(2)) {
            insert(vm, this(a), at, text, a.get(3));
        }
        at.is_some().into()
    }),
    ("MessageVector", "deleteLine", |vm, a| {
        remove(vm, this(a), usize::try_from(int(&a[1])).ok())
    }),
    ("MessageVector", "popBackLine", |vm, a| {
        let last = vm.lines(this(a)).len().checked_sub(1);
        remove(vm, this(a), last)
    }),
    ("MessageVector", "popFrontLine", |vm, a| {
        remove(vm, this(a), Some(0))
    }),
    ("MessageVector", "getNumLines", |vm, a| {
        vm.lines(this(a)).len().into()
    }),
    ("MessageVector", "getLineText", |vm, a| {
        line(vm, a).map(|(text, _)| text).unwrap_or_default().into()
    }),
    ("MessageVector", "getLineTag", |vm, a| {
        line(vm, a).map_or(0, |(_, tag)| tag).into()
    }),
    ("MessageVector", "getLineIndexByTag", |vm, a| {
        let mut lines = vm.lines(this(a)).iter();
        let found = lines.position(|(_, tag)| *tag == int(&a[1]));
        found.map_or(-1, |i| i as i32).into()
    }),
    ("MessageVector", "getLineTextByTag", |vm, a| {
        let mut lines = vm.lines(this(a)).iter();
        let found = lines.find(|(_, tag)| *tag == int(&a[1]));
        found
            .map(|(text, _)| text.clone())
            .unwrap_or_default()
            .into()
    }),
    ("GuiMessageVectorCtrl", "attach", |vm, a| {
        let vector = vm.host.find(&a[1]);
        let vector = vector.filter(|id| vm.host.is_a(*id, "MessageVector"));
        if let Some(vector) = vector {
            vm.host.screen.attached.insert(this(a), vector);
            vm.fit_messages(this(a));
            vm.show_bottom(this(a));
        }
        vector.is_some().into()
    }),
    ("GuiMessageVectorCtrl", "detach", |vm, a| {
        vm.host.screen.attached.remove(&this(a));
        ().into()
    }),
];

#[test]
fn long_messages_continue_below() {
    let font = Font::even(10);
    let lines = |text: &str, width| {
        let codes = to_bytes(text);
        let lines = wrap(&font, &codes, width, 10).into_iter();
        let lines = lines.map(|[start, end]| from_bytes(&codes[start..end]));
        lines.collect::<Vec<_>>()
    };
    assert_eq!(lines("one two three", 80), ["one two ", "three"]);
    // Later lines have one letter less room.
    assert_eq!(lines("abcdefg", 40), ["abcd", "efg"]);
    assert_eq!(lines("ab\ncd", 80), ["ab", "cd"]);
    assert_eq!(lines("", 80), [""]);
}
