//! Mouse and keys for the controls, and what they set off.
use super::{
    call_if_known, find, functions, gauges, helpers, hide,
    lists::{self, LINE},
    map, push, servers,
    settings::{self, ITEM, KEY},
    shop, show, Control, BUTTON, MASTERS,
};
use crate::{
    draw::{Event, Kind, CTRL, SHIFT},
    first::{chat, world::World},
    vm::{from_bytes, to_bytes, Vm},
};
use std::rc::Rc;

/// Shows the menu of the server.
const MENU: &str = "FearGui::MenuDisplayCtrl";
const LEFT_BUTTON: u32 = 0;
const RIGHT_BUTTON: u32 = 1;
/// What can be pressed although its file doesn't say so.
const PRESSED: [&str; 10] = [
    MENU,
    map::MAP,
    map::MENU,
    map::PLAYERS,
    map::TURRETS,
    map::ITEMS,
    shop::HAS,
    shop::SELLS,
    shop::VIEW,
    servers::SERVERS,
];
/// What the numbers that controls send are for.
const PAGES: std::ops::Range<u32> = 100_002..109_999;
const CLOSE: std::ops::Range<u32> = 110_001..110_003;
const DIALOGS: std::ops::Range<u32> = 110_003..119_999;
const COMMANDS: std::ops::Range<u32> = 120_001..129_999;

/// Do what a control is for, as if the player had clicked it.
pub(super) fn act(vm: &mut Vm<World>, id: u32) {
    let control = vm.host.screens.at(id);
    let number = control.number("message");
    if control.is(KEY) {
        return settings::ask(vm, id);
    }
    if control.is(ITEM) {
        return settings::choose(vm, id);
    }
    if control.is(BUTTON) {
        if !control.is_active {
            return;
        }
        let page = vm.host.screens.open.first().copied();
        press_button(vm, id);
        // Its script may have opened another page already.
        if vm.host.screens.open.first().copied() != page {
            return;
        }
    } else {
        let command = control.field("command").to_owned();
        vm.eval_text(&command);
        call_if_known(vm, &vm.host.name(id), "onAction");
    }
    if number != 0 && !helpers::message(vm, number) {
        send(vm, number);
    }
}
fn press_button(vm: &mut Vm<World>, id: u32) {
    let control = vm.host.screens.at_mut(id);
    let group = control.number("group");
    let has_check = control.number("isCheck") != 0;
    control.is_on = group != 0 || has_check && !control.is_on;
    let is_on = control.is_on;
    let command = if is_on || !has_check {
        "command"
    } else {
        "altCommand"
    };
    let command = control.field(command).to_owned();
    let variable = control.field("variable").to_owned();
    if group != 0 {
        for other in vm.host.family(vm.host.root_of(id)) {
            let control = vm.host.screens.at_mut(other);
            if other != id && control.is(BUTTON) && control.number("group") == group {
                control.is_on = false;
            }
        }
    } else if has_check && !variable.is_empty() {
        let value = if is_on { "TRUE" } else { "FALSE" };
        vm.set_global(variable.trim_start_matches('$'), value);
    }
    vm.eval_text(&command);
}
/// Numbers name a page, a dialog or a command in the lists of texts.
fn send(vm: &mut Vm<World>, number: u32) {
    if CLOSE.contains(&number) {
        hide(vm);
        return;
    }
    let Some(text) = vm.numbered_text(number).cloned() else {
        return;
    };
    if PAGES.contains(&number) {
        show(vm, &text);
    } else if DIALOGS.contains(&number) {
        push(vm, &text);
    } else if COMMANDS.contains(&number) {
        vm.eval_text(&text);
    }
}

/// Something happened in the window. The place of the mouse is in the pixels
/// of the screen. False if the game may have it.
pub fn event(vm: &mut Vm<World>, event: &Event) -> bool {
    if vm.host.screens.open.is_empty() {
        return false;
    }
    if let Some(button) = vm.host.screens.waiting {
        settings::answer(vm, button, event);
        return true;
    }
    vm.host.screens.modifiers = event.modifiers;
    let is_down = event.down != 0;
    match event.kind {
        Kind::Motion if event.code == 0 => moved(vm, [event.x, event.y].map(|n| n as i32)),
        Kind::Button if event.code == LEFT_BUTTON && is_down => pressed(vm),
        Kind::Button if event.code == LEFT_BUTTON => released(vm),
        Kind::Button if event.code == RIGHT_BUTTON => pushed(vm, is_down),
        Kind::Wheel => wheel(vm, event.y),
        Kind::Text => return typed(vm, event.code),
        Kind::Key if is_down => return key(vm, event.name, event.modifiers),
        Kind::Focus => {
            (vm.host.screens.held, vm.host.screens.pushed) = (None, None);
        }
        _ => return false,
    }
    true
}

/// The control on top at a place that can be pressed. Dialogs hide the page.
fn control_at(world: &World, at: [i32; 2]) -> Option<u32> {
    let mut id = *world.screens.open.last()?;
    let mut found = None;
    loop {
        let control = world.screens.at(id);
        if control.is_active || control.is_scroll() || PRESSED.contains(&control.class) {
            found = Some(id);
        }
        if let Some(scroll) = lists::scroll(world, id) {
            if !scroll.view.holds(at) {
                return found;
            }
        }
        let holds = |id: &&u32| {
            let control = world.screens.at(**id);
            // Texts in the middle lie over the buttons of pages.
            control.is_visible && !control.is("CenterPrint") && world.area(**id).holds(at)
        };
        match world.members(Some(id)).iter().rev().find(holds) {
            Some(inner) => id = *inner,
            None => return found,
        }
    }
}
fn moved(vm: &mut Vm<World>, at: [i32; 2]) {
    let old = std::mem::replace(&mut vm.host.screens.pointer, at);
    vm.host.screens.over = control_at(&vm.host, at);
    let by = [0, 1].map(|i| at[i] - old[i]);
    if let Some(id) = vm.host.screens.held {
        if vm.host.screens.at(id).is(shop::VIEW) {
            shop::drag(&mut vm.host, id, by, false);
        } else {
            drag(vm, id);
        }
    }
    if let Some(id) = vm.host.screens.pushed {
        match vm.host.screens.at(id).class {
            shop::VIEW => shop::drag(&mut vm.host, id, by, true),
            map::MAP => map::drag(vm, by),
            _ => {}
        }
    }
}
/// The right button, which only the map and models use.
fn pushed(vm: &mut Vm<World>, is_down: bool) {
    let hit = control_at(&vm.host, vm.host.screens.pointer).filter(|_| is_down);
    vm.host.screens.pushed = hit;
    if hit.is_some_and(|id| vm.host.screens.at(id).is(map::MAP)) {
        map::pressed(vm, true);
    }
}
/// Move the bar of a scroll box or a slider to the mouse.
fn drag(vm: &mut Vm<World>, id: u32) {
    let at = vm.host.screens.pointer;
    if let Some(scroll) = lists::scroll(&vm.host, id) {
        let Some(bar) = scroll.bar else {
            return;
        };
        let Some(thumb) = lists::thumb(&vm.host, &scroll, bar) else {
            return;
        };
        // The middle of the thumb follows the mouse.
        let long = thumb.size[1];
        let way = (bar.size[1] - 2 * bar.size[0] - long).max(1);
        let part = at[1] - bar.at[1] - bar.size[0] - long / 2;
        let most = (scroll.whole - scroll.view.size[1]).max(0);
        lists::move_to(&mut vm.host, id, most * part.clamp(0, way) / way);
        return;
    }
    let control = vm.host.screens.at(id);
    if control.is_slider() {
        let area = vm.host.area(id);
        let ([start, range], steps) = (control.ends(), control.steps);
        let ends = area.size[1];
        let part = (at[0] - area.at[0] - ends) as f32 / (area.size[0] - 2 * ends).max(1) as f32;
        let position = start + range * part.clamp(0., 1.);
        let position = if steps > 1 {
            position.round()
        } else {
            position
        };
        vm.host.screens.at_mut(id).position = position;
    }
}
fn pressed(vm: &mut Vm<World>) {
    let at = vm.host.screens.pointer;
    let sound = |vm: &mut Vm<World>, name| vm.host.screens.sounds.push(name);
    if let Some(combo) = vm.host.screens.unfolded.take() {
        sound(vm, "Button4.wav");
        if let Some(line) = lists::line_at(&vm.host, combo, at) {
            vm.host.screens.at_mut(combo).list.selected = Some(line);
            functions::chose(vm, combo);
        }
        return;
    }
    let hit = control_at(&vm.host, at);
    focus(vm, hit);
    // Its script may have closed the page.
    let Some(id) = hit.filter(|id| vm.host.screens.controls.contains_key(id)) else {
        return;
    };
    vm.host.screens.held = Some(id);
    let control = vm.host.screens.at(id);
    if control.is(BUTTON) {
        let switches = control.number("isCheck") != 0;
        match (switches, control.is_on) {
            (true, true) => {}
            (true, false) => sound(vm, "Button2.wav"),
            (false, _) => sound(vm, "Button1.wav"),
        }
    } else if control.is_combo() {
        sound(vm, "Button3.wav");
    } else if control.is_text_list() || control.is(MASTERS) {
        let line = (at[1] - vm.host.area(id).at[1]) / LINE;
        if (line as usize) < control.list.lines.len() {
            choose(vm, id, line as usize);
        }
    } else if control.is(MENU) || control.is("FearGui::ScoreListCtrl") {
        let line = at[1] - vm.host.area(id).at[1];
        if !control.is(MENU) {
            if let Some(client) = gauges::client_at(&vm.host, line) {
                vm.host.local.chosen = Some(client);
                let call = format!("remoteEval(2048, SelectClient, {client});");
                vm.eval_text(&call);
            }
        } else if let Some(key) = gauges::entry_at(&vm.host, line) {
            chat::press(vm, key);
        }
    } else if control.is(servers::SERVERS) {
        servers::pressed(vm, id);
    } else if [shop::HAS, shop::SELLS].contains(&control.class) {
        shop::pressed(vm, id);
    } else if control.is(map::MAP) {
        map::pressed(vm, false);
    } else if control.is(map::MENU) {
        map::pressed_menu(vm, id);
    } else if map::LISTS.contains(&control.class) {
        map::pressed_list(vm, id);
    } else if control.is_edit() {
        let letters = to_bytes(&control.text).len();
        vm.host.screens.at_mut(id).chosen = [letters; 2];
    } else {
        page_or_drag(vm, id);
    }
}
fn page_or_drag(vm: &mut Vm<World>, id: u32) {
    let Some(scroll) = lists::scroll(&vm.host, id) else {
        drag(vm, id);
        return;
    };
    let Some(bar) = scroll.bar else {
        return;
    };
    let now = vm.host.screens.at(scroll.content).scrolled;
    let from_top = vm.host.screens.pointer[1] - bar.at[1];
    if from_top < bar.size[0] {
        lists::move_to(&mut vm.host, id, now - LINE);
    } else if from_top >= bar.size[1] - bar.size[0] {
        lists::move_to(&mut vm.host, id, now + LINE);
    } else {
        drag(vm, id);
    }
}
fn released(vm: &mut Vm<World>) {
    let Some(id) = vm.host.screens.held.take() else {
        return;
    };
    map::released(vm);
    let control = vm.host.screens.at(id);
    if vm.host.screens.over != Some(id) && !control.is_slider() {
        return;
    }
    if control.is_combo() {
        if !control.list.lines.is_empty() {
            vm.host.screens.unfolded = Some(id);
            vm.host.screens.at_mut(id).scrolled = 0;
            vm.host.screens.sounds.push("Button5.wav");
        }
    } else if control.is(BUTTON) || control.is_slider() || control.is(KEY) || control.is(ITEM) {
        act(vm, id);
    }
}
/// A text that no longer gets the keys has a script that looks at it.
fn focus(vm: &mut Vm<World>, new: Option<u32>) {
    let old = vm.host.screens.focus;
    if old == new {
        return;
    }
    vm.host.screens.focus = new;
    if let Some(old) = old.filter(|old| vm.host.screens.at(*old).is_edit()) {
        let command = vm.host.screens.at(old).field("altCommand").to_owned();
        vm.eval_text(&command);
    }
}
fn choose(vm: &mut Vm<World>, id: u32, line: usize) {
    vm.host.screens.at_mut(id).list.selected = Some(line);
    lists::reveal(&mut vm.host, id);
    write_variable(vm, id);
    act(vm, id);
}
fn write_variable(vm: &mut Vm<World>, id: u32) {
    let variable = vm.host.screens.at(id).field("variable").to_owned();
    if !variable.is_empty() {
        let value = functions::value(vm, id);
        vm.set_global(variable.trim_start_matches('$'), value);
    }
}
fn wheel(vm: &mut Vm<World>, by: f32) {
    let by = (by * LINE as f32) as i32;
    if let Some(combo) = vm.host.screens.unfolded {
        let shown = lists::unfolded(&vm.host, combo).size[1] - 2 * lists::EDGE;
        let control = vm.host.screens.at_mut(combo);
        let most = control.list.lines.len() as i32 * LINE - shown;
        control.scrolled = (control.scrolled - by).clamp(0, most.max(0));
        return;
    }
    let over = vm.host.screens.over;
    let Some(id) = over.and_then(|over| lists::around(&vm.host, over)) else {
        return;
    };
    if let Some(scroll) = lists::scroll(&vm.host, id) {
        let now = vm.host.screens.at(scroll.content).scrolled;
        lists::move_to(&mut vm.host, id, now - by);
    }
}
/// Press a button of a dialog that has one of these names.
fn press_named(vm: &mut Vm<World>, name: &str) -> bool {
    let button = find(vm, name).or_else(|| find(vm, "DialogCloseButton"));
    if let Some(id) = button {
        act(vm, id);
    }
    button.is_some()
}
fn key(vm: &mut Vm<World>, name: &str, modifiers: u32) -> bool {
    let has_dialog = vm.host.screens.open.len() > 1;
    let editing = vm.host.screens.focus;
    let editing = editing.filter(|id| vm.host.screens.at(*id).is_edit());
    match name {
        "escape" if vm.host.screens.unfolded.take().is_some() => return true,
        "escape" if editing.is_some_and(|id| vm.host.screens.at(id).is(super::SAY)) => {
            said(vm, editing.unwrap());
            return true;
        }
        "escape" if has_dialog => return press_named(vm, "DialogEscapeButton"),
        "escape" => {
            call_if_known(vm, "Canvas", "handleEscapeKey");
            return false;
        }
        "return" | "numpadenter" | "enter" => {
            if let Some(id) = editing.filter(|id| vm.host.screens.at(*id).is(super::SAY)) {
                let text = said(vm, id);
                if !text.is_empty() {
                    let channel = vm.global("pref::msgChannel");
                    vm.call("say", &[channel, text]);
                }
                return true;
            }
            if let Some(id) = editing {
                focus(vm, None);
                if !vm.host.screens.controls.contains_key(&id) {
                    return true;
                }
            }
            return has_dialog && press_named(vm, "DialogReturnButton") || editing.is_some();
        }
        _ => {}
    }
    if let Some(id) = editing {
        return edit(vm, id, name, modifiers);
    }
    let focused = vm.host.screens.focus;
    let list = focused.filter(|id| vm.host.screens.at(*id).is_text_list());
    if let (Some(id), "up" | "down") = (list, name) {
        let list = &vm.host.screens.at(id).list;
        let last = list.lines.len().saturating_sub(1);
        let line = match list.selected {
            None => 0,
            Some(now) if name == "up" => now.saturating_sub(1),
            Some(now) => (now + 1).min(last),
        };
        if !list.lines.is_empty() {
            choose(vm, id, line);
        }
        return true;
    }
    false
}

/// Close the line for the chat and return what is in it.
fn said(vm: &mut Vm<World>, id: u32) -> Rc<str> {
    vm.host.screens.focus = None;
    let control = vm.host.screens.at_mut(id);
    control.is_visible = false;
    control.chosen = [0; 2];
    std::mem::take(&mut control.text)
}

/// The letters of a text that are selected, in order.
pub(super) fn selection(control: &Control, count: usize) -> [usize; 2] {
    let [a, b] = control.chosen.map(|place| place.min(count));
    [a.min(b), a.max(b)]
}
/// Put letters where the cursor or the selection is.
fn insert(vm: &mut Vm<World>, id: u32, letters: &[u8], more: [usize; 2]) {
    let control = vm.host.screens.at_mut(id);
    let mut text = to_bytes(&control.text);
    let [mut from, mut to] = selection(control, text.len());
    if from == to {
        from = from.saturating_sub(more[0]);
        to = (to + more[1]).min(text.len());
    }
    let most = control.number("most") as usize;
    let room = most.saturating_sub(text.len() - (to - from));
    let letters = &letters[..letters.len().min(room)];
    text.splice(from..to, letters.iter().copied());
    control.chosen = [from + letters.len(); 2];
    control.text = from_bytes(&text).into();
    write_variable(vm, id);
    act(vm, id);
}
fn typed(vm: &mut Vm<World>, code: u32) -> bool {
    let focused = vm.host.screens.focus;
    let Some(id) = focused.filter(|id| vm.host.screens.at(*id).is_edit()) else {
        return false;
    };
    let control = vm.host.screens.at(id);
    let letter = char::from_u32(code).filter(|letter| !letter.is_control());
    let only_numbers = control.number("onlyNumbers") != 0;
    let is_first = control.chosen.contains(&0);
    let fits =
        |letter: &char| !only_numbers || letter.is_ascii_digit() || *letter == '-' && is_first;
    if let Some(letter) = letter.filter(fits) {
        insert(vm, id, &to_bytes(&letter.to_string()), [0; 2]);
    }
    true
}
/// A key for the text that is being typed.
fn edit(vm: &mut Vm<World>, id: u32, name: &str, modifiers: u32) -> bool {
    let control = vm.host.screens.at_mut(id);
    let count = to_bytes(&control.text).len();
    let [start, now] = control.chosen.map(|place| place.min(count));
    let place = match name {
        "left" => now.saturating_sub(1),
        "right" => (now + 1).min(count),
        "home" => 0,
        "end" => count,
        "backspace" => {
            insert(vm, id, &[], [1, 0]);
            return true;
        }
        "delete" => {
            insert(vm, id, &[], [0, 1]);
            return true;
        }
        "a" if modifiers & CTRL != 0 => {
            control.chosen = [0, count];
            return true;
        }
        // Letters come as text. The game must not take them for its own keys.
        _ => return true,
    };
    let extends = modifiers & SHIFT != 0;
    control.chosen = [if extends { start } else { place }, place];
    true
}
