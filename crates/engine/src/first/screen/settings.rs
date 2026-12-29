//! The page with the settings. The program itself does what its scripts leave
//! out: pages behind a menu, and buttons that wait for a new key.
use super::{find, functions, Control};
use crate::{
    draw::{Event, Kind},
    first::{keys, world::World},
    sizes,
    vm::Vm,
};

/// Changes a key, and shows which one it is.
pub(super) const KEY: &str = "FearGui::CFGButton";
pub(super) const ITEM: &str = "FearGui::FGMenuItem";
const PAGE: &str = "optionsGui";
/// Where the keys were before the player came here, and where they stay.
const OLD: &str = "tempCFG.cs";
const SAVED: &str = "config.cs";
/// Pairs of texts on each page about keys: first the key, then what happened.
const TEXTS: std::ops::RangeInclusive<u32> = 140_415..=140_422;
const DEFAULTS: u32 = 140_426;
const REVERT: u32 = 140_427;
/// There is one way to draw.
const DRIVERS: [&str; 2] = ["IDCTG_OPTS_VID_WINDOW", "IDCTG_OPTS_VID_FULLSCRN"];
const DRIVER: &str = "Software";
const SIZES: &str = "IDCTG_OPTS_VID_RES";
/// A size as the settings have it, such as 640x480.
pub(in crate::first) fn size(text: &str) -> [i32; 2] {
    let mut numbers = text.split('x').map(|n| n.trim().parse().unwrap_or(0));
    [0; 2].map(|_| numbers.next().unwrap_or(0))
}
pub(in crate::first) fn size_name([w, h]: [i32; 2]) -> String {
    format!("{w}x{h}")
}

fn is_page(vm: &Vm<World>, page: u32) -> bool {
    vm.host.name(page).eq_ignore_ascii_case(PAGE)
}
/// The controls of the page that `wanted` picks.
fn controls(vm: &Vm<World>, page: u32, wanted: impl Fn(&Control) -> bool) -> Vec<u32> {
    let mut all = vm.host.family(page);
    all.retain(|id| wanted(vm.host.screens.at(*id)));
    all
}
fn tagged(vm: &Vm<World>, page: u32, tag: u32) -> Vec<u32> {
    controls(vm, page, |control| control.number("tag") == tag)
}
fn root(vm: &Vm<World>) -> Option<u32> {
    vm.host.screens.open.first().copied()
}

/// What a combo box offers.
fn fill(vm: &mut Vm<World>, control: &str, choices: Vec<String>) {
    let Some(id) = find(vm, control) else { return };
    let list = &mut vm.host.screens.at_mut(id).list;
    list.clear();
    for (i, choice) in choices.iter().enumerate() {
        list.add(choice, i as i32);
    }
}
pub(super) fn opened(vm: &mut Vm<World>, page: u32) {
    if !is_page(vm, page) {
        return;
    }
    keys::save(vm, &format!("temp\\{OLD}"));
    tell(vm, page, "", "");
    can_revert(vm, page, false);
    let sizes = sizes::of(vm.platform).into_iter().map(size_name);
    fill(vm, SIZES, sizes.collect());
    for control in DRIVERS {
        fill(vm, control, vec![DRIVER.into()]);
    }
    let items = controls(vm, page, |control| control.is(ITEM));
    for id in &items {
        vm.host.screens.at_mut(*id).is_active = true;
    }
    let mut items = items.into_iter();
    if let Some(id) = items.find(|id| vm.host.screens.at(*id).is_on) {
        choose(vm, id);
    }
}
pub(super) fn closed(vm: &mut Vm<World>, page: u32) {
    if is_page(vm, page) {
        vm.host.screens.waiting = None;
        keys::save(vm, &format!("config\\{SAVED}"));
    }
}
/// Show the page of an item instead of the others.
pub(super) fn choose(vm: &mut Vm<World>, item: u32) {
    // Headings only stand above others.
    let Some(root) = root(vm).filter(|_| vm.host.members(Some(item)).is_empty()) else {
        return;
    };
    // Headings have no page.
    for id in controls(vm, root, |c| c.is(ITEM) && c.number("page") != 0) {
        let is_on = id == item;
        let control = vm.host.screens.at_mut(id);
        control.is_on = is_on;
        let page = control.number("page");
        for page in tagged(vm, root, page) {
            vm.host.screens.at_mut(page).is_visible = is_on;
        }
    }
}
/// Buttons of the page that send a number. True if this was one of them.
pub(super) fn message(vm: &mut Vm<World>, number: u32) -> bool {
    let Some(page) = root(vm).filter(|page| is_page(vm, *page)) else {
        return false;
    };
    match number {
        DEFAULTS => {
            vm.exec("sae.cs", false);
            can_revert(vm, page, true);
        }
        REVERT => {
            for file in [OLD, SAVED] {
                if vm.files.is_file(file) {
                    vm.exec(file, false);
                }
            }
            can_revert(vm, page, false);
        }
        _ => return false,
    }
    tell(vm, page, "", "");
    true
}
fn can_revert(vm: &mut Vm<World>, page: u32, can: bool) {
    for id in tagged(vm, page, REVERT) {
        vm.host.screens.at_mut(id).is_active = can;
    }
}
fn tell(vm: &mut Vm<World>, page: u32, key: &str, text: &str) {
    for (i, tag) in TEXTS.enumerate() {
        // The one with the lower number stands behind the other.
        let text = if i % 2 == 0 { text } else { key };
        for id in tagged(vm, page, tag) {
            functions::set_value(vm, id, text);
            vm.host.screens.at_mut(id).rect.size[0] = 1;
        }
    }
}

/// The second text of a pair begins where the first one ends.
pub(super) fn follow(world: &mut World, id: u32) {
    let tag = world.screens.at(id).number("tag");
    if !TEXTS.contains(&tag) || tag.is_multiple_of(2) {
        return;
    }
    let around = world.groups(id).next();
    let first = world.members(around).iter().copied();
    let mut first = first.filter(|id| world.screens.at(*id).number("tag") == tag + 1);
    if let Some(first) = first.next() {
        let rect = world.screens.at(first).rect;
        world.screens.at_mut(id).rect.at[0] = rect.at[0] + rect.size[0];
    }
}

/// What a button is for, in the words of `keys`.
pub(in crate::first) fn wanted(control: &Control) -> keys::Wanted {
    let effect = |script: &str, action: &str, value: &str| match control.field(script) {
        "" => {
            let value = f32::from_bits(control.number(value));
            let action = control.number(action);
            (action != 0).then_some(keys::Effect::Action(action, value))
        }
        script => Some(keys::Effect::Script(script.into())),
    };
    keys::Wanted {
        map: control.field("map").into(),
        down: effect("command", "downAction", "downValue"),
        up: effect("altCommand", "upAction", "upValue"),
    }
}
/// Wait for the key that a button is for from now on.
pub(super) fn ask(vm: &mut Vm<World>, button: u32) {
    let Some(page) = root(vm) else { return };
    vm.host.screens.waiting = Some(button);
    tell(vm, page, "", "Press the new key or button...");
}
/// Something was pressed while a button waits.
pub(super) fn answer(vm: &mut Vm<World>, button: u32, event: &Event) {
    let is_down = event.down != 0;
    let is_modifier = |name: &str| {
        let name = name.strip_prefix(['l', 'r']).unwrap_or(name);
        ["shift", "control", "alt"].contains(&name)
    };
    let key = match event.kind {
        Kind::Key if event.name == "escape" => None,
        // The key of the console stays what it is.
        Kind::Key if event.name == "grave" => return,
        // Others may follow while these are down.
        Kind::Key if is_down == is_modifier(event.name) => return,
        Kind::Key => Some(keys::Key::of_keyboard(event.name, event.modifiers)),
        Kind::Button if is_down => Some(keys::Key::of_mouse(event.code, event.modifiers)),
        _ => return,
    };
    vm.host.screens.waiting = None;
    let Some(page) = root(vm) else { return };
    tell(vm, page, "", "");
    let Some(key) = key else { return };
    for other in controls(vm, page, |control| control.is(KEY)) {
        let control = vm.host.screens.at(other);
        let (title, use_) = (control.text.clone(), wanted(control));
        if other != button && keys::key_of(&vm.host, &use_).as_ref() == Some(&key) {
            keys::free(&mut vm.host, &use_);
            tell(vm, page, &title, " is no longer bound.");
            break;
        }
    }
    let wanted = wanted(vm.host.screens.at(button));
    keys::set_key(&mut vm.host, &wanted, key);
    can_revert(vm, page, true);
}
