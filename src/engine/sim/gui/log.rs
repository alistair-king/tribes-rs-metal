//! The list of console lines.
use super::{
    super::Sim,
    paint::{Area, Painter},
};
use crate::engine::vm::{Level, Vm};

impl Vm<Sim> {
    /// Grow with the console, and stay at the end if the player looks there.
    pub(super) fn fit_console(&mut self, id: u32) {
        let Some(font) = self.look(id).font.clone() else {
            return;
        };
        let rect = self.host.rect(id);
        let height = self.console.len() as i32 * font.height;
        if rect.size[1] != height {
            let bottom = self.is_at_bottom(id);
            let lines = self.console.iter();
            let width = lines.map(|(_, line)| font.width(line)).max();
            self.resize(id, rect.at, [width.unwrap_or(0), height]);
            if bottom {
                self.show_bottom(id);
            }
        }
    }
}

pub(super) fn paint(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let Some(font) = &area.look.font else {
        return;
    };
    let [x, y] = area.rect.at;
    let first = ((p.clip.at[1] - y) / font.height).max(0) as usize;
    let count = (p.clip.size[1] / font.height + 2) as usize;
    for (i, (level, line)) in vm.console.iter().enumerate().skip(first).take(count) {
        let color = match level {
            Level::Info => 0,
            Level::Warning => 1,
            Level::Error => 2,
        };
        let at = [x, y + i as i32 * font.height];
        p.text(font, at, line, area.look.colors[color], &[]);
    }
}
