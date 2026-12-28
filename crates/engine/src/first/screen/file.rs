//! `.gui` files. Every class of the original writes its own fields and then
//! those of the class it is made from, so a file only reads with this table.
use crate::{invalid, vm::from_bytes};
use std::{collections::BTreeMap, io};

/// Most texts have a fixed place, with whatever was in memory behind them.
const PLACE: usize = 81;
/// Deeper than any screen of the game.
const DEEPEST: usize = 32;

#[derive(Clone, Debug, PartialEq)]
pub enum Field {
    Number(u32),
    Text(String),
}
/// A control as the file has it.
#[derive(Debug)]
pub struct Stored {
    pub class: &'static str,
    /// By which scripts find it. Often empty.
    pub name: String,
    pub fields: BTreeMap<&'static str, Field>,
    pub members: Vec<Stored>,
}
impl Stored {
    pub fn number(&self, field: &str) -> u32 {
        match self.fields.get(field) {
            Some(Field::Number(n)) => *n,
            _ => 0,
        }
    }
    pub fn text(&self, field: &str) -> &str {
        match self.fields.get(field) {
            Some(Field::Text(text)) => text,
            _ => "",
        }
    }
    /// This control and all inside of it.
    pub fn count(&self) -> usize {
        1 + self.members.iter().map(Self::count).sum::<usize>()
    }
}

/// How a field is stored. A name of `_` means that the original skips it.
enum Form {
    /// Four bytes.
    N(&'static str),
    /// One byte.
    B(&'static str),
    /// A text in a fixed place.
    Z(&'static str),
    /// A text after its length.
    S(&'static str),
    /// Only from this version on.
    From(u32, &'static Form),
    /// Only before this version.
    Before(u32, &'static Form),
    /// A text only if the byte before it is 255.
    Border(&'static str),
}
use Form::{Before, Border, From, B, N, S, Z};

/// The first four letters or the whole name in the file, the class, what it is
/// made from, and its own fields.
type Class = (&'static str, &'static str, &'static str, &'static [Form]);

const CONTROL: &str = "SGct";
const ACTIVE: &str = "SGac";
const TEXT: &str = "SGst";
const COMBO: &str = "combo";
const GAUGE: &str = "FGhc";

#[rustfmt::skip]
const CLASSES: &[Class] = &[
    (ACTIVE, "SimGui::ActiveCtrl", CONTROL, &[B("active"), N("message")]),
    (TEXT, "SimGui::SimpleText", ACTIVE, &[
        N("_"), N("_"), N("fontDisabled"), N("font"), N("fontHighlight"), N("textTag"), Z("text"),
        N("align"), N("down"),
    ]),
    (COMBO, "FearGui::FGComboBox", TEXT, &[N("_"), S("title")]),
    (GAUGE, "FearGui::HudCtrl", CONTROL, &[N("across"), N("downPart"), N("_"), N("_"), N("shown")]),
    ("SGbm", "SimGui::BitmapCtrl", ACTIVE, &[N("bitmap"), Z("_"), B("isClear")]),
    ("SGbb", "SimGui::BitmapBox", CONTROL, &[N("pictures")]),
    ("SGab", "SimGui::AnimateBMA", ACTIVE, &[
        N("pictures"), N("delay"), N("isOnce"), N("pause"),
        N("_"), N("_"), N("_"), N("_"), N("_"), N("_"), N("_"), N("_"),
    ]),
    ("SGpl", "SimGui::PaletteCtrl", CONTROL, &[N("palette"), Z("_")]),
    ("SGtm", "SimGui::TimerCtrl", CONTROL, &[N("message"), N("start"), N("step")]),
    ("SGsC", "SimGui::ScrollContentCtrl", CONTROL, &[]),
    ("SGsc", "SimGui::ScrollCtrl", CONTROL, &[
        N("pictures"), B("byKeys"), N("acrossBar"), N("downBar"), B("steady"),
    ]),
    ("SGmc", "SimGui::MatrixCtrl", "SGsc", &[N("headWide"), N("headHigh")]),
    ("SGpc", "SimGui::ProgressCtrl", ACTIVE, &[N("start"), N("end"), N("color")]),
    ("SGtl", "SimGui::TextList", ACTIVE, &[
        N("fontTag"), N("fontHighlight"), N("fontDisabled"), B("enumerate"), B("isUnique"),
    ]),
    ("SGtf", "SimGui::TextFormat", ACTIVE, &[]),
    ("SGtw", "SimGui::TextWrap", ACTIVE, &[N("_"), N("font"), N("_"), N("fontTag"), N("_"), N("_")]),
    ("SGsl", "SimGui::Slider", ACTIVE, &[N("start"), N("range"), N("position")]),
    ("SGte", "SimGui::TextEdit", TEXT, &[N("onlyNumbers"), N("_"), N("_"), N("most")]),
    ("SGts", "SimGui::TSControl", CONTROL, &[B("_")]),
    ("SGcb", "SimGui::ComboBox", TEXT, &[]),
    ("SGtb", "SimGui::TestButton", TEXT, &[]),
    ("FGub", "FearGui::FGUniversalButton", ACTIVE, &[
        N("version"), N("group"), From(2, &S("pictures")), Before(2, &N("picturesTag")),
        N("_"), N("_"), B("isOn"), From(1, &B("isCheck")), From(3, &B("isMirrored")),
    ]),
    ("FGsb", "FearGui::FGShellBorder", CONTROL, &[Border("bitmap")]),
    ("MMsb", "FearGui::MMShellBorder", CONTROL, &[Border("bitmap")]),
    ("FGpa", "FearGui::FGPaletteCtrl", CONTROL, &[N("palette"), Z("_")]),
    ("FGbx", "FearGui::FearGuiBox", CONTROL, &[]),
    ("FGdx", "FearGui::FGDlgBox", ACTIVE, &[N("_")]),
    ("FGdg", "FearGui::FearGuiDialog", CONTROL, &[N("_"), N("_")]),
    ("FGad", "FearGui::FearGuiAbortDlg", "FGdg", &[N("_"), N("_")]),
    ("FGpg", "FearGui::FearGuiPage", CONTROL, &[]),
    ("FGmu", "FearGui::FearGuiMenu", CONTROL, &[N("_"), N("_")]),
    ("FGkt", "FearGui::FGControl", CONTROL, &[]),
    ("FGcp", "FearGui::FGCommandPanel", CONTROL, &[]),
    ("FGcx", "FearGui::FGCommandBox", CONTROL, &[]),
    ("FGcv", "FearGui::FGCommandView", CONTROL, &[]),
    ("FGos", "FearGui::CMDObserve", CONTROL, &[]),
    ("FGpm", "FearGui::FGPopUpMenu", CONTROL, &[]),
    ("FGhx", "FearGui::FGHelpCtrl", CONTROL, &[]),
    ("FGlg", "FearGui::FGLagIndicator", CONTROL, &[]),
    ("FGib", "FearGui::FGIRCBanControl", CONTROL, &[]),
    ("Ficp", "FearGui::FGIRCChannelPropertiesControl", CONTROL, &[]),
    ("Fijc", "FearGui::FGIRCJoinControl", CONTROL, &[]),
    ("MeIT", "MEInspectTagList", CONTROL, &[]),
    ("FCpR", "CenterPrint", CONTROL, &[]),
    ("FGCc", "FearGui::TSCommander", "SGts", &[]),
    ("FGcm", "FearGui::FGChatMenu", CONTROL, &[N("_"), S("_")]),
    ("FGst", "FearGui::FGSimpleText", TEXT, &[]),
    ("FGcf", "FearGui::CFGButton", TEXT, &[
        N("_"), S("map"), N("downAction"), N("downValue"), N("upAction"), N("upValue"), N("_"),
    ]),
    ("FGcz", "FearGui::FGCurrentCommand", TEXT, &[]),
    ("FGtc", "FearGui::FGIRCTopicCtrl", TEXT, &[]),
    ("MebT", "MEButton", TEXT, &[]),
    ("MepL", "MEPopup", TEXT, &[]),
    ("Mepb", "MEPopupButton", TEXT, &[]),
    ("MecK", "MECheck", TEXT, &[B("isOn")]),
    ("Merb", "MERadio", TEXT, &[B("isOn")]),
    ("SGtk", "SimGui::TestCheck", TEXT, &[B("isOn")]),
    ("SGtr", "SimGui::TestRadial", TEXT, &[B("isOn")]),
    ("FGmi", "FearGui::FGMenuItem", TEXT, &[N("page"), B("isOn"), B("_")]),
    ("FGtb", "FearGui::FGTab", TEXT, &[N("page"), N("isOn")]),
    ("FGte", "FearGui::TestEdit", "SGte", &[]),
    ("FGit", "FearGui::FGIRCTextEdit", "SGte", &[]),
    ("Fiae", "FearGui::FGIRCActiveTextEdit", "SGte", &[]),
    ("MeTe", "METextEdit", "SGte", &[]),
    ("FGct", "FearGui::FearGuiChat", "SGte", &[N("_"), N("_"), N("_"), N("_")]),
    ("FGcd", "FearGui::FearGuiChatDisplay", GAUGE, &[N("_"), N("_"), N("lines"), N("_"), N("_")]),
    ("FGch", "FearGui::Crosshair", GAUGE, &[]),
    ("FGsw", "FearGui::FearGuiSwitch", ACTIVE, &[N("_"), N("_"), N("_"), B("isOn")]),
    ("FGrb", "FearGui::FearGuiRadio", ACTIVE, &[B("isOn")]),
    ("FGik", "FearGui::FGIRCScrollChannel", ACTIVE, &[B("isRight")]),
    ("FGtm", "FearGui::FGTabMenu", ACTIVE, &[N("_")]),
    ("FGsk", "FearGui::FGSlider", "SGsl", &[N("_"), N("version")]),
    ("FGsl", "FearGui::FearGuiScrollCtrl", "SGmc", &[N("_"), N("_")]),
    ("FGmx", "FearGui::FGHudMatrix", "SGmc", &[N("_"), N("_"), N("_"), N("_")]),
    ("FGtl", "FearGui::FGTextList", "SGtl", &[]),
    ("MetL", "METextList", "SGtl", &[]),
    ("FGtf", "FearGui::FGTextFormat", "SGtf", &[N("_")]),
    ("FGsv", "FearGui::ShapeView", ACTIVE, &[S("shape")]),
    ("Fskv", "FearGui::SkinView", ACTIVE, &[S("skin")]),
    ("FGsm", "FearGui::SmackerCtrl", ACTIVE, &[
        N("film"), B("fits"), From(1, &N("_")), B("_"), N("_"), N("_"), B("_"),
    ]),
    ("FGsj", "FearGui::FGStandardComboBox", COMBO, &[]),
    ("FGxx", "FearGui::FGBuddyComboBox", COMBO, &[]),
    ("FGfc", "FearGui::FGFilterComboBox", COMBO, &[]),
    ("FGmc", "FearGui::FGMissionComboBox", COMBO, &[]),
    ("FGpc", "FearGui::FGPlayerComboBox", COMBO, &[]),
    ("FGqc", "FearGui::FGControlsComboBox", COMBO, &[]),
    ("FGsx", "FearGui::FGServerFilterComboBox", COMBO, &[]),
    ("SGAc", "SimGui::ArrayCtrl", ACTIVE, &[]),
    ("FGcI", "FearGui::CommandItemCtrl", ACTIVE, &[]),
    ("FGcT", "FearGui::CommandTeamCtrl", ACTIVE, &[]),
    ("FGtI", "FearGui::CommandTurretCtrl", ACTIVE, &[]),
    ("FGbs", "FearGui::FGHBuySell", ACTIVE, &[]),
    ("FGcl", "FearGui::ColumnListCtrl", ACTIVE, &[]),
    ("FGco", "FearGui::FGHCommandObjectivePage", ACTIVE, &[]),
    ("FGfb", "FearGui::FGFilterCBListCtrl", ACTIVE, &[]),
    ("FGfl", "FearGui::FilterListCtrl", ACTIVE, &[]),
    ("FGft", "FearGui::FilterCtrl", ACTIVE, &[]),
    ("FGfv", "FearGui::FilterVarCtrl", ACTIVE, &[]),
    ("FGhl", "FearGui::HudListCtrl", ACTIVE, &[]),
    ("FGih", "FearGui::FGIRCChannelCtrl", ACTIVE, &[]),
    ("FGil", "FearGui::InventoryListCtrl", ACTIVE, &[]),
    ("FGin", "FearGui::FGIRCNicknames", ACTIVE, &[]),
    ("FGiv", "FearGui::FGHInventory", ACTIVE, &[]),
    ("FGix", "FearGui::FGIRCView", ACTIVE, &[]),
    ("Ficl", "FearGui::FGIRCChannelList", ACTIVE, &[]),
    ("FGml", "FearGui::MissionListCtrl", ACTIVE, &[]),
    ("FGms", "FearGui::MasterServerList", ACTIVE, &[]),
    ("FGmz", "FearGui::FGMenuCtrl", ACTIVE, &[]),
    ("FGpl", "FearGui::PlayerListCtrl", ACTIVE, &[]),
    ("FGql", "FearGui::ControlsListCtrl", ACTIVE, &[]),
    ("FGrc", "FearGui::FGRecordingListCtrl", ACTIVE, &[]),
    ("FGsL", "FearGui::ServerListCtrl", ACTIVE, &[]),
    ("FGsc", "FearGui::ScoreListCtrl", ACTIVE, &[]),
    ("FGsi", "FearGui::ServerInfoCtrl", ACTIVE, &[]),
    ("FGsy", "FearGui::StandardListCtrl", ACTIVE, &[]),
    ("FgId", "FearGuiInventory", ACTIVE, &[]),
    ("FgPd", "FearGuiPurchase", ACTIVE, &[]),
    ("MeOL", "MEObjectList", ACTIVE, &[]),
    ("FGbc", "FearGui::FGBitmapCtrl", "SGbm", &[]),
    ("FearGuiFormattedText", "FearGuiFormattedText", ACTIVE, &[]),
    ("FearGui::MenuDisplayCtrl", "FearGui::MenuDisplayCtrl", ACTIVE, &[]),
    ("FearGui::ClockHud", "FearGui::ClockHud", GAUGE, &[]),
    ("FearGui::CompassHud", "FearGui::CompassHud", GAUGE, &[]),
    ("FearGui::CurrentWeaponHud", "FearGui::CurrentWeaponHud", GAUGE, &[]),
    ("FearGui::FGHSensorPing", "FearGui::FGHSensorPing", GAUGE, &[]),
    ("FearGui::HealthHud", "FearGui::HealthHud", GAUGE, &[]),
    ("FearGui::JetPackHud", "FearGui::JetPackHud", GAUGE, &[]),
];
/// Written after the controls inside, unlike everything else.
const LAST: (&str, &str) = ("FGbc", "opacity");

/// Some files have parts of an older and longer one behind the screen.
pub fn read(bytes: &[u8]) -> io::Result<Stored> {
    let screen = Reader { bytes }.object(0)?;
    screen.ok_or_else(|| invalid("a screen of an unknown class"))
}

struct Reader<'a> {
    bytes: &'a [u8],
}
impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> io::Result<&'a [u8]> {
        let parts = self.bytes.split_at_checked(count);
        let (taken, rest) = parts.ok_or_else(|| invalid("a screen that ends too early"))?;
        self.bytes = rest;
        Ok(taken)
    }
    fn byte(&mut self) -> io::Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn number(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(*self.take(4)?.first_chunk().unwrap()))
    }
    /// A text after its length.
    fn text(&mut self) -> io::Result<String> {
        let length = self.byte()?;
        Ok(from_bytes(until_zero(self.take(length.into())?)))
    }
    /// Nothing if the last version of the game no longer knew the class.
    fn object(&mut self, depth: usize) -> io::Result<Option<Stored>> {
        let tag = self.take(4)?;
        // The highest bit asks for alignment, which nothing here needs.
        let size = (self.number()? & !(1 << 31)) as usize;
        let mut own = Self {
            bytes: self.take(size)?,
        };
        if depth > 0 && size % 2 == 1 {
            self.byte()?;
        }
        let tag = match tag {
            b"PERS" => {
                let length = own.take(2)?;
                let length = usize::from(u16::from_le_bytes([length[0], length[1]]));
                &own.take(length.next_multiple_of(2))?[..length]
            }
            _ => tag,
        };
        let class = |tag: &[u8]| CLASSES.iter().find(|class| class.0.as_bytes() == tag);
        let name = match class(tag) {
            Some(class) => class.1,
            None if tag == CONTROL.as_bytes() => "SimGui::Control",
            None => return Ok(None),
        };
        let version = own.number()?;
        let mut stored = Stored {
            class: name,
            name: String::new(),
            fields: BTreeMap::new(),
            members: Vec::new(),
        };
        let mut next = tag;
        while let Some((_, _, parent, forms)) = class(next) {
            // Some keep a version of their own beside the usual one.
            for form in *forms {
                let version = match stored.fields.get("version") {
                    Some(Field::Number(own)) => *own,
                    _ => version,
                };
                own.field(form, version, &mut stored.fields)?;
            }
            next = parent.as_bytes();
        }
        own.control(&mut stored.fields)?;
        let count = own.number()?;
        if depth > DEEPEST {
            return Err(invalid("controls inside of controls without end"));
        }
        for _ in 0..count {
            stored.members.extend(own.object(depth + 1)?);
        }
        let is_whole = stored.members.len() == count as usize;
        for member in &mut stored.members {
            member.name = own.text()?;
        }
        if tag == LAST.0.as_bytes() {
            let opacity = Field::Number(own.number()?);
            stored.fields.insert(LAST.1, opacity);
        }
        match own.bytes {
            _ if !is_whole => Ok(Some(stored)),
            [] => Ok(Some(stored)),
            rest => Err(invalid(&format!("{name}: {} bytes too many", rest.len()))),
        }
    }
    fn field(
        &mut self,
        form: &Form,
        version: u32,
        fields: &mut BTreeMap<&'static str, Field>,
    ) -> io::Result<()> {
        let (name, field) = match form {
            N(name) => (*name, Field::Number(self.number()?)),
            B(name) => (*name, Field::Number(self.byte()?.into())),
            Z(name) => (
                *name,
                Field::Text(from_bytes(until_zero(self.take(PLACE)?))),
            ),
            S(name) => (*name, Field::Text(self.text()?)),
            From(first, form) if version >= *first => return self.field(form, version, fields),
            Before(first, form) if version < *first => return self.field(form, version, fields),
            From(..) | Before(..) => return Ok(()),
            // Without the mark, the byte belongs to what follows.
            Border(name) => match self.bytes.first() {
                Some(255) => {
                    self.byte()?;
                    (*name, Field::Text(self.text()?))
                }
                _ => return Ok(()),
            },
        };
        if name != "_" {
            fields.insert(name, field);
        }
        Ok(())
    }
    /// What every control has.
    fn control(&mut self, fields: &mut BTreeMap<&'static str, Field>) -> io::Result<()> {
        let version = self.byte()?;
        let looks: &[&str] = match version {
            0 => &[],
            1 => &["opaque", "fill", "border", "borderColor"],
            _ => &[
                "opaque",
                "fill",
                "fillSelected",
                "fillInactive",
                "border",
                "borderColor",
                "borderSelected",
                "borderInactive",
            ],
        };
        let skipped = if version == 0 { 4 + 4 + 1 + 1 } else { 4 };
        self.take(skipped)?;
        for look in looks {
            self.field(&B(look), 0, fields)?;
        }
        self.field(&S("command"), 0, fields)?;
        if version >= 3 {
            self.field(&S("altCommand"), 0, fields)?;
        }
        for name in [
            "x",
            "y",
            "width",
            "height",
            "flags",
            "tag",
            "acrossRule",
            "downRule",
        ] {
            self.field(&N(name), 0, fields)?;
        }
        if version >= 4 {
            self.field(&N("helpTag"), 0, fields)?;
        }
        self.field(&Z("variable"), 0, fields)
    }
}
fn until_zero(bytes: &[u8]) -> &[u8] {
    bytes.split(|byte| *byte == 0).next().unwrap_or_default()
}
