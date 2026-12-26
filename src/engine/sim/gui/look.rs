//! Profiles: the fonts, colours and sounds that controls share.
use super::{super::Sim, art::Font};
use crate::engine::vm::Vm;
use std::rc::Rc;

pub type Color = [u8; 4];

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Justify {
    #[default]
    Left,
    Center,
    Right,
}
pub struct Look {
    pub modal: bool,
    pub tab: bool,
    pub can_focus: bool,
    pub opaque: bool,
    pub border: bool,
    /// Normal, highlighted and not active.
    pub fill: [Color; 3],
    pub edge: [Color; 3],
    /// The first four are for normal, highlighted, inactive and selected text.
    pub colors: [Color; 10],
    pub font: Option<Rc<Font>>,
    pub justify: Justify,
    pub offset: [i32; 2],
    pub auto_width: bool,
    pub auto_height: bool,
    pub base: Rc<str>,
    pub bitmap: Rc<str>,
    pub cursor: Color,
    pub numbers_only: bool,
    pub return_tab: bool,
}
impl Look {
    pub fn text_width(&self, text: &str) -> i32 {
        self.font.as_ref().map_or(0, |font| font.width(text))
    }
    pub fn height(&self) -> i32 {
        self.font.as_ref().map_or(0, |font| font.height)
    }
    /// Where text of this width starts in a wider space.
    pub fn start(&self, space: i32, width: i32) -> i32 {
        match self.justify {
            Justify::Left => 0,
            Justify::Center => (space - width) / 2,
            Justify::Right => space - width,
        }
    }
}

/// Used by controls that name no profile.
const DEFAULTS: &[(&str, &str)] = &[
    ("ShellBitmapButton", "ShellButtonProfile"),
    ("ShellPaneCtrl", "ShellPaneProfile"),
    ("ShellFieldCtrl", "ShellFieldProfile"),
    ("ShellToggleButton", "ShellRadioProfile"),
    ("ShellRadioButton", "ShellRadioProfile"),
    ("ShellScrollCtrl", "NewScrollCtrlProfile"),
    ("GuiControl", "GuiDefaultProfile"),
];

impl Vm<Sim> {
    pub(super) fn color(&self, id: u32, name: &str) -> Color {
        self.host.ints(id, name).map(|n| n as u8)
    }
    /// The profile of a control.
    pub(super) fn look(&mut self, id: u32) -> Rc<Look> {
        let profile = self.host.reference(id, "profile").or_else(|| {
            let mut defaults = DEFAULTS.iter();
            let (_, name) = defaults.find(|(class, _)| self.host.is_a(id, class))?;
            crate::engine::vm::Objects::find(&self.host, name)
        });
        // Object 0 never exists, so it stands for no profile at all.
        let key = profile.unwrap_or(0);
        if let Some(look) = self.host.screen.looks.get(&key) {
            return look.clone();
        }
        let look = Rc::new(self.read_look(profile));
        self.host.screen.looks.insert(key, look.clone());
        look
    }
    fn read_look(&mut self, profile: Option<u32>) -> Look {
        const WHITE: Color = [255; 4];
        const BLACK: Color = [0, 0, 0, 255];
        let Some(id) = profile else {
            return Look {
                modal: true,
                tab: false,
                can_focus: false,
                opaque: false,
                border: false,
                fill: [BLACK; 3],
                edge: [BLACK; 3],
                colors: [WHITE; 10],
                font: self.font("arial", 14),
                justify: Justify::Left,
                offset: [0; 2],
                auto_width: false,
                auto_height: false,
                base: "".into(),
                bitmap: "".into(),
                cursor: BLACK,
                numbers_only: false,
                return_tab: false,
            };
        };
        let font = self.host.text(id, "fontType");
        let [size] = self.host.ints(id, "fontSize");
        let font = self.font(&font, size);
        let on = |name: &str| self.host.ints::<1>(id, name) != [0];
        let states = |name: &str| ["", "HL", "NA"].map(|s| self.color(id, &format!("{name}{s}")));
        // `fontColor` and the like are other names for the first of these.
        let names = ["fontColor", "fontColorHL", "fontColorNA", "fontColorSEL"];
        let colors = std::array::from_fn(|i| {
            let listed = self.host.text_at(id, "fontcolors", &i.to_string());
            let mut parts = listed.split(' ').map(super::layout::int);
            let listed: Color = std::array::from_fn(|_| parts.next().unwrap_or(255) as u8);
            match names.get(i).map(|name| self.color(id, name)) {
                Some(named) if named != WHITE => named,
                _ => listed,
            }
        });
        Look {
            modal: on("modal"),
            tab: on("tab"),
            can_focus: on("canKeyFocus"),
            opaque: on("opaque"),
            border: on("border"),
            fill: states("fillColor"),
            edge: states("borderColor"),
            colors,
            font,
            justify: match &*self.host.text(id, "justify") {
                "center" => Justify::Center,
                "right" => Justify::Right,
                _ => Justify::Left,
            },
            offset: self.host.ints(id, "textOffset"),
            auto_width: on("autoSizeWidth"),
            auto_height: on("autoSizeHeight"),
            base: self.host.text(id, "bitmapBase"),
            bitmap: self.host.text(id, "bitmap"),
            cursor: self.color(id, "cursorColor"),
            numbers_only: on("numbersOnly"),
            return_tab: on("returnTab"),
        }
    }
}
