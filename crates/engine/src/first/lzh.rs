//! LZHUF, which packs the ground: a window over what came before, and a Huffman
//! tree that changes with every letter. Haruyasu Yoshizaki published it in 1988.
use crate::invalid;
use std::io;

const WINDOW: usize = 4096;
/// The longest copy, and the longest that isn't worth it.
const LONGEST: usize = 60;
const TOO_SHORT: usize = 2;
/// All bytes, and one letter for each length of a copy.
const LETTERS: usize = 256 - TOO_SHORT + LONGEST;
const NODES: usize = LETTERS * 2 - 1;
const ROOT: usize = NODES - 1;
/// The tree is halved when its root has counted this far.
const MOST: u16 = 0x8000;
/// How many bits the upper part of a distance has, and how many of the 64
/// values have that length.
const DISTANCES: [(u32, u32); 6] = [(3, 1), (4, 3), (5, 8), (6, 12), (7, 24), (8, 16)];

/// Nodes are sorted by count. Two that belong together stand side by side, so a
/// parent only knows the first. Children from `NODES` on are letters.
struct Tree {
    count: [u16; NODES + 1],
    parent: [usize; NODES + LETTERS],
    child: [usize; NODES],
}
impl Tree {
    fn new() -> Self {
        let mut tree = Self {
            count: [1; NODES + 1],
            parent: [0; NODES + LETTERS],
            child: [0; NODES],
        };
        for letter in 0..LETTERS {
            tree.child[letter] = letter + NODES;
            tree.parent[letter + NODES] = letter;
        }
        tree.join();
        tree.count[NODES] = u16::MAX;
        tree
    }
    /// Build the upper nodes in the plain order of the first tree.
    fn join(&mut self) {
        for (pair, node) in (LETTERS..NODES).enumerate() {
            let first = pair * 2;
            self.count[node] = self.count[first] + self.count[first + 1];
            self.child[node] = first;
            self.parent[first] = node;
            self.parent[first + 1] = node;
        }
    }
    fn halve(&mut self) {
        let mut letters = 0;
        for i in 0..NODES {
            if self.child[i] >= NODES {
                self.count[letters] = self.count[i].div_ceil(2);
                self.child[letters] = self.child[i];
                letters += 1;
            }
        }
        for (pair, node) in (LETTERS..NODES).enumerate() {
            let first = pair * 2;
            let count = self.count[first] + self.count[first + 1];
            let at = self.count[..node].partition_point(|n| *n <= count);
            self.count.copy_within(at..node, at + 1);
            self.child.copy_within(at..node, at + 1);
            self.count[at] = count;
            self.child[at] = first;
        }
        for i in 0..NODES {
            self.adopt(i);
        }
    }
    /// Tell the children of a node where it is.
    fn adopt(&mut self, node: usize) {
        let child = self.child[node];
        self.parent[child] = node;
        if child < NODES {
            self.parent[child + 1] = node;
        }
    }
    fn count_letter(&mut self, letter: usize) {
        if self.count[ROOT] == MOST {
            self.halve();
        }
        let mut node = self.parent[letter + NODES];
        loop {
            self.count[node] += 1;
            let count = self.count[node];
            // Keep the order: change places with the last smaller one.
            let mut last = node;
            while last < ROOT && self.count[last + 1] < count {
                last += 1;
            }
            if last != node {
                self.count.swap(node, last);
                self.child.swap(node, last);
                self.adopt(node);
                self.adopt(last);
                node = last;
            }
            if node == ROOT {
                return;
            }
            node = self.parent[node];
        }
    }
}

struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl Bits<'_> {
    fn next(&mut self) -> io::Result<usize> {
        let byte = self.bytes.get(self.at / 8);
        let byte = byte.ok_or_else(|| invalid("packed ground ends too early"))?;
        let bit = byte >> (7 - self.at % 8) & 1;
        self.at += 1;
        Ok(bit.into())
    }
    fn number(&mut self, bits: u32) -> io::Result<usize> {
        (0..bits).try_fold(0, |n, _| Ok(n << 1 | self.next()?))
    }
    /// Short codes stand for near places.
    fn distance(&mut self) -> io::Result<usize> {
        let (mut code, mut first, mut value, mut length) = (0, 0, 0, 0);
        for (bits, many) in DISTANCES {
            let more = bits - length;
            code = code << more | self.number(more)?;
            first <<= more;
            length = bits;
            if code < first + many as usize {
                return Ok((value + code - first) << 6 | self.number(6)?);
            }
            first += many as usize;
            value += many as usize;
        }
        Err(invalid("bad distance in packed ground"))
    }
}

/// Unpack this many bytes. Also says how many were read.
pub(crate) fn unpack(bytes: &[u8], size: usize) -> io::Result<(Vec<u8>, usize)> {
    let mut bits = Bits { bytes, at: 0 };
    let mut tree = Tree::new();
    // Copies can reach before the start, where the window holds spaces.
    let mut out = vec![b' '; WINDOW];
    let end = WINDOW + size;
    while out.len() < end {
        let mut node = tree.child[ROOT];
        while node < NODES {
            node = tree.child[node + bits.next()?];
        }
        let letter = node - NODES;
        tree.count_letter(letter);
        if let Ok(byte) = u8::try_from(letter) {
            out.push(byte);
            continue;
        }
        let from = out.len() - 1 - bits.distance()?;
        for i in from..from + letter - 255 + TOO_SHORT {
            out.push(out[i]);
        }
    }
    out.truncate(end);
    Ok((out.split_off(WINDOW), bits.at.div_ceil(8)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_text() {
        // Packed by a separate program that follows the published one.
        let packed = include!("lzh.txt");
        let text = "The quick brown fox. ".repeat(3) + "0123456789" + &" ".repeat(70);
        let (bytes, used) = unpack(&packed, text.len()).unwrap();
        assert_eq!(String::from_utf8(bytes).unwrap(), text);
        assert_eq!(used, packed.len());
        assert!(unpack(&packed[..packed.len() - 1], text.len()).is_err());
    }
}
