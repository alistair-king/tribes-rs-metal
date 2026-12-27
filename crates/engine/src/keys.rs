//! Names that scripts use for keys.
use super::draw::{ALT, CTRL, SHIFT};

/// In the order that scripts write them.
const MODIFIERS: [(u32, &str); 3] = [(SHIFT, "shift "), (CTRL, "ctrl "), (ALT, "alt ")];

/// Other names that scripts may use for the same key.
const ALIASES: &[(&str, &str)] = &[
    ("`", "grave"),
    ("tilde", "grave"),
    ("minus", "-"),
    ("equals", "="),
    ("lbracket", "["),
    ("rbracket", "]"),
    ("backslash", "\\"),
    ("semicolon", ";"),
    ("apostrophe", "'"),
    ("comma", ","),
    ("period", "."),
    ("slash", "/"),
];

/// One spelling for each action: lower case, with the names that a system uses.
pub fn spelling(action: &str) -> String {
    let action = action.to_ascii_lowercase();
    let start = action.rfind(' ').map_or(0, |at| at + 1);
    match ALIASES.iter().find(|(other, _)| *other == &action[start..]) {
        Some((_, name)) => format!("{}{name}", &action[..start]),
        None => action,
    }
}
/// `ctrl f` and the like. A modifier key itself has no prefix.
pub fn with_modifiers(name: &str, bits: u32) -> String {
    let own = ["shift", "control", "alt"]
        .iter()
        .any(|m| name.ends_with(m));
    let held = MODIFIERS.iter().filter(|(bit, _)| bits & bit != 0 && !own);
    held.map(|(_, prefix)| *prefix).chain([name]).collect()
}
