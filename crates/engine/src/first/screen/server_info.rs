//! The dialog with all that is known of a server.
use super::{
    gauges, lists,
    paint::Painter,
    servers::{self, chosen},
    Rect,
};
use crate::{
    first::{
        net::search::{State, PLAYER, TEAM, TEAMS},
        world::World,
    },
    vm::Vm,
};
use std::rc::Rc;

pub(super) const INFO: &str = "FearGui::ServerInfoCtrl";
const TEXT: &str = "ServerInfoText";
/// Numbers of the controls.
const NAME: u32 = 140_500;
const ADDRESS: u32 = 140_501;
const PING: u32 = 140_502;
const RELEASE: u32 = 140_503;
const MODS: u32 = 140_504;
const MISSION: u32 = 140_505;
const PASSWORD: u32 = 140_506;
const DEDICATED: u32 = 140_509;
const REFRESH: u32 = 140_043;
const FAVORITE: u32 = 140_044;
const HIDDEN: u32 = 140_045;
/// Rows and headings.
const FONTS: [&str; 2] = ["sf_white_7.pft", "sf_orange_7.pft"];

/// Show what is known by now, if the dialog is open.
pub(super) fn fill(vm: &mut Vm<World>) {
    let Some(server) = chosen(&vm.host).cloned() else {
        return;
    };
    let Some(front) = vm.host.screens.open.last().copied() else {
        return;
    };
    let family = vm.host.family(front);
    if !family.iter().any(|id| vm.host.screens.at(*id).is(INFO)) {
        return;
    }
    let yes = |is_on: bool| {
        let known = server.state == State::Known;
        Rc::from(match (known, is_on) {
            (false, _) => "N/A",
            (_, true) => "YES",
            (_, false) => "NO",
        })
    };
    for id in family {
        // Without a height, it isn't drawn at all.
        if vm.host.screens.at(id).is(INFO) {
            let high = server.lines.len() as i32 * lists::LINE;
            vm.host.screens.at_mut(id).rect.size[1] = high;
            continue;
        }
        let is_text = vm.host.name(id).eq_ignore_ascii_case(TEXT);
        let control = vm.host.screens.at_mut(id);
        let text = match control.number("tag") {
            NAME => server.name.as_str().into(),
            ADDRESS => server.address.as_str().into(),
            PING => servers::ping(&server).into(),
            RELEASE => server.release.as_str().into(),
            MODS => server.mods.as_str().into(),
            MISSION => server.mission.as_str().into(),
            PASSWORD => yes(server.has_password),
            DEDICATED => yes(server.is_dedicated),
            FAVORITE => {
                control.is_on = server.is_favorite;
                continue;
            }
            HIDDEN => {
                control.is_on = server.is_hidden;
                continue;
            }
            _ if is_text => server.info.as_str().into(),
            _ => continue,
        };
        control.text = text;
    }
}
/// A button of the dialog. True if it was one.
pub(super) fn message(vm: &mut Vm<World>, number: u32) -> bool {
    let Some(address) = chosen(&vm.host).map(|server| server.address.clone()) else {
        return false;
    };
    let now = vm.host.net.time;
    let search = &mut vm.host.net.search;
    if number == REFRESH {
        search.call(&address, now);
    } else if [FAVORITE, HIDDEN].contains(&number) {
        let mut servers = search.servers.iter_mut();
        let server = servers.find(|server| server.address == address).unwrap();
        let old = (server.is_favorite, server.is_hidden);
        // One excludes the other.
        server.is_favorite = number == FAVORITE && !old.0;
        server.is_hidden = number == HIDDEN && !old.1;
        servers::changed(vm);
    } else {
        return false;
    }
    fill(vm);
    true
}

impl Painter<'_> {
    pub(super) fn server_info(&mut self, id: u32, area: Rect) {
        let [Some(usual), Some(heading)] = FONTS.map(|name| self.font(name)) else {
            return;
        };
        let high = usual.height + 2;
        let lines = chosen(&self.vm.host).map(|server| server.lines.clone());
        let lines = lines.unwrap_or_default();
        let world = &mut self.vm.host;
        world.screens.at_mut(id).rect.size[1] = high * lines.len() as i32;
        lists::fit(world, id);
        let mut places = [Vec::new(), Vec::new()];
        for (i, line) in lines.iter().enumerate() {
            let Some((kind, text)) = line.split_at_checked(TEAM.len()) else {
                continue;
            };
            let places = &mut places[usize::from(kind != TEAM && kind != TEAMS)];
            let is_heading = kind != TEAM && kind != PLAYER;
            let texts = if is_heading {
                let columns = gauges::columns(text);
                *places = columns.iter().map(|(at, _)| *at).collect();
                columns.into_iter().map(|(_, text)| text).collect()
            } else {
                text.split('\t').map(str::to_owned).collect::<Vec<_>>()
            };
            let font = if is_heading { &heading } else { &usual };
            let around = self.clip;
            let y = area.at[1] + i as i32 * high;
            for (n, text) in texts.iter().enumerate() {
                let Some(at) = places.get(n) else {
                    break;
                };
                let next = places.get(n + 1).copied().unwrap_or(area.size[0]);
                self.clip = around.both(Rect {
                    at: [area.at[0] + at, y],
                    size: [next - at - 2, high],
                });
                self.text(Some(font), [area.at[0] + at + 4, y], text);
            }
            self.clip = around;
        }
    }
}
