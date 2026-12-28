//! The pointer and the keyboard on their way to a control.
use super::{
    super::{sound::Place, Sim},
    paint::Area,
    scroll::Part,
    window::Grip,
};
use crate::vm::Vm;

/// Milliseconds between the presses of a double click.
const TWICE: u32 = 500;
/// Milliseconds until a held button acts again, first and later.
const FIRST_REPEAT: u32 = 400;
const REPEAT: u32 = 60;

#[derive(Default)]
pub(super) struct Mouse {
    pub at: [i32; 2],
    /// The control below the pointer.
    over: Option<u32>,
    /// The control that got the press, until the button is up.
    held: Option<u32>,
    /// The part of a scroll bar that got it, and when it acts again.
    part: Option<(usize, Part)>,
    repeat: u32,
    /// The last press: its time, its control, and whether it was the second.
    pressed: u32,
    last: Option<u32>,
    twice: bool,
    /// What the button holds of a window.
    pub grip: Option<Grip>,
    /// The window whose close button is below the pointer.
    pub closes: Option<u32>,
}
impl super::Screen {
    /// The control below the pointer, if there is a pointer.
    pub(super) fn pointed_control(&self) -> Option<u32> {
        self.mouse.over.filter(|_| self.cursor)
    }
}
impl Mouse {
    pub(super) fn forget(&mut self, id: u32) {
        self.over = self.over.filter(|over| *over != id);
        self.held = self.held.filter(|held| *held != id);
    }
}

impl Vm<Sim> {
    /// Whether the pointer is on a control, and pressing it.
    pub(super) fn pointed(&self, id: u32) -> (bool, bool) {
        let screen = &self.host.screen;
        let over = screen.cursor && screen.mouse.over == Some(id);
        (over, over && screen.mouse.held == Some(id))
    }
    fn reacts(&self, id: u32) -> bool {
        let screen = &self.host.screen;
        screen.is_active(id) && screen.is_awake(id)
    }
    /// The highest control at a place that does not let clicks through.
    fn hit(&mut self, id: u32, at: [i32; 2]) -> u32 {
        for child in self.members(id).into_iter().rev() {
            if !self.host.is_a(child, "GuiControl") || &*self.host.text(child, "visible") != "1" {
                continue;
            }
            let rect = self.host.rect(child);
            if rect.holds(at) {
                let inside = [at[0] - rect.at[0], at[1] - rect.at[1]];
                let hit = self.hit(child, inside);
                let own = [at[0] - rect.at[0], at[1] - rect.at[1]];
                if self.look(hit).modal && (hit != child || self.takes_pointer(child, own)) {
                    return hit;
                }
            }
        }
        id
    }
    fn target(&mut self, at: [i32; 2]) -> Option<u32> {
        let roots = self.host.screen.roots();
        roots.into_iter().rev().find_map(|root| {
            let hit = self.hit(root, at);
            self.look(hit).modal.then_some(hit)
        })
    }

    /// Where the pointer is in a control that is drawn there, if it is.
    pub(super) fn pointer_in(&self, area: &Area) -> Option<[i32; 2]> {
        let screen = &self.host.screen;
        let over = screen.cursor && screen.mouse.over == Some(area.id);
        let [x, y] = screen.mouse.at;
        over.then(|| [x - area.rect.at[0], y - area.rect.at[1]])
    }
    /// The parts of a scroll bar below the pointer and in its grip.
    pub(super) fn scroll_parts(&self, id: u32) -> [Option<(usize, Part)>; 2] {
        let mouse = &self.host.screen.mouse;
        let held = mouse.part.filter(|_| mouse.held == Some(id));
        let over = (mouse.over == Some(id)).then(|| self.grab(id, self.inside_of(id)));
        [over.flatten(), held]
    }
    /// The pointer from the top left corner of a control.
    pub(super) fn inside_of(&self, id: u32) -> [i32; 2] {
        let ([x, y], place) = (self.host.screen.mouse.at, self.placed(id).at);
        [x - place[0], y - place[1]]
    }

    /// The pointer is at this pixel of the canvas.
    pub fn point(&mut self, at: [i32; 2]) {
        let before = self.host.screen.mouse.over;
        self.host.screen.mouse.at = at;
        if self.host.screen.open.is_some() {
            return self.point_menu(at);
        }
        self.host.screen.mouse.over = self.target(at);
        let over = self.host.screen.mouse.over;
        if before != over && self.host.screen.cursor {
            if let Some(id) = over.filter(|id| self.reacts(*id) && !self.is_window(*id)) {
                self.button_sound(id, "soundButtonOver");
            }
            for (id, name) in [(before, "onMouseLeave"), (over, "onMouseEnter")] {
                self.mouse_event(id, name);
            }
        }
        self.point_window();
        if let Some(held) = self.host.screen.mouse.held {
            self.drag(held);
        }
    }
    /// Only the profiles of buttons have sounds.
    pub(super) fn button_sound(&mut self, id: u32, field: &str) {
        if let Some(profile) = self.host.reference(id, "profile") {
            self.sound_of(profile, field, Place::Flat);
        }
    }
    /// Some controls only pass the mouse on to scripts.
    fn mouse_event(&mut self, id: Option<u32>, name: &str) {
        let id = id.filter(|id| self.host.is_a(*id, "GuiMouseEventCtrl"));
        if let Some(id) = id {
            let place = super::layout::print(self.host.screen.mouse.at);
            let count = if self.host.screen.mouse.twice {
                "2"
            } else {
                "1"
            };
            self.notify(id, name, &["0".into(), place.into(), count.into()]);
        }
    }
    fn drag(&mut self, id: u32) {
        let at = self.inside_of(id);
        if let Some((axis, Part::Thumb(taken))) = self.host.screen.mouse.part {
            self.drag_thumb(id, axis, taken, at[axis]);
        } else if self.host.is_a(id, "GuiSliderCtrl") {
            self.drag_slider(id, at[0]);
        } else if self.is_edit(id) {
            self.point_edit(id, at[0], false);
        } else if self.host.is_a(id, "GuiCommanderMap") {
            self.drag_map(id);
        } else if self.is_window(id) {
            self.drag_window(id);
        } else if self.is_view(id) {
            self.drag_model(id);
        } else {
            self.mouse_event(Some(id), "onMouseDragged");
        }
    }
    /// Buttons of a scroll bar go on while they are held.
    pub(in super::super) fn repeat_press(&mut self) {
        let screen = &self.host.screen;
        let (clock, mouse) = (screen.clock, &screen.mouse);
        let (Some(id), Some((axis, part))) = (mouse.held, mouse.part) else {
            return;
        };
        if clock >= mouse.repeat && !matches!(part, Part::Thumb(_)) {
            if self.grab(id, self.inside_of(id)) == Some((axis, part)) {
                self.scroll_step(id, axis, part);
            }
            self.host.screen.mouse.repeat = clock + REPEAT;
        }
    }
    /// With shift, a click adds to what is selected.
    pub fn hold_shift(&mut self, down: bool) {
        self.host.screen.many = down;
    }
    /// A mouse button. False if nobody wants it.
    pub fn press(&mut self, button: u32, down: bool) -> bool {
        if !self.host.screen.cursor {
            return false;
        }
        let at = self.host.screen.mouse.at;
        if self.press_menu(at, down) {
            return true;
        }
        self.point(at);
        if !down {
            let Some(held) = self.host.screen.mouse.held.take() else {
                return false;
            };
            self.host.screen.mouse.part = None;
            let over = self.host.screen.mouse.over == Some(held);
            if self.host.is_a(held, "GuiCommanderMap") {
                self.release_map(held, self.host.screen.many);
            } else if self.is_view(held) {
                self.hold_model(held, None);
            } else if self.host.is_a(held, "GuiSliderCtrl") {
                self.command(held, "command");
            } else if self.is_window(held) {
                self.release_window(held);
            }
            if over && self.is_button(held) {
                self.act(held);
            } else if over && self.host.is_a(held, "GuiMLTextCtrl") {
                self.follow_link(held, self.inside_of(held));
            }
            self.mouse_event(Some(held), "onMouseUp");
            return true;
        }
        let Some(id) = self.host.screen.mouse.over else {
            return false;
        };
        let mouse = &mut self.host.screen.mouse;
        let clock = self.host.screen.clock;
        let soon = clock.saturating_sub(mouse.pressed) < TWICE;
        mouse.twice = button == 0 && soon && mouse.last == Some(id) && !mouse.twice;
        (mouse.pressed, mouse.last) = (clock, Some(id));
        if self.reacts(id) {
            if button == 0 && !self.is_window(id) {
                self.button_sound(id, "soundButtonDown");
            }
            self.take_press(id, button);
        }
        true
    }
    fn take_press(&mut self, id: u32, button: u32) {
        let (at, twice) = (self.inside_of(id), self.host.screen.mouse.twice);
        if button == 0 {
            self.host.screen.mouse.held = Some(id);
            if self.look(id).can_focus {
                self.focus(Some(id));
            }
        }
        let many = self.host.screen.many;
        if self.is_list(id) {
            self.press_list(id, at, button, twice);
        } else if self.host.is_a(id, "GuiCommanderMap") {
            self.host.screen.mouse.held = Some(id);
            self.press_map(id, button, many);
        } else if self.host.is_a(id, "GuiCommanderTree") {
            self.press_tree(id, button, twice, many);
        } else if self.is_view(id) {
            self.host.screen.mouse.held = Some(id);
            self.hold_model(id, Some(button));
        } else if button != 0 {
            self.mouse_event(Some(id), "onRightMouseDown");
        } else if self.host.is_a(id, "GuiScrollCtrl") {
            let part = self.grab(id, at);
            self.host.screen.mouse.part = part;
            self.host.screen.mouse.repeat = self.host.screen.clock + FIRST_REPEAT;
            if let Some((axis, part)) = part {
                self.scroll_step(id, axis, part);
            }
        } else if self.is_window(id) {
            self.press_window(id, at);
        } else if self.is_popup(id) {
            self.host.screen.mouse.held = None;
            self.open_menu(id);
        } else if self.host.is_a(id, "ShellTabGroupCtrl") {
            let tab = self.tab_at(id, at);
            self.select_tab(id, tab);
        } else if self.host.is_a(id, "GuiSliderCtrl") {
            self.drag_slider(id, at[0]);
        } else if self.is_edit(id) {
            self.point_edit(id, at[0], true);
        } else {
            self.mouse_event(Some(id), "onMouseDown");
        }
    }
    /// The mouse wheel. False if the game may have it.
    pub fn turn(&mut self, notches: i32) -> bool {
        if !self.host.screen.cursor {
            return false;
        }
        let over = self.host.screen.mouse.over;
        self.wheel_menu(notches) || over.is_some_and(|id| self.wheel(id, notches))
    }
    fn is_button(&self, id: u32) -> bool {
        let kinds = [
            "GuiButtonCtrl",
            "GuiButtonBaseCtrl",
            "GuiCheckBoxCtrl",
            "GuiRadioCtrl",
        ];
        kinds.iter().any(|class| self.host.is_a(id, class))
    }

    /// A dialog that asks for a key gets the next one, whatever it is. Shift
    /// and the like count when they go up, as another key may follow.
    pub fn capture(&mut self, device: &str, action: &str, down: bool) -> bool {
        let screen = &self.host.screen;
        let mut awake = screen.controls.keys().filter(|id| screen.is_awake(**id));
        let id = awake.find(|id| self.host.is_a(**id, "GuiInputCtrl"));
        let Some(id) = id.copied() else { return false };
        let alone = ["shift", "control", "alt"].iter();
        let alone = alone.clone().any(|name| action.ends_with(name));
        if alone == down {
            // The end of a click that opened the dialog is for others.
            return down;
        }
        self.notify(id, "onInputEvent", &[device.into(), action.into()]);
        true
    }

    /// A key went down. False if the game may have it.
    pub fn key(&mut self, action: &str) -> bool {
        let Some(root) = self.host.screen.roots().last().copied() else {
            return false;
        };
        if self.menu_key(action) {
            return true;
        }
        let focus = self.host.screen.focus.filter(|id| self.reacts(*id));
        if let Some(id) = focus {
            if self.is_edit(id) && self.edit_key(id, action) {
                return true;
            }
            if self.is_list(id) && self.list_key(id, action) {
                return true;
            }
        }
        if self.host.screen.cursor && ["tab", "shift tab"].contains(&action) {
            self.next_control(action != "tab");
            return true;
        }
        // Keys stand for the buttons of the highest dialog only.
        let found = self.accelerated(root, action);
        if let Some(id) = found {
            self.act(id);
        }
        found.is_some()
    }
    fn accelerated(&self, id: u32, action: &str) -> Option<u32> {
        if !self.shows(id) {
            return None;
        }
        let key = self.host.text(id, "accelerator");
        if !key.is_empty() && key.eq_ignore_ascii_case(action) && self.reacts(id) {
            return Some(id);
        }
        let members = self.members(id).into_iter();
        let mut members = members.filter(|id| self.host.is_a(*id, "GuiControl"));
        members.find_map(|id| self.accelerated(id, action))
    }

    pub(super) fn focus(&mut self, id: Option<u32>) {
        let before = std::mem::replace(&mut self.host.screen.focus, id);
        if let Some(before) = before.filter(|before| Some(*before) != id && self.is_edit(*before)) {
            self.leave_edit(before);
        }
    }
    /// Controls that the tab key reaches, in order.
    fn tabs(&mut self, id: u32, found: &mut Vec<u32>) {
        if !self.host.is_a(id, "GuiControl") || !self.shows(id) {
            return;
        }
        if self.look(id).tab && self.host.screen.is_active(id) {
            found.push(id);
        }
        for child in self.members(id) {
            self.tabs(child, found);
        }
    }
    pub(super) fn first_tab(&mut self, root: u32) -> Option<u32> {
        let mut found = Vec::new();
        self.tabs(root, &mut found);
        found.first().copied()
    }
    pub(super) fn next_control(&mut self, back: bool) {
        let Some(root) = self.host.screen.roots().last().copied() else {
            return;
        };
        let mut found = Vec::new();
        self.tabs(root, &mut found);
        let now = found
            .iter()
            .position(|id| Some(*id) == self.host.screen.focus);
        let count = found.len();
        let next = match (now, back) {
            (Some(i), false) => i + 1,
            (Some(i), true) => i + count - 1,
            (None, _) => 0,
        };
        if count > 0 {
            self.focus(Some(found[next % count]));
        }
    }
}
