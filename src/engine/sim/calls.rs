//! The functions and methods the original executable offers to scripts, from
//! `calls.tsv`, with the argument counts it accepts.
use std::collections::HashMap;

const TABLE: &str = include_str!("../calls.tsv");
/// Functions that scripts can call here, but that do less than in the original.
const GAPS: &str = include_str!("gaps.tsv");

/// One of them. Its state is `stub`, `partial`, or `ignored` if there is
/// nothing to do on a Mac or today.
pub struct Gap {
    pub class: &'static str,
    pub name: &'static str,
    pub state: &'static str,
    pub note: &'static str,
}
pub fn gaps() -> impl Iterator<Item = Gap> {
    GAPS.lines().skip(1).map(|line| {
        let mut row = line.split('\t');
        let mut next = || row.next().expect("four columns");
        Gap {
            class: next(),
            name: next(),
            state: next(),
            note: next(),
        }
    })
}
pub fn gap(class: &str, name: &str) -> Option<Gap> {
    let mut gaps = gaps();
    gaps.find(|g| g.class.eq_ignore_ascii_case(class) && g.name.eq_ignore_ascii_case(name))
}
/// How many of the original's functions are here. Whether one of those that
/// are done does everything right is for tests to say.
#[derive(Default)]
pub struct Compatibility {
    pub done: usize,
    pub ignored: usize,
    pub missing: usize,
    /// Stubs and those that are done in part.
    pub gaps: Vec<Gap>,
}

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
    pub fn names(&self) -> impl Iterator<Item = (&str, &str)> {
        self.counts.keys().map(|(class, name)| (&**class, &**name))
    }
    pub fn arguments(&self, class: &str, name: &str) -> Option<(usize, usize)> {
        let key = (class.to_ascii_lowercase(), name.to_ascii_lowercase());
        self.counts.get(&key).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn sources(folder: &Path, all: &mut String) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, all);
            } else if path.extension().is_some_and(|e| e == "rs") {
                all.push_str(&std::fs::read_to_string(path).unwrap());
            }
        }
    }
    /// A function that does nothing must be in `gaps.tsv`.
    #[test]
    fn functions_without_effect_are_listed() {
        let mut all = String::new();
        sources(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src/engine"),
            &mut all,
        );
        let answers =
            ["()", "true", "false", "\"\"", "0u32", "0"].map(|a| format!("|_, _| {a}.into()"));
        let mut found = 0;
        for line in all
            .lines()
            .map(str::trim)
            .filter(|line| line.starts_with("(\""))
        {
            let empty = line.contains("|_, _| Value::default()");
            if !empty && !answers.iter().any(|answer| line.contains(answer)) {
                continue;
            }
            let quoted: Vec<_> = line.split('"').collect();
            let (class, name) = match quoted[2] {
                ", " => (quoted[1], quoted[3]),
                _ => ("", quoted[1]),
            };
            found += 1;
            assert!(gap(class, name).is_some(), "{class} {name}");
        }
        assert!(found > 50, "{found}");
        let calls = Calls::load();
        for gap in gaps() {
            assert!(
                ["stub", "partial", "ignored"].contains(&gap.state),
                "{}",
                gap.name
            );
            assert!(
                calls.arguments(gap.class, gap.name).is_some(),
                "{}",
                gap.name
            );
        }
    }
}
