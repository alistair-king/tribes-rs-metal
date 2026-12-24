//! The functions and methods the original executable offers to scripts, from
//! `calls.tsv`, with the argument counts it accepts.
use std::collections::HashMap;

const TABLE: &str = include_str!("../calls.tsv");

pub struct Calls {
    /// By lower-case class, empty for functions, and lower-case name.
    counts: HashMap<(String, String), (usize, usize)>,
}
impl Calls {
    pub fn load() -> Self {
        let mut calls = Self {
            counts: HashMap::new(),
        };
        for line in TABLE.lines().skip(1) {
            let row: Vec<_> = line.split('\t').collect();
            let (class, name) = (row[0].to_ascii_lowercase(), row[1].to_ascii_lowercase());
            let max = row[4].parse().unwrap_or(usize::MAX);
            let min = row[3].parse().expect("a count");
            calls.counts.insert((class, name), (min, max));
        }
        calls
    }
    pub fn arguments(&self, class: &str, name: &str) -> Option<(usize, usize)> {
        let key = (class.to_ascii_lowercase(), name.to_ascii_lowercase());
        self.counts.get(&key).copied()
    }
}
