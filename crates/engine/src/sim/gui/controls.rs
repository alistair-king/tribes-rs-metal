//! Text, buttons and pictures: what they hold and what scripts can ask them.
use super::{
    super::{
        methods::{this, Row},
        Sim,
    },
    layout::int,
};
use crate::vm::{number::to_float, Level, Vm};
use std::rc::Rc;

/// Buttons that are on or off.
const SWITCHES: [&str; 2] = ["GuiCheckBoxCtrl", "GuiRadioCtrl"];

impl Vm<Sim> {
    fn is_switch(&self, id: u32) -> bool {
        SWITCHES.iter().any(|class| self.host.is_a(id, class))
    }
    /// A control appears on screen.
    pub(super) fn prepare(&mut self, id: u32) {
        let is = |vm: &Self, class| vm.host.is_a(id, class);
        if is(self, "GuiTextCtrl") {
            let text = self.host.text(id, "text");
            if self.host.screen.control(id).given != text {
                self.show_text(id, &text);
            }
        }
        self.host.screen.control(id).seen = "".into();
        self.follow_variable(id);
        if is(self, "GuiMLTextCtrl") {
            self.fit_page(id);
        } else if is(self, "GuiMessageVectorCtrl") {
            self.fit_messages(id);
        } else if self.is_list(id) {
            self.fit_list(id);
        } else if is(self, "GuiCommanderMap") {
            self.wake_map(id);
        } else {
            self.fit(id);
        }
        self.arrange_list(id);
        if is(self, "GuiScrollCtrl") {
            self.settle(id);
        }
    }
    /// Read the variable that a control shows, if a script changed it.
    pub(super) fn follow_variable(&mut self, id: u32) {
        let name = self.host.text(id, "variable");
        if name.is_empty() || self.host.is_a(id, "GuiSliderCtrl") {
            return;
        }
        let value = self.global(name.trim_start_matches('$'));
        let control = self.host.screen.control(id);
        if control.seen != value {
            control.seen = value.clone();
            self.set_value(id, &value);
        }
    }
    /// The player changed a control, so its variable follows.
    pub(super) fn write_variable(&mut self, id: u32) {
        let name = self.host.text(id, "variable");
        if !name.is_empty() {
            let value = self.value(id);
            self.host.screen.control(id).seen = value.clone();
            self.set_global(name.trim_start_matches('$'), value);
        }
    }
    /// Run code of a control, which finds it in `$ThisControl`.
    pub(super) fn command(&mut self, id: u32, field: &str) {
        let code = self.host.text(id, field);
        if self.is_foreign(&code) {
            let text = format!("Refused to run a text from the server: {code}");
            return self.print(Level::Error, text);
        }
        if !code.is_empty() {
            self.set_global("ThisControl", id);
            self.eval_text(&code);
        }
    }

    pub(super) fn value(&self, id: u32) -> Rc<str> {
        let is = |class| self.host.is_a(id, class);
        if self.is_switch(id) {
            let on = self.host.screen.is_on(id);
            return if on { "1" } else { "0" }.into();
        }
        if ["HudBarBaseCtrl", "GuiSliderCtrl"].into_iter().any(is) {
            return self.host.text(id, "value");
        }
        self.host.screen.shown(id)
    }
    pub(super) fn set_value(&mut self, id: u32, value: &str) {
        let is = |class| self.host.is_a(id, class);
        if self.is_switch(id) {
            self.host.screen.control(id).on = super::truth(value);
        } else if is("GuiSliderCtrl") {
            self.move_slider(id, to_float(value) as f32);
        } else if is("HudBarBaseCtrl") {
            self.host.set(id, "value", value);
        } else {
            self.show_text(id, value);
        }
    }
    pub(super) fn show_text(&mut self, id: u32, text: &str) {
        let given = self.host.text(id, "text");
        self.host.screen.control(id).given = given;
        if self.host.is_a(id, "GuiMLTextCtrl") {
            return self.set_page(id, text);
        }
        if self.is_edit(id) {
            return self.set_edit(id, text);
        }
        self.host.screen.control(id).text = text.into();
        if self.host.is_a(id, "GuiTextCtrl") {
            self.fit(id);
        }
    }
    /// Buttons without text of their own have it in a field.
    pub(in crate::sim) fn button_text(&self, id: u32) -> Rc<str> {
        let shown = self.host.screen.shown(id);
        match shown.is_empty() {
            true => self.host.text(id, "text"),
            false => shown,
        }
    }
    pub(super) fn bitmap_name(&self, id: u32) -> Rc<str> {
        if &*self.host.text(id, "useVariable") == "1" {
            let name = self.host.text(id, "variable");
            return self.global(name.trim_start_matches('$'));
        }
        self.host.text(id, "bitmap")
    }
    /// Take the size that the text or the pictures need.
    fn fit(&mut self, id: u32) {
        let look = self.look(id);
        let rect = self.host.rect(id);
        let mut size = rect.size;
        if self.host.is_a(id, "GuiTextCtrl") {
            if look.auto_width {
                size[0] = look.text_width(&self.host.screen.shown(id));
            }
            if look.auto_height {
                size[1] = look.height() + 4;
            }
        }
        if let Some(least) = self.least_size(id, &look) {
            let least = std::array::from_fn(|i| least[i].unwrap_or(self.least(id)[i]));
            self.host.set(id, "minExtent", &super::layout::print(least));
        }
        self.resize(id, rect.at, size);
    }
    fn least(&self, id: u32) -> [i32; 2] {
        self.host.ints(id, "minExtent")
    }
    /// Swap the picture of a control.
    fn set_bitmap(&mut self, id: u32, name: &str) {
        self.host.set(id, "bitmap", name);
        if &*self.host.text(id, "autoResize") == "1" {
            if let Some(image) = self.image(name) {
                self.resize(id, self.host.rect(id).at, image.size);
            }
        }
    }
}

pub(super) const CALLS: &[Row] = &[
    ("GuiTextCtrl", "setText", |vm, a| {
        vm.show_text(this(a), &a[1]);
        ().into()
    }),
    ("GuiButtonBaseCtrl", "setText", |vm, a| {
        vm.show_text(this(a), &a[1]);
        ().into()
    }),
    ("GuiButtonBaseCtrl", "getText", |vm, a| {
        vm.button_text(this(a)).into()
    }),
    ("GuiButtonBaseCtrl", "performClick", |vm, a| {
        vm.act(this(a));
        ().into()
    }),
    ("GuiBitmapCtrl", "setBitmap", |vm, a| {
        vm.set_bitmap(this(a), &a[1]);
        ().into()
    }),
    ("GuiChunkedBitmapCtrl", "setBitmap", |vm, a| {
        vm.set_bitmap(this(a), &a[1]);
        ().into()
    }),
    ("HudBitmapCtrl", "setBitmap", |vm, a| {
        vm.set_bitmap(this(a), &a[1]);
        ().into()
    }),
    ("GuiSliderCtrl", "getValue", |vm, a| {
        vm.host.text(this(a), "value").into()
    }),
    ("ShellPaneCtrl", "setTitle", |vm, a| {
        vm.show_text(this(a), &a[1]);
        ().into()
    }),
    ("ShellDlgFrame", "setTitle", |vm, a| {
        vm.show_text(this(a), &a[1]);
        ().into()
    }),
];

impl Vm<Sim> {
    /// A button was pressed and let go, or a key stands for it.
    pub(super) fn act(&mut self, id: u32) {
        if !self.host.screen.is_active(id) {
            return;
        }
        if self.host.is_a(id, "GuiCheckBoxCtrl") {
            let control = self.host.screen.control(id);
            control.on = !control.on;
        } else if self.host.is_a(id, "GuiRadioCtrl") {
            self.choose(id);
        }
        self.write_variable(id);
        self.command(id, "command");
        self.notify(id, "onAction", &[]);
    }
    /// Turn on one radio button and turn off the others of its group.
    fn choose(&mut self, id: u32) {
        let number = |vm: &Self, id| int(&vm.host.text(id, "groupNum"));
        let own = number(self, id);
        let others = self.holder(id).map(|holder| self.members(holder));
        for other in others.unwrap_or_default() {
            if self.host.is_a(other, "GuiRadioCtrl") && number(self, other) == own {
                self.host.screen.control(other).on = false;
                if other != id {
                    self.write_variable(other);
                }
            }
        }
        self.host.screen.control(id).on = true;
    }
    pub(super) fn field_number(&self, id: u32, name: &str) -> f32 {
        to_float(&self.host.text(id, name)) as f32
    }
}
