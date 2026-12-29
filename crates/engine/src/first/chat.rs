//! What a player reads and says in a match: lines of chat, texts in the middle
//! of the screen and menus that keys choose from.
use super::{
    functions::{id_text, number, text_of, truth},
    sounds,
    world::World,
};
use crate::vm::{number::to_int, Native, Vm};
use std::{collections::HashMap, rc::Rc};

/// So many messages stay.
const MOST: usize = 256;
/// Lines that the display can show, one size after the other.
const SIZES: [u32; 3] = [3, 5, 20];
/// Letters after this name a sound.
const SOUND: &str = "~w";

#[derive(Default)]
pub(super) struct Chat {
    /// From old to new, each with its kind.
    pub messages: Vec<(i32, Rc<str>)>,
    /// How many of the newest are out of sight.
    pub back: usize,
    /// A size that the player chose.
    pub lines: Option<u32>,
    /// A text for all to see, and whether it is in the middle, below or above.
    pub center: (Rc<str>, u32),
    /// The menus of scripts by their objects.
    pub menus: HashMap<u32, Menu>,
}
impl Chat {
    pub fn add(&mut self, kind: i32, text: &str) {
        let text = text.split(SOUND).next().unwrap_or_default();
        if text.is_empty() {
            return;
        }
        self.messages.push((kind, text.into()));
        if self.messages.len() > MOST {
            self.messages.remove(0);
        }
        // What the player reads stays where it is.
        if self.back > 0 {
            self.back = (self.back + 1).min(self.messages.len() - 1);
        }
    }
    pub fn resize(&mut self, now: u32, wanted: i32) {
        let place = SIZES.iter().position(|size| *size == now);
        let next = place.map_or(SIZES[0], |place| SIZES[(place + 1) % SIZES.len()]);
        self.lines = Some(u32::try_from(wanted).unwrap_or(next));
        self.back = 0;
    }
    pub fn turn_page(&mut self, back: bool, lines: usize) {
        let by = lines.saturating_sub(1).max(1);
        self.back = if back {
            let most = self.messages.len().saturating_sub(lines);
            (self.back + by).min(most.max(self.back))
        } else {
            self.back.saturating_sub(by)
        };
    }
}

/// The chat of the next match. Scripts fill the menus only once, at the start of
/// the program.
pub(super) fn next(world: &mut World) -> Chat {
    let mut menus = std::mem::take(&mut world.local.chat.menus);
    menus.retain(|id, _| world.is_a(*id, "ChatMenu"));
    for menu in menus.values_mut() {
        menu.set_mode(Mode::Off);
    }
    Chat {
        menus,
        ..Chat::default()
    }
}

/// How a menu takes the keys.
#[derive(Clone, Copy, Default, PartialEq)]
enum Mode {
    #[default]
    Off,
    /// Until its script takes it away.
    Stays,
    /// Until something is chosen.
    Once,
}
#[derive(Default)]
pub(super) struct Menu {
    mode: Mode,
    entries: Vec<Entry>,
    /// The entries that were chosen on the way down.
    way: Vec<usize>,
}
pub(super) struct Entry {
    pub key: char,
    pub text: Rc<str>,
    /// A function and its arguments. Nothing for a menu in the menu.
    call: Vec<Rc<str>>,
    entries: Vec<Entry>,
}
impl Menu {
    pub fn is_open(&self) -> bool {
        self.mode != Mode::Off
    }
    pub fn entries(&self) -> &[Entry] {
        let mut entries = &self.entries;
        for step in &self.way {
            entries = &entries[*step].entries;
        }
        entries
    }
    /// The names of the menus on the way to this one.
    pub fn title(&self) -> Option<String> {
        let mut entries = &self.entries;
        let mut title = String::new();
        for step in &self.way {
            title = title + &entries[*step].text + ":";
            entries = &entries[*step].entries;
        }
        (!title.is_empty()).then_some(title)
    }
    /// `path` has a key and a name for each menu on the way, with `\` between
    /// them. False if the place is taken.
    fn add(&mut self, path: &str, call: &[Rc<str>]) -> bool {
        self.way.clear();
        let mut entries = &mut self.entries;
        let mut parts = path.split('\\').peekable();
        while let Some(part) = parts.next() {
            let mut letters = part.chars();
            let Some(key) = letters.next().filter(|_| part.len() > 1) else {
                return false;
            };
            let is_last = parts.peek().is_none();
            let known = entries.iter().position(|entry| entry.key == key);
            if known.is_some() && is_last {
                return false;
            }
            let place = known.unwrap_or_else(|| {
                entries.push(Entry {
                    key,
                    text: letters.as_str().into(),
                    call: if is_last { call.to_vec() } else { Vec::new() },
                    entries: Vec::new(),
                });
                entries.len() - 1
            });
            entries = &mut entries[place].entries;
        }
        true
    }
    fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.way.clear();
    }
}

/// The open menu that takes the keys first: one that the player opened, or
/// one of the server.
pub(super) fn open(world: &World) -> Option<u32> {
    let menus = world.local.chat.menus.iter();
    let menus = menus.filter(|(id, menu)| menu.is_open() && world.is_a(**id, "ChatMenu"));
    let first = menus.max_by_key(|(id, menu)| (menu.mode == Mode::Once, **id));
    first.map(|(id, _)| *id)
}
/// A key for the open menu. False if it has no such entry.
pub(super) fn press(vm: &mut Vm<World>, key: char) -> bool {
    let Some(id) = open(&vm.host) else {
        return false;
    };
    let menu = vm.host.local.chat.menus.get_mut(&id).unwrap();
    let mut entries = menu.entries().iter();
    let Some(place) = entries.position(|entry| entry.key == key) else {
        return false;
    };
    let entry = &menu.entries()[place];
    let call = entry.call.clone();
    if entry.entries.is_empty() {
        let mode = match menu.mode {
            Mode::Once => Mode::Off,
            mode => mode,
        };
        menu.set_mode(mode);
    } else {
        menu.way.push(place);
    }
    if let [name, args @ ..] = &call[..] {
        let (class, name) = name.rsplit_once("::").unwrap_or(("", name));
        vm.call_in(class, name, args);
    }
    true
}
/// Escape goes back to the start of a menu, or closes it.
pub(super) fn escape(vm: &mut Vm<World>) -> bool {
    let Some(id) = open(&vm.host) else {
        return false;
    };
    let menu = vm.host.local.chat.menus.get_mut(&id).unwrap();
    let is_done = menu.mode == Mode::Once || !menu.way.is_empty();
    if menu.mode == Mode::Once {
        menu.set_mode(Mode::Off);
    }
    menu.way.clear();
    is_done
}

/// Open a menu that stays, or close it. One that is open already keeps its
/// place.
pub(super) fn keep_open(world: &mut World, id: u32, is_open: bool) {
    let mode = if is_open { Mode::Stays } else { Mode::Off };
    let menu = world.local.chat.menus.entry(id).or_default();
    if menu.mode != mode {
        menu.set_mode(mode);
    }
}

fn menu<'a>(vm: &'a mut Vm<World>, name: &str) -> Option<&'a mut Menu> {
    let id = vm.host.object(name)?;
    let is_menu = vm.host.is_a(id, "ChatMenu");
    is_menu.then(|| vm.host.local.chat.menus.entry(id).or_default())
}
pub(super) const TABLE: &[(&str, usize, usize, Native<World>)] = &[
    ("addCMCommand", 3, usize::MAX, |vm, a| {
        let is_added = menu(vm, &a[0]).is_some_and(|menu| menu.add(&a[1], &a[2..]));
        text_of(is_added)
    }),
    ("setCMMode", 2, 2, |vm, a| {
        let mode = match to_int(&a[1]) {
            0 => Mode::Off,
            1 => Mode::Stays,
            2 => Mode::Once,
            _ => return "False".into(),
        };
        let menu = menu(vm, &a[0]).map(|menu| menu.set_mode(mode));
        text_of(menu.is_some())
    }),
    ("setHudTimer", 1, 1, |vm, a| {
        vm.host.local.timer = f64::from(number(&a[0]));
        "True".into()
    }),
];
pub(super) fn center(vm: &mut Vm<World>, args: &[Rc<str>]) {
    let place = to_int(&args[1]);
    vm.host.local.chat.center = (args[0].clone(), place);
}
/// Show a message unless a script keeps it.
pub(super) fn receive(vm: &mut Vm<World>, sender: u32, kind: i32, text: Rc<str>) {
    let shown = vm.call("onClientMessage", &[id_text(sender), text.clone()]);
    if !truth(&shown) {
        return;
    }
    let sender = vm.host.server.client_by_id(sender);
    let from = sender.map(|sender| sender.id);
    let text = match sender.map(|sender| sender.person.name.clone()) {
        Some(name) => format!("{name}: {text}"),
        None => text.to_string(),
    };
    vm.host.local.chat.add(kind, &text);
    if let Some((_, sound)) = text
        .split_once(SOUND)
        .filter(|(_, sound)| !sound.is_empty())
    {
        sounds::message(vm, from, sound);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menus_have_menus_inside() {
        let mut menu = Menu::default();
        let call = ["say".into()];
        assert!(menu.add("gGlobal\\hHello", &call));
        assert!(menu.add("gGlobal\\bBye", &call));
        assert!(!menu.add("gGlobal\\bAgain", &call) && !menu.add("x", &call));
        assert_eq!((menu.entries().len(), menu.title()), (1, None));
        menu.way.push(0);
        let keys: String = menu.entries().iter().map(|entry| entry.key).collect();
        assert_eq!((&*keys, menu.title().as_deref()), ("hb", Some("Global:")));
    }
    #[test]
    fn old_messages_go_and_sounds_are_not_read() {
        let mut chat = Chat::default();
        for i in 0..MOST + 5 {
            chat.add(0, &format!("line {i}~wbell"));
        }
        chat.add(0, "~wbell");
        assert_eq!(chat.messages.len(), MOST);
        assert_eq!(&*chat.messages.last().unwrap().1, "line 260");
        chat.turn_page(true, 5);
        assert_eq!(chat.back, 4);
        chat.add(2, "new");
        assert_eq!(chat.back, 5);
        chat.turn_page(false, 20);
        assert_eq!(chat.back, 0);
        chat.resize(3, -1);
        assert_eq!(chat.lines, Some(5));
    }
}
