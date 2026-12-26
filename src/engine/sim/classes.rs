//! The original engine's class tree and built-in fields, from `classes.tsv`.
use super::data::Kind;
use crate::engine::hash::Table;
use std::rc::Rc;

const TABLE: &str = include_str!("classes.tsv");

/// Bytes of the longest name of a field.
const LONGEST_NAME: usize = 48;

pub struct Field {
    /// The same in every class that inherits the field.
    pub slot: usize,
    pub name: Rc<str>,
    pub kind: Kind,
    pub count: usize,
    pub words: Rc<[Rc<str>]>,
    defaults: Vec<Rc<str>>,
}
impl Field {
    pub fn default(&self, index: usize) -> Rc<str> {
        let value = self.defaults.get(index).or(self.defaults.last());
        value.cloned().unwrap_or_default()
    }
}

pub struct Class {
    pub name: Rc<str>,
    pub parent: Option<usize>,
    /// What scripts test with `getType` and `$TypeMasks`.
    pub mask: u32,
    /// Own and inherited fields by lower-case name.
    fields: Table<Box<str>, Rc<Field>>,
    /// Its own name and those of the classes above it.
    line: Vec<Rc<str>>,
}
impl Class {
    /// The case of the name doesn't matter.
    pub fn field(&self, name: &str) -> Option<&Rc<Field>> {
        // No name is longer than this.
        let mut lower = [0; LONGEST_NAME];
        let lower = lower.get_mut(..name.len())?;
        lower.copy_from_slice(name.as_bytes());
        lower.make_ascii_lowercase();
        self.fields.get(std::str::from_utf8(lower).ok()?)
    }
}

pub struct Classes {
    all: Vec<Class>,
    names: Table<Box<str>, usize>,
}
impl Classes {
    pub fn load() -> Self {
        let mut classes = Self {
            all: Vec::new(),
            names: Table::default(),
        };
        let mut slots = 0;
        for line in TABLE.lines().filter(|line| !line.starts_with('#')) {
            let columns: Vec<_> = line.split('\t').collect();
            if let ["", name, kind, count, defaults, ref words @ ..] = columns[..] {
                let class = classes.all.last_mut().expect("a class comes first");
                let key: Box<str> = name.to_ascii_lowercase().into();
                assert!(key.len() <= LONGEST_NAME, "{name}");
                let list = |text: &str| text.split('|').map(Rc::from).collect::<Vec<_>>();
                let field = match Kind::named(kind) {
                    Some(kind) => {
                        slots += 1;
                        Field {
                            slot: slots,
                            name: name.into(),
                            kind,
                            count: count.parse().expect("a field count"),
                            words: words.first().map(|w| list(w)).unwrap_or_default().into(),
                            defaults: list(defaults),
                        }
                    }
                    None => {
                        let inherited = &class.fields[&key];
                        Field {
                            slot: inherited.slot,
                            name: inherited.name.clone(),
                            kind: inherited.kind,
                            count: inherited.count,
                            words: inherited.words.clone(),
                            defaults: list(defaults),
                        }
                    }
                };
                class.fields.insert(key, field.into());
            } else {
                let parent = classes.find(columns[1]);
                let fields = parent.map(|p| classes.all[p].fields.clone());
                let name: Rc<str> = columns[0].into();
                let above = parent.map_or(&[][..], |p| &classes.all[p].line);
                let line = [std::slice::from_ref(&name), above].concat();
                let index = classes.all.len();
                classes
                    .names
                    .insert(columns[0].to_ascii_lowercase().into(), index);
                classes.all.push(Class {
                    name,
                    parent,
                    line,
                    mask: columns[2].parse().expect("a type mask"),
                    fields: fields.unwrap_or_default(),
                });
            }
        }
        classes
    }
    pub fn find(&self, name: &str) -> Option<usize> {
        self.names.get(&*name.to_ascii_lowercase()).copied()
    }
    pub fn get(&self, class: usize) -> &Class {
        &self.all[class]
    }
    pub fn iter(&self) -> impl Iterator<Item = &Class> {
        self.all.iter()
    }
    pub fn is_a(&self, class: usize, ancestor: &str) -> bool {
        let mut line = self.all[class].line.iter();
        line.any(|name| name.eq_ignore_ascii_case(ancestor))
    }
}
