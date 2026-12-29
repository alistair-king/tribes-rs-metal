//! Bits in the order of the original: the lowest bit of each byte first.
use super::Move;

/// Why a packet could not be read.
pub type Fault = String;
pub type Read<T> = Result<T, Fault>;

/// Kept from one text to the next, so that a shared start is sent only once.
type Before = Option<Vec<u8>>;

pub struct Reader<'a> {
    bytes: &'a [u8],
    pub pos: usize,
    before: Before,
}
impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self::at(bytes, 0)
    }
    /// Start at the bit `pos`.
    pub fn at(bytes: &'a [u8], pos: usize) -> Self {
        Self {
            bytes,
            pos,
            before: None,
        }
    }
    /// From here on, texts may start like the one before them.
    pub fn share_text(&mut self) {
        self.before = Some(Vec::new());
    }
    /// Bits that are left.
    pub fn left(&self) -> usize {
        (self.bytes.len() * 8).saturating_sub(self.pos)
    }
    /// Up to 32 bits.
    pub fn int(&mut self, width: usize) -> Read<u32> {
        debug_assert!(width <= 32);
        if width > self.left() {
            return Err("the data ends too early".into());
        }
        let (byte, shift) = (self.pos / 8, self.pos % 8);
        let mut word = [0; 8];
        let end = self.bytes.len().min(byte + 8);
        word[..end - byte].copy_from_slice(&self.bytes[byte..end]);
        self.pos += width;
        let mask = (1u64 << width) - 1;
        Ok(((u64::from_le_bytes(word) >> shift) & mask) as u32)
    }
    pub fn flag(&mut self) -> Read<bool> {
        Ok(self.int(1)? != 0)
    }
    /// A sign, then the amount.
    pub fn signed(&mut self, width: usize) -> Read<i32> {
        let negative = self.flag()?;
        let amount = self.int(width - 1)? as i32;
        Ok(if negative { -amount } else { amount })
    }
    /// From 0 to 1.
    pub fn part(&mut self, width: usize) -> Read<f32> {
        Ok(self.int(width)? as f32 / most(width))
    }
    /// From -1 to 1.
    pub fn both(&mut self, width: usize) -> Read<f32> {
        Ok(self.int(width)? as f32 * 2. / most(width) - 1.)
    }
    pub fn float(&mut self) -> Read<f32> {
        let value = f32::from_bits(self.int(32)?);
        Ok(if value.is_finite() { value } else { 0. })
    }
    pub fn point(&mut self) -> Read<[f32; 3]> {
        Ok([self.float()?, self.float()?, self.float()?])
    }
    /// A direction as two angles. The first takes one bit more.
    pub fn direction(&mut self, width: usize) -> Read<[f32; 3]> {
        let around = self.both(width + 1)? * std::f32::consts::PI;
        let up = self.both(width)? * std::f32::consts::FRAC_PI_2;
        Ok([around.sin() * up.cos(), around.cos() * up.cos(), up.sin()])
    }
    /// A place, exact or in steps of `step` from `origin`.
    pub fn near(&mut self, origin: [f32; 3], step: f32) -> Read<[f32; 3]> {
        let width = match self.int(2)? {
            0 => 16,
            1 => 18,
            2 => 20,
            _ => return self.point(),
        };
        let mut place = origin;
        for n in &mut place {
            *n += self.signed(width)? as f32 * step;
        }
        Ok(place)
    }
    pub fn movement(&mut self) -> Read<Move> {
        Move::read(self).ok_or_else(|| "a move is out of range".into())
    }
    pub fn text(&mut self) -> Read<String> {
        let Some(before) = self.before.take() else {
            return Ok(plain(&self.letters()?));
        };
        let shared = if self.flag()? {
            self.int(8)? as usize
        } else {
            0
        };
        let mut text = before;
        // The original reads what an earlier, longer text left behind.
        text.resize(shared, 0);
        text.extend(self.letters()?);
        let out = plain(&text);
        self.before = Some(text);
        Ok(out)
    }
    /// A text that isn't packed, after its length in so many bits.
    pub fn plain(&mut self, width: usize) -> Read<String> {
        let length = self.int(width)?;
        let letters = (0..length).map(|_| Ok(self.int(8)? as u8));
        Ok(plain(&letters.collect::<Read<Vec<_>>>()?))
    }
    fn letters(&mut self) -> Read<Vec<u8>> {
        let packed = self.flag()?;
        let length = self.int(8)? as usize;
        let tree = &*letters::TREE;
        (0..length)
            .map(|_| {
                if packed {
                    let mut node = tree.len() + 255;
                    while node >= 256 {
                        node = tree[node - 256][self.int(1)? as usize].into();
                    }
                    Ok(node as u8)
                } else {
                    Ok(self.int(8)? as u8)
                }
            })
            .collect()
    }
}

/// The original cuts numbers off instead of rounding them. This much is added
/// first, so that a number that came as bits gives the same bits again.
const NUDGE: f64 = 0.02;
/// Shared starts of texts shorter than this aren't worth it.
const LEAST_SHARED: usize = 3;
const LONGEST_TEXT: usize = 255;

#[derive(Default)]
pub struct Writer {
    pub bytes: Vec<u8>,
    pub pos: usize,
    before: Before,
}
impl Writer {
    pub fn share_text(&mut self) {
        self.before = Some(Vec::new());
    }
    /// Take back what was written after this place.
    pub fn back_to(&mut self, pos: usize) {
        self.pos = pos;
        self.bytes.truncate(pos.div_ceil(8));
        if let Some(last) = self.bytes.last_mut().filter(|_| !pos.is_multiple_of(8)) {
            *last &= (1 << (pos % 8)) - 1;
        }
    }
    pub fn int(&mut self, value: u32, width: usize) {
        self.bytes.resize((self.pos + width).div_ceil(8), 0);
        for i in 0..width {
            let bit = (value >> i & 1) as u8;
            self.bytes[self.pos / 8] |= bit << (self.pos % 8);
            self.pos += 1;
        }
    }
    pub fn flag(&mut self, on: bool) {
        self.int(on.into(), 1);
    }
    pub fn signed(&mut self, value: i32, width: usize) {
        self.flag(value < 0);
        self.int(value.unsigned_abs(), width - 1);
    }
    pub fn part(&mut self, value: f64, width: usize) {
        let steps = value.clamp(0., 1.) * f64::from(most(width));
        // So fine steps are beyond what these numbers can tell apart.
        let nudge = if width > 16 { 0.5 } else { NUDGE };
        self.int((steps + nudge) as u32, width);
    }
    pub fn both(&mut self, value: f64, width: usize) {
        self.part((value + 1.) / 2., width);
    }
    pub fn float(&mut self, value: f32) {
        self.int(value.to_bits(), 32);
    }
    pub fn point(&mut self, place: [f32; 3]) {
        place.into_iter().for_each(|n| self.float(n));
    }
    pub fn direction(&mut self, way: [f32; 3], width: usize) {
        let [x, y, z] = way.map(f64::from);
        self.both(x.atan2(y) / std::f64::consts::PI, width + 1);
        let up = z.atan2(x.hypot(y)) / std::f64::consts::FRAC_PI_2;
        self.both(up, width);
    }
    pub fn near(&mut self, place: [f32; 3], origin: [f32; 3], step: f32) {
        let step = f64::from(step);
        let way: [f64; 3] =
            std::array::from_fn(|i| (f64::from(place[i]) - f64::from(origin[i])) / step);
        let far = way.iter().map(|n| n * n).sum::<f64>().sqrt();
        let widths = [16, 18, 20];
        let fits = widths
            .iter()
            .position(|width| far < f64::from(1 << (width - 1)));
        self.int(fits.unwrap_or(3) as u32, 2);
        let Some(fits) = fits else {
            return self.point(place);
        };
        for n in way {
            self.signed((n + NUDGE.copysign(n)) as i32, widths[fits]);
        }
    }
    pub fn text(&mut self, text: &str) {
        let mut text = crate::vm::to_bytes(text);
        text.truncate(LONGEST_TEXT);
        let mut shared = 0;
        if let Some(before) = self.before.replace(text.clone()) {
            let alike = before.iter().zip(&text).take_while(|(a, b)| a == b);
            shared = alike.count();
            let worth = shared >= LEAST_SHARED;
            self.flag(worth);
            if worth {
                self.int(shared as u32, 8);
            } else {
                shared = 0;
            }
        } else {
            self.before = None;
        }
        self.letters(&text[shared..]);
    }
    pub fn plain(&mut self, text: &str, width: usize, most: usize) {
        let mut text = crate::vm::to_bytes(text);
        text.truncate(most);
        self.int(text.len() as u32, width);
        text.iter().for_each(|letter| self.int((*letter).into(), 8));
    }
    fn letters(&mut self, text: &[u8]) {
        let codes = &*letters::CODES;
        let packed: usize = text.iter().map(|b| codes[usize::from(*b)].len()).sum();
        let packs = packed < text.len() * 8;
        self.flag(packs);
        self.int(text.len() as u32, 8);
        for letter in text {
            if packs {
                codes[usize::from(*letter)]
                    .iter()
                    .for_each(|bit| self.flag(*bit));
            } else {
                self.int((*letter).into(), 8);
            }
        }
    }
}
fn most(width: usize) -> f32 {
    ((1u32 << width) - 1) as f32
}
fn plain(bytes: &[u8]) -> String {
    crate::vm::from_bytes(bytes)
}

mod letters {
    use std::sync::LazyLock;

    /// The way from the root to each letter.
    pub static CODES: LazyLock<Vec<Vec<bool>>> = LazyLock::new(|| {
        let mut codes = vec![Vec::new(); 256];
        let mut open = vec![(TREE.len() + 255, Vec::new())];
        while let Some((node, way)) = open.pop() {
            if node < 256 {
                codes[node] = way;
                continue;
            }
            for (turn, next) in TREE[node - 256].into_iter().enumerate() {
                let way = way.iter().copied().chain([turn == 1]).collect();
                open.push((next.into(), way));
            }
        }
        codes
    });

    /// Pairs of nodes. Those below 256 are letters, the last one is the root.
    pub static TREE: LazyLock<Vec<[u16; 2]>> = LazyLock::new(|| {
        let counts = include_str!("letters.txt").lines();
        let counts = counts.filter(|line| !line.starts_with('#'));
        let counts = counts.flat_map(str::split_ascii_whitespace);
        let mut nodes: Vec<(u64, u16)> = (0..)
            .zip(counts)
            .map(|(letter, count)| {
                let count: u64 = count.parse().expect("a number");
                let common = u64::from((letter as u8).is_ascii_alphanumeric());
                (count + common + 1, letter)
            })
            .collect();
        let mut tree = Vec::with_capacity(255);
        // The two rarest join. The first of equals wins, the pair takes the
        // place of the earlier one and the last node fills the gap.
        while nodes.len() > 1 {
            let least = |skip: usize, nodes: &[(u64, u16)]| {
                let all = (0..nodes.len()).filter(|i| *i != skip);
                all.min_by_key(|i| nodes[*i].0).expect("two nodes")
            };
            let a = least(usize::MAX, &nodes);
            let b = least(a, &nodes);
            tree.push([nodes[a].1, nodes[b].1]);
            nodes[a.min(b)] = (nodes[a].0 + nodes[b].0, 255 + tree.len() as u16);
            nodes.swap_remove(a.max(b));
        }
        tree
    });
}
