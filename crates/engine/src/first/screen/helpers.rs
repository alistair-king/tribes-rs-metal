//! What the program itself does for some pages, beside their scripts.
use super::{find, functions, hide, input, map, servers, settings};
use crate::{first::world::World, vm::Vm};

/// A page has just opened.
pub(super) fn opened(vm: &mut Vm<World>, page: u32) {
    if &*vm.host.name(page) == "quitGui" {
        vm.host.screens.wants_to_quit = true;
    }
    settings::opened(vm, page);
    if &*vm.host.name(page) == "ConnectGui" {
        let mode = vm.global("pref::PlayGameMode").to_ascii_uppercase();
        let choice = match &*mode {
            "HOST" => "IDGUI_CREATE_SERVER",
            "TRAIN" => "IDGUI_TEMP",
            _ => "IDGUI_JOIN_GAME",
        };
        if let Some(id) = find(vm, choice) {
            input::act(vm, id);
        }
    }
}
/// A control sends its number. True if that is all that happens.
pub(super) fn message(vm: &mut Vm<World>, number: u32) -> bool {
    let is = |vm: &Vm<World>, name: &str| vm.number_named(name) == Some(number);
    let pages = vm.host.pages();
    let on = |name: &str| pages.first().is_some_and(|page| &**page == name);
    if on("CreateServerGui") && is(vm, "IDCTG_SERVER_CREATE") {
        vm.eval_text("$SinglePlayer=false;createServer($pref::lastMission);");
        return true;
    }
    if on("JoinGameGui") {
        return servers::message(vm, number);
    }
    if on("CommandGui") || on("commandGui") {
        return map::message(vm, number);
    }
    if !on("PlayerSetupGui") {
        return settings::message(vm, number);
    }
    let name = find(vm, "IDCTG_PLYR_CFG_TEXT_EDIT");
    let name = name.map(|id| functions::value(vm, id));
    if is(vm, "IDCTG_PLYR_CFG_TEXT_EDIT") {
        let has_name = name.is_some_and(|name| !name.trim_matches(' ').is_empty());
        if let Some(done) = find(vm, "IDCTG_NEW_PLAYER") {
            vm.host.screens.at_mut(done).is_active = has_name;
        }
    } else if is(vm, "IDCTG_NEW_PLAYER") {
        if let Some(name) = name.filter(|name| !name.is_empty()) {
            vm.call("AddPlayerConfig", &[name]);
        }
        hide(vm);
        return true;
    }
    false
}
