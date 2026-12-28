//! Texts with marks in them, such as `<f1>` for the second font.
use super::art::Font;
use crate::vm::{from_bytes, number::to_int};
use std::rc::Rc;

/// Spacing is in halves of a line.
const USUAL_SPACING: i32 = 2;

pub enum Piece {
    Text {
        font: Rc<Font>,
        at: [i32; 2],
        letters: Vec<u8>,
    },
    Picture {
        name: String,
        at: [i32; 2],
    },
}
impl Piece {
    fn at(&mut self) -> &mut [i32; 2] {
        match self {
            Self::Text { at, .. } | Self::Picture { at, .. } => at,
        }
    }
}
struct Writer<'a> {
    fonts: &'a [Rc<Font>],
    font: usize,
    /// The left and right margins, and those beside a picture down to a height.
    margins: [i32; 2],
    beside: Option<(i32, i32)>,
    at: [i32; 2],
    spacing: i32,
    is_centred: bool,
    /// The first piece of this line.
    line: usize,
    pieces: Vec<Piece>,
    lowest: i32,
}
impl Writer<'_> {
    fn left(&self) -> i32 {
        match self.beside {
            Some((right, bottom)) if self.at[1] < bottom => right.max(self.margins[0]),
            _ => self.margins[0],
        }
    }
    fn end_line(&mut self) {
        if self.is_centred {
            let more = (self.margins[1] - self.at[0]).max(0) / 2;
            for piece in &mut self.pieces[self.line..] {
                piece.at()[0] += more;
            }
        }
        self.at[1] += self.spacing * self.fonts[self.font].height / USUAL_SPACING;
        self.at[0] = self.left();
        self.line = self.pieces.len();
    }
    /// Letters up to and including spaces stay together.
    fn word(&mut self, letters: &[u8]) {
        let font = &self.fonts[self.font];
        let seen = letters.trim_ascii_end();
        if self.at[0] > self.left() && self.at[0] + font.width_of(seen) > self.margins[1] {
            self.end_line();
        }
        let font = self.fonts[self.font].clone();
        let wide = font.width_of(letters);
        self.lowest = self.lowest.max(self.at[1] + font.height + 4);
        self.pieces.push(Piece::Text {
            font,
            at: self.at,
            letters: letters.to_vec(),
        });
        self.at[0] += wide;
    }
    fn mark(&mut self, mark: &str, picture: &mut dyn FnMut(&str) -> [i32; 2]) {
        let mut letters = mark.chars();
        let kind = letters.next().unwrap_or_default().to_ascii_lowercase();
        let rest = letters.as_str();
        let number = to_int(rest) as i32;
        let space = self.fonts[0].step(b' ');
        match kind {
            'f' => {
                let font = usize::try_from(number).unwrap_or(0);
                self.font = if font < self.fonts.len() { font } else { 0 };
            }
            's' => self.spacing = number.max(USUAL_SPACING),
            'n' => self.end_line(),
            'j' => self.is_centred = rest.starts_with(['c', 'C']),
            'l' => {
                self.margins[0] = number.max(0) * space;
                self.at[0] = self.at[0].max(self.left());
            }
            'r' => self.margins[1] -= number.max(0) * space,
            'b' => {
                let (place, name) = rest.split_once(':').unwrap_or(("4,0", rest));
                let (x, y) = place.split_once(',').unwrap_or((place, "0"));
                let at = [self.at[0] + to_int(x) as i32, self.at[1] + to_int(y) as i32];
                let size = picture(name);
                self.pieces.push(Piece::Picture {
                    name: name.to_owned(),
                    at,
                });
                self.at[0] = at[0] + size[0] + space;
                self.lowest = self.lowest.max(at[1] + size[1]);
                self.beside = Some((self.at[0], at[1] + size[1]));
            }
            _ => {}
        }
    }
}

/// Lay out a text in a width. Returns its height as well.
pub fn lay_out(
    text: &[u8],
    width: i32,
    fonts: &[Rc<Font>],
    mut picture: impl FnMut(&str) -> [i32; 2],
) -> (Vec<Piece>, i32) {
    if fonts.is_empty() {
        return (Vec::new(), 0);
    }
    let mut writer = Writer {
        fonts,
        font: 0,
        margins: [0, width - 1],
        beside: None,
        at: [0; 2],
        spacing: USUAL_SPACING,
        is_centred: false,
        line: 0,
        pieces: Vec::new(),
        lowest: 0,
    };
    let mut rest = text;
    while let Some(first) = rest.first() {
        let next = |of: &[u8]| rest.iter().position(|letter| of.contains(letter));
        let used = match first {
            b'<' => {
                let end = next(b">").unwrap_or(rest.len());
                writer.mark(&from_bytes(&rest[1..end]), &mut picture);
                end + 1
            }
            b'\n' => {
                writer.end_line();
                1
            }
            b'\t' => {
                writer.at[0] += 3 * fonts[0].step(b' ');
                1
            }
            _ => {
                let end = next(b"<\n\t").unwrap_or(rest.len());
                let space = rest[..end].iter().position(|letter| *letter == b' ');
                let end = space.map_or(end, |space| space + 1);
                writer.word(&rest[..end]);
                end
            }
        };
        rest = rest.get(used..).unwrap_or_default();
    }
    writer.end_line();
    (writer.pieces, writer.lowest)
}
/// Put the values of variables where the text names them.
pub fn fill_in(text: &str, value: impl Fn(&str) -> Rc<str>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("<v").or_else(|| rest.find("<V")) {
        let Some(end) = rest[start..].find('>') else {
            break;
        };
        out += &rest[..start];
        out += &value(&rest[start + 2..start + end]);
        rest = &rest[start + end + 1..];
    }
    out + rest
}
