//! What scripts can do with screens.
use super::{find, hide, input, lists, map, push, servers, shop, show, Control};
use crate::{
    first::{
        functions::{text_of, truth, FAILED},
        keys,
        world::World,
    },
    vm::{
        number::{to_float, to_int},
        Level, Native, Value, Vm,
    },
};
use std::rc::Rc;

type Row = (&'static str, usize, usize, Native<World>);

/// For the program of a player. A server has no screens.
pub fn register(vm: &mut Vm<World>) {
    for (class, table) in [
        ("", TABLE),
        ("Control", CONTROL),
        ("TextList", TEXT_LIST),
        ("FGTextList", FG_TEXT_LIST),
        ("FGCombo", COMBO),
        ("FGSlider", SLIDER),
        ("FGMasterList", MASTER_LIST),
        ("", servers::TABLE),
        ("Server", servers::SERVER),
        ("Client", keys::CLIENT),
        ("", map::TABLE),
        ("Client", map::CLIENT),
        ("ShapeView", shop::MODEL),
        ("CmdInventory", shop::INVENTORY),
    ] {
        for &(name, min, max, run) in table {
            vm.register(class, name, min, max, run);
        }
    }
}

const TABLE: &[Row] = &[
    ("GuiLoadContentCtrl", 2, 2, |vm, a| {
        vm.host.screens.window = vm.host.object(&a[0]);
        text_of(show(vm, &a[1]))
    }),
    ("GuiPushDialog", 2, 2, |vm, a| text_of(push(vm, &a[1]))),
    ("GuiPopDialog", 1, 2, |vm, _| text_of(hide(vm))),
    // Neither has a driver of its own here.
    ("isGfxDriver", 2, 2, |_, a| {
        text_of(a[1].eq_ignore_ascii_case("Software"))
    }),
    ("setFullscreenDevice", 2, 2, |_, a| {
        text_of(a[1].eq_ignore_ascii_case("Software"))
    }),
    ("isVirtualFS", 1, 1, |_, _| text_of(false)),
    ("isFullscreenMode", 1, 1, |vm, _| {
        let screens = &vm.host.screens;
        text_of(screens.wants_full.unwrap_or(screens.is_full))
    }),
    ("setFullscreenMode", 2, 2, |vm, a| {
        vm.host.screens.wants_full = Some(truth(&a[1]));
        text_of(true)
    }),
    // Settings of a computer that had other sizes come here, too. What fits is
    // known once there is a window.
    ("setFSResolution", 2, 2, |vm, a| {
        vm.host.screens.wants_size = Some(super::settings::size(&a[1]));
        text_of(true)
    }),
    ("cursorOn", 1, 1, |vm, _| {
        vm.host.screens.shows_cursor = true;
        ().into()
    }),
    ("cursorOff", 1, 1, |vm, _| {
        vm.host.screens.shows_cursor = false;
        ().into()
    }),
    ("isCursorOn", 1, 1, |vm, _| {
        text_of(vm.host.screens.shows_cursor)
    }),
    ("setCursor", 2, 2, |vm, a| {
        vm.host.screens.cursor = a[1].clone();
        ().into()
    }),
];

/// Do something with a control, or say that there is none.
fn with(vm: &mut Vm<World>, name: &str, text: &str, run: impl FnOnce(&mut Vm<World>, u32)) -> bool {
    let Some(id) = find(vm, text) else {
        let text = format!("{name} - invalid control {text}.");
        vm.print(Level::Warning, text);
        return false;
    };
    run(vm, id);
    true
}
fn control<'a>(vm: &'a Vm<World>, text: &str) -> Option<&'a Control> {
    vm.host.screens.get(find(vm, text)?)
}
/// What a control holds, as its class shows it.
pub(super) fn value(vm: &Vm<World>, id: u32) -> Rc<str> {
    let control = vm.host.screens.at(id);
    if control.is(super::BUTTON) {
        return if control.stays() && control.is_on {
            "TRUE"
        } else {
            "FALSE"
        }
        .into();
    }
    if control.fields.contains_key("position") || control.fields.contains_key("end") {
        return match control.steps {
            0 | 1 => format!("{:.6}", control.position),
            _ => control.position.to_string(),
        }
        .into();
    }
    if [shop::HAS, shop::SELLS].contains(&control.class) {
        return control.list.id().to_string().into();
    }
    match control.is_text_list() || control.is(super::MASTERS) {
        true => control.list.text(),
        false => control.text.clone(),
    }
}
pub(super) fn set_value(vm: &mut Vm<World>, id: u32, value: &str) {
    let control = vm.host.screens.at_mut(id);
    if control.is(super::BUTTON) {
        if control.stays() {
            control.is_on = value.eq_ignore_ascii_case("TRUE");
        }
    } else if control.fields.contains_key("end") {
        // Scripts say which part is done.
        let [start, end] = ["start", "end"].map(|field| control.number(field) as i32 as f32);
        let part = (to_float(value) as f32).clamp(0., 1.);
        control.position = start + ((end - start) * part).trunc();
    } else if control.fields.contains_key("position") {
        control.position = to_float(value) as f32;
    } else if control.is_text_list() {
        if let Some(line) = control.list.find(value) {
            control.list.selected = Some(line);
            lists::reveal(&mut vm.host, id);
        }
    } else {
        control.text = value.into();
        let letters = value.chars().count();
        control.chosen = [letters; 2];
        lists::fit(&mut vm.host, id);
    }
}

#[rustfmt::skip]
const CONTROL: &[Row] = &[
    ("setValue", 2, 2, |vm, a| {
        with(vm, "Control::setValue", &a[0], |vm, id| set_value(vm, id, &a[1]));
        ().into()
    }),
    ("getValue", 1, 1, |vm, a| find(vm, &a[0]).map_or("".into(), |id| value(vm, id).into())),
    ("setText", 2, 2, |vm, a| {
        with(vm, "Control::setText", &a[0], |vm, id| vm.host.screens.at_mut(id).text = a[1].clone());
        ().into()
    }),
    ("getText", 1, 1, |vm, a| {
        control(vm, &a[0]).map_or("".into(), |control| control.text.clone().into())
    }),
    ("setActive", 2, 2, |vm, a| {
        let is_active = truth(&a[1]);
        with(vm, "Control::setActive", &a[0], |vm, id| {
            vm.host.screens.at_mut(id).is_active = is_active;
        });
        ().into()
    }),
    ("getActive", 1, 1, |vm, a| {
        text_of(control(vm, &a[0]).is_some_and(|control| control.is_active))
    }),
    ("setVisible", 2, 2, |vm, a| {
        let is_visible = truth(&a[1]);
        with(vm, "Control::setVisible", &a[0], |vm, id| {
            vm.host.screens.at_mut(id).is_visible = is_visible;
        });
        ().into()
    }),
    ("getVisible", 1, 1, |vm, a| {
        text_of(control(vm, &a[0]).is_some_and(|control| control.is_visible))
    }),
    ("performClick", 1, 1, |vm, a| {
        with(vm, "Control::performClick", &a[0], input::act);
        ().into()
    }),
    ("setPosition", 3, 3, |vm, a| {
        with(vm, "Control::setPosition", &a[0], |vm, id| {
            vm.host.screens.at_mut(id).rect.at = [to_int(&a[1]) as i32, to_int(&a[2]) as i32];
        });
        ().into()
    }),
    ("setExtent", 3, 3, |vm, a| {
        with(vm, "Control::setExtent", &a[0], |vm, id| {
            let mut rect = vm.host.screens.at(id).rect;
            rect.size = [to_int(&a[1]) as i32, to_int(&a[2]) as i32];
            super::resize(&mut vm.host, id, rect);
        });
        ().into()
    }),
];

const TEXT_LIST: &[Row] = &[
    ("clear", 1, 1, |vm, a| {
        with(vm, "TextList::clear", &a[0], |vm, id| {
            vm.host.screens.at_mut(id).list.clear();
            lists::fit(&mut vm.host, id);
        });
        ().into()
    }),
    ("addLine", 2, 2, |vm, a| {
        with(vm, "TextList::addLine", &a[0], |vm, id| {
            let control = vm.host.screens.at_mut(id);
            let is_unique = control.number("isUnique") != 0;
            if !is_unique || control.list.find(&a[1]).is_none() {
                control.list.add(&a[1], 0);
            }
            lists::fit(&mut vm.host, id);
        });
        ().into()
    }),
];
const FG_TEXT_LIST: &[Row] = &[("sort", 1, 1, |vm, a| {
    text_of(with(vm, "FGTextList::sort", &a[0], |vm, id| {
        vm.host.screens.at_mut(id).list.sort();
    }))
})];

const SLIDER: &[Row] = &[("setDiscretePositions", 2, 2, |vm, a| {
    let steps = to_int(&a[1]);
    text_of(with(
        vm,
        "FGSlider::setDiscretePositions",
        &a[0],
        |vm, id| {
            vm.host.screens.at_mut(id).steps = steps;
        },
    ))
})];
/// Lines have a name and an address.
#[rustfmt::skip]
const MASTER_LIST: &[Row] = &[
    ("clear", 1, 1, |vm, a| {
        text_of(with(vm, "FGMasterList::clear", &a[0], |vm, id| {
            vm.host.screens.at_mut(id).list.clear();
        }))
    }),
    ("addEntry", 4, 4, |vm, a| {
        text_of(with(vm, "FGMasterList::addEntry", &a[0], |vm, id| {
            let text = format!("{}\t{}", a[1], a[2]);
            vm.host.screens.at_mut(id).list.add(&text, to_int(&a[3]) as i32);
        }))
    }),
    ("deleteEntry", 2, 2, |vm, a| {
        text_of(with(vm, "FGMasterList::deleteEntry", &a[0], |vm, id| {
            let list = &mut vm.host.screens.at_mut(id).list;
            let entry = to_int(&a[1]) as i32;
            list.lines.retain(|line| line.id != entry);
            list.selected = None;
        }))
    }),
    ("setSelected", 2, 2, |vm, a| {
        text_of(with(vm, "FGMasterList::setSelected", &a[0], |vm, id| {
            let list = &mut vm.host.screens.at_mut(id).list;
            let entry = to_int(&a[1]) as i32;
            list.selected = list.lines.iter().position(|line| line.id == entry);
        }))
    }),
    ("getSelected", 1, 1, |vm, a| {
        let id = control(vm, &a[0]).map_or(-1, |control| control.list.id());
        id.to_string().into()
    }),
];

/// The text that a combo box shows is the one of the selected line.
fn update(vm: &mut Vm<World>, id: u32) {
    let control = vm.host.screens.at_mut(id);
    control.text = control.list.text();
}
/// The player or a script chose a line, and the page wants to know.
pub(super) fn chose(vm: &mut Vm<World>, id: u32) {
    update(vm, id);
    let control = vm.host.screens.at(id);
    let command = control.field("command").to_owned();
    let (variable, text) = (control.field("variable").to_owned(), control.text.clone());
    if !variable.is_empty() {
        vm.set_global(variable.trim_start_matches('$'), text);
    }
    vm.eval_text(&command);
}
#[rustfmt::skip]
const COMBO: &[Row] = &[
    ("addEntry", 3, 3, |vm, a| {
        text_of(with(vm, "FGCombo::addEntry", &a[0], |vm, id| {
            let list = &mut vm.host.screens.at_mut(id).list;
            list.add(&a[1], to_int(&a[2]) as i32);
            list.sort();
            update(vm, id);
        }))
    }),
    ("deleteEntry", 2, 2, |vm, a| {
        text_of(with(vm, "FGCombo::deleteEntry", &a[0], |vm, id| {
            let list = &mut vm.host.screens.at_mut(id).list;
            let entry = to_int(&a[1]) as i32;
            if let Some(place) = list.lines.iter().position(|line| line.id == entry) {
                list.lines.remove(place);
            }
            list.selected = None;
            update(vm, id);
        }))
    }),
    ("clear", 1, 1, |vm, a| {
        text_of(with(vm, "FGCombo::clear", &a[0], |vm, id| {
            vm.host.screens.at_mut(id).list.clear();
            update(vm, id);
        }))
    }),
    ("findEntry", 2, 2, |vm, a| {
        let list = control(vm, &a[0]).map(|control| &control.list);
        let id = list.and_then(|list| Some(list.lines[list.find(&a[1])?].id));
        id.map_or(FAILED.into(), |id| id.to_string().into())
    }),
    ("getSelected", 1, 1, |vm, a| {
        let id = control(vm, &a[0]).map_or(-1, |control| control.list.id());
        id.to_string().into()
    }),
    ("getSelectedText", 1, 1, |vm, a| {
        control(vm, &a[0]).map_or("".into(), |control| control.list.text().into())
    }),
    ("setSelected", 2, 2, |vm, a| {
        text_of(with(vm, "FGCombo::setSelected", &a[0], |vm, id| {
            let list = &mut vm.host.screens.at_mut(id).list;
            let entry = to_int(&a[1]) as i32;
            if let Some(place) = list.lines.iter().position(|line| line.id == entry) {
                list.selected = Some(place);
            }
            update(vm, id);
        }))
    }),
    ("selectNext", 1, 1, |vm, a| step(vm, "FGCombo::selectNext", &a[0], false)),
    ("selectPrev", 1, 1, |vm, a| step(vm, "FGCombo::selectPrev", &a[0], true)),
];
fn step(vm: &mut Vm<World>, name: &str, text: &str, back: bool) -> Value {
    text_of(with(vm, name, text, |vm, id| {
        vm.host.screens.at_mut(id).list.step(back);
        chose(vm, id);
    }))
}
