//! Execute the installed chat size callbacks against the actual GUI fields.
use super::*;
const MAIN: u32 = 1;
const OUTER: u32 = 2;
pub(super) const SCROLL: u32 = 3;
pub(super) const TEXT: u32 = 4;
pub(super) const VOTE: u32 = 5;
pub(super) const VOICE: u32 = 6;
pub(super) const CONTENT: u32 = 9;
pub(super) const PAGE: u32 = 7;
const FONT: u32 = 8;
pub(super) const OBJECTS: &[(&str, u32, &str)] = &[
    ("MainChatHud", MAIN, "MainChatHud GuiControl"),
    ("OuterChatHud", OUTER, "ShellFieldCtrl"),
    ("ChatScrollHud", SCROLL, "GuiScrollCtrl"),
    ("ChatHud", TEXT, "GuiMessageVectorCtrl"),
    ("mainVoteHud", VOTE, "HudHorzCtrl"),
    ("voiceCommHud", VOICE, "ShellFieldCtrl"),
    ("ChatPageDown", PAGE, "GuiBitmapCtrl"),
];
pub(super) fn init(
    inv: &crate::Inventory,
    gui: &[&str],
    font: u8,
    history: &mut History,
    fields: &mut Fields,
) -> Result<[Program; 3], String> {
    let files = &inv.resources;
    let source = String::from_utf8_lossy(&files["scripts/hud.cs"]);
    let mut defs = Definitions::default();
    defs.selected_callbacks(
        &source,
        &[
            "MainChatHud::onWake",
            "MainChatHud::setChatHudLength",
            "MainChatHud::nextChatHudLen",
        ],
    )?;
    defs.selected_callbacks(
        &String::from_utf8_lossy(&files["scripts/controldefaults.cs"]),
        &["resizeChatHud", "pageMessageHudUp", "pageMessageHudDown"],
    )?;
    defs.selected_callbacks(
        &String::from_utf8_lossy(&files["scripts/client.cs"]),
        &["pageUpMessageHud", "pageDownMessageHud"],
    )?;
    defs.table_assignments(&source, "sizes", |key| {
        matches!(key, "$outerChatLenY" | "$chatScrollLenY")
    })?;
    defs.table_assignments(
        &String::from_utf8_lossy(&files["gui/guiprofiles.cs"]),
        "fonts",
        |k| k.eq_ignore_ascii_case("$ShellFontSize"),
    )?;
    let play = String::from_utf8_lossy(&files["gui/playgui.gui"]);
    let play = crate::script::lex(&play)?;
    for &(name, id, class) in OBJECTS {
        let item = gui_fields(
            if id == VOICE { &play } else { gui },
            class.rsplit(' ').next().unwrap(),
            if id == PAGE { "chatPageDown" } else { name },
        )?;
        for key in ["position", "extent"] {
            fields.put(id, key, Text(item(key)?.into()));
        }
    }
    fields.put(TEXT, "profile", Object(FONT));
    fields.put(FONT, "fontSize", Num(font as f32));
    for entry in ["sizes", "fonts"] {
        Program::load(&defs, entry)?.run(history, fields, &[])?;
    }
    Program::objects(&defs, "MainChatHud::onWake", OBJECTS)?.run(
        history,
        fields,
        &[Object(MAIN)],
    )?;
    Ok([
        Program::objects(&defs, "resizeChatHud", OBJECTS)?,
        Program::objects(&defs, "pageMessageHudUp", OBJECTS)?,
        Program::objects(&defs, "pageMessageHudDown", OBJECTS)?,
    ])
}
pub(super) fn heights(fields: &Fields, offset: usize, line: usize) -> Result<[usize; 2], String> {
    let height = |id| -> Result<usize, String> {
        Ok(pair(
            &fields
                .get(id, "extent")
                .ok_or("missing HUD extent")?
                .text()?,
        )?[1])
    };
    let h = height(OUTER)?;
    let lines = height(SCROLL)?;
    if !(17..=256).contains(&h) || lines < line || lines > h.saturating_sub(offset) {
        return Err("invalid scripted chat heights".into());
    }
    Ok([h, lines])
}
