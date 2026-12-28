//! Names that scripts use for the keys that a browser tells about. Both go by
//! the place of a key, not by the letter on it.

const KEYS: &[(&str, &str)] = &[
    ("Minus", "-"),
    ("Equal", "="),
    ("BracketLeft", "["),
    ("BracketRight", "]"),
    ("Backslash", "\\"),
    ("Semicolon", ";"),
    ("Quote", "'"),
    ("Comma", ","),
    ("Period", "."),
    ("Slash", "/"),
    ("Backquote", "grave"),
    ("Enter", "return"),
    ("Tab", "tab"),
    ("Space", "space"),
    ("Backspace", "backspace"),
    ("Escape", "escape"),
    ("CapsLock", "capslock"),
    ("ShiftLeft", "lshift"),
    ("ShiftRight", "rshift"),
    ("ControlLeft", "lcontrol"),
    ("ControlRight", "rcontrol"),
    ("AltLeft", "lalt"),
    ("AltRight", "ralt"),
    ("ArrowLeft", "left"),
    ("ArrowRight", "right"),
    ("ArrowUp", "up"),
    ("ArrowDown", "down"),
    ("Insert", "insert"),
    ("Delete", "delete"),
    ("Home", "home"),
    ("End", "end"),
    ("PageUp", "pageup"),
    ("PageDown", "pagedown"),
    ("NumpadDecimal", "numpaddecimal"),
    ("NumpadMultiply", "numpadmult"),
    ("NumpadAdd", "numpadadd"),
    ("NumpadSubtract", "numpadminus"),
    ("NumpadDivide", "numpaddivide"),
    ("NumpadEnter", "numpadenter"),
];
const LETTERS: &str = "abcdefghijklmnopqrstuvwxyz";
const DIGITS: &str = "0123456789";
const NUMPAD: [&str; 10] = [
    "numpad0", "numpad1", "numpad2", "numpad3", "numpad4", "numpad5", "numpad6", "numpad7",
    "numpad8", "numpad9",
];
const FUNCTIONS: [&str; 12] = [
    "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12",
];

#[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
/// `code` is that of a `KeyboardEvent`.
pub fn name(code: &str) -> Option<&'static str> {
    let part = |all: &'static str, one: &str| {
        let at = all
            .find(&one.to_ascii_lowercase())
            .filter(|_| one.len() == 1)?;
        Some(&all[at..=at])
    };
    if let Some(letter) = code.strip_prefix("Key") {
        return part(LETTERS, letter);
    }
    if let Some(digit) = code.strip_prefix("Digit") {
        return part(DIGITS, digit);
    }
    let number = |prefix| code.strip_prefix(prefix)?.parse::<usize>().ok();
    if let Some(i) = number("Numpad") {
        return NUMPAD.get(i).copied();
    }
    if let Some(i) = number("F") {
        return FUNCTIONS.get(i.checked_sub(1)?).copied();
    }
    let found = KEYS.iter().find(|(known, _)| *known == code);
    found.map(|(_, name)| *name)
}

#[test]
fn keys_have_the_names_of_scripts() {
    let names = [
        "KeyE",
        "Digit0",
        "Numpad7",
        "F1",
        "F12",
        "Space",
        "ShiftLeft",
    ]
    .map(name);
    let wanted = ["e", "0", "numpad7", "f1", "f12", "space", "lshift"].map(Some);
    assert_eq!(names, wanted);
    for unknown in [
        "", "Key", "KeyAB", "F0", "F13", "Numpad10", "Fn", "MetaLeft",
    ] {
        assert_eq!(name(unknown), None, "{unknown}");
    }
}
