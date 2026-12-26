//! Names that scripts use for the keys of a Mac keyboard.

/// Modifier bits as the window reports them, and their names in the order that
/// scripts write them.
/// The bit for a held shift key.
pub const SHIFT: u32 = 1 << 1;
const MODIFIERS: [(u32, &str); 3] = [(SHIFT, "shift "), (1 << 2, "ctrl "), (1 << 3, "alt ")];

/// Key codes of the layout's physical keys.
const KEYS: &[(u32, &str)] = &[
    (0, "a"),
    (1, "s"),
    (2, "d"),
    (3, "f"),
    (4, "h"),
    (5, "g"),
    (6, "z"),
    (7, "x"),
    (8, "c"),
    (9, "v"),
    (11, "b"),
    (12, "q"),
    (13, "w"),
    (14, "e"),
    (15, "r"),
    (16, "y"),
    (17, "t"),
    (18, "1"),
    (19, "2"),
    (20, "3"),
    (21, "4"),
    (22, "6"),
    (23, "5"),
    (24, "="),
    (25, "9"),
    (26, "7"),
    (27, "-"),
    (28, "8"),
    (29, "0"),
    (30, "]"),
    (31, "o"),
    (32, "u"),
    (33, "["),
    (34, "i"),
    (35, "p"),
    (36, "return"),
    (37, "l"),
    (38, "j"),
    (39, "'"),
    (40, "k"),
    (41, ";"),
    (42, "\\"),
    (43, ","),
    (44, "/"),
    (45, "n"),
    (46, "m"),
    (47, "."),
    (48, "tab"),
    (49, "space"),
    (50, "grave"),
    (51, "backspace"),
    (53, "escape"),
    (56, "lshift"),
    (57, "capslock"),
    (58, "lalt"),
    (59, "lcontrol"),
    (60, "rshift"),
    (61, "ralt"),
    (62, "rcontrol"),
    (65, "numpaddecimal"),
    (67, "numpadmult"),
    (69, "numpadadd"),
    (75, "numpaddivide"),
    (76, "numpadenter"),
    (78, "numpadminus"),
    (82, "numpad0"),
    (83, "numpad1"),
    (84, "numpad2"),
    (85, "numpad3"),
    (86, "numpad4"),
    (87, "numpad5"),
    (88, "numpad6"),
    (89, "numpad7"),
    (91, "numpad8"),
    (92, "numpad9"),
    (96, "f5"),
    (97, "f6"),
    (98, "f7"),
    (99, "f3"),
    (100, "f8"),
    (101, "f9"),
    (103, "f11"),
    (109, "f10"),
    (111, "f12"),
    (114, "insert"),
    (115, "home"),
    (116, "pageup"),
    (117, "delete"),
    (118, "f4"),
    (119, "end"),
    (120, "f2"),
    (121, "pagedown"),
    (122, "f1"),
    (123, "left"),
    (124, "right"),
    (125, "down"),
    (126, "up"),
];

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

/// One spelling for each action: lower case, with the names of `KEYS`.
pub fn spelling(action: &str) -> String {
    let action = action.to_ascii_lowercase();
    let start = action.rfind(' ').map_or(0, |at| at + 1);
    match ALIASES.iter().find(|(other, _)| *other == &action[start..]) {
        Some((_, name)) => format!("{}{name}", &action[..start]),
        None => action,
    }
}
pub fn name(code: u32) -> Option<&'static str> {
    let found = KEYS.iter().find(|(known, _)| *known == code);
    found.map(|(_, name)| *name)
}
/// `ctrl f` and the like. A modifier key itself has no prefix.
pub fn with_modifiers(name: &str, bits: u32) -> String {
    let own = ["shift", "control", "alt"]
        .iter()
        .any(|m| name.ends_with(m));
    let held = MODIFIERS.iter().filter(|(bit, _)| bits & bit != 0 && !own);
    held.map(|(_, prefix)| *prefix).chain([name]).collect()
}
