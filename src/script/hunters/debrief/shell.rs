//! Resolve GuiChunkedBitmapCtrl's variable using the installed client default
//! and the standalone startup switch. Do not run the launcher or networking.
use super::*;
const PREFERENCE: &str = "$pref::Shell::lastBackground";
fn select(files: &BTreeMap<String, Vec<u8>>, variable: &str) -> Result<String, String> {
    let mut defs = Definitions::default();
    defs.table_assignments(
        &String::from_utf8_lossy(&files["scripts/clientdefaults.cs"]),
        "shellDefaults",
        |key| key.eq_ignore_ascii_case(PREFERENCE),
    )?;
    let source = String::from_utf8_lossy(
        files
            .get("startup.cs")
            .ok_or("missing loose startup script")?,
    );
    let tokens = lex(&source)?;
    let start = tokens
        .windows(5)
        .position(|w| {
            w[0] == "switch"
                && w[1] == "("
                && w[2].eq_ignore_ascii_case(PREFERENCE)
                && w[3..] == [")", "{"]
        })
        .ok_or("missing shell selector")?;
    let end = start + 4 + crate::script::load::body_end(&tokens[start + 4..])?;
    let mut body = vec!["(", ")", "{"];
    body.extend_from_slice(&tokens[start..=end]);
    body.push("}");
    defs.register("selectBackground", &body);
    let mut host = Controls::default();
    let mut fields = Fields::default();
    for name in ["shellDefaults", "selectBackground"] {
        Program::load(&defs, name)?.run(&mut host, &mut fields, &[])?;
    }
    fields
        .global_value(variable)
        .ok_or("missing shell background")?
        .text()
}
pub(super) fn background(
    files: &BTreeMap<String, Vec<u8>>,
    control: &[&str],
) -> Result<Vec<u8>, String> {
    let bitmap = select(files, field(control, "variable")?)?;
    let path = format!("textures/{bitmap}").to_lowercase();
    let png = files.get(&path).ok_or_else(|| format!("missing {path}"))?;
    let mut buffer = vec![0; WIDTH * HEIGHT * 4];
    if unsafe {
        crate::script::ctf::hud::panel::decode_rgba(
            png.as_ptr(),
            png.len(),
            buffer.as_mut_ptr(),
            WIDTH,
            HEIGHT,
            WIDTH * 4,
        )
    } != 1
    {
        return Err("bad shell background".into());
    }
    Ok(buffer)
}
#[test]
#[ignore = "local installer"]
fn hunters_shell_background() -> Result<(), String> {
    let mut inv = Inventory::load(Path::new(crate::INSTALLER)).map_err(|e| e.to_string())?;
    let gui = String::from_utf8_lossy(&inv.resources["gui/debriefgui.gui"]);
    let styles = String::from_utf8_lossy(&inv.resources["gui/guiprofiles.cs"]);
    let tokens = lex(&gui)?;
    let ctrl = object_bodies(&tokens, "ShellPaneCtrl")?
        .into_iter()
        .next()
        .unwrap();
    let mut canvas = vec![0; WIDTH * HEIGHT * 4];
    pane(&inv.resources, &lex(&styles)?, ctrl, &mut canvas)?;
    let pixel = |x: usize, y: usize| &canvas.as_chunks::<4>().0[y * WIDTH + x];
    assert_eq!(pixel(28, 13), &[0; 4]);
    assert_ne!(pixel(320, 470), &[0; 4]);
    for row in 0..128 {
        assert_eq!(pixel(320, 13 + row), pixel(320, 455 - row));
    }
    for x in 0..16 {
        for y in 234..472 {
            assert_eq!(pixel(28 + x, y), pixel(611 - x, y));
        }
    }
    for (index, name) in [
        "Hammers",
        "BloodEagle",
        "DiamondSword",
        "Starwolf",
        "Harbingers",
        "Bioderm",
    ]
    .into_iter()
    .enumerate()
    {
        if index != 0 {
            inv.resources
                .get_mut("scripts/clientdefaults.cs")
                .unwrap()
                .extend_from_slice(format!("\n{PREFERENCE}={index};").as_bytes());
        }
        let bitmap = select(&inv.resources, "$ShellBackground")?;
        assert_eq!(bitmap, format!("gui/bg_{name}.png"));
        assert!(inv
            .resources
            .contains_key(&format!("textures/{}", bitmap.to_lowercase())));
    }
    Ok(())
}

unsafe extern "C" {
    pub(in crate::script) fn decode_shell(
        bytes: *const u8,
        size: usize,
        pixels: *mut u8,
        width: usize,
        height: usize,
        stride: usize,
    ) -> i32;
}

// ShellPaneCtrl::onRender, base executable 0x4e96eb..0x4e9b27.
// Return the title height for caption placement.
// The untitled pane reserves the sides and bottom for the frame, then
// mirrors the upper gradient vertically and the left end horizontally.
pub(in crate::script) fn pane(
    files: &BTreeMap<String, Vec<u8>>,
    styles: &[&str],
    ctrl: &[&str],
    pixels: &mut [u8],
) -> Result<usize, String> {
    let [x, y, w, h] = bounds(ctrl, [0; 4])?;
    let profile = crate::settings::equipment::gui_fields(
        styles,
        "GuiControlProfile",
        field(ctrl, "profile")?,
    )?;
    let prefix = profile("bitmapBase")?;
    let read = |suffix: &str| -> Result<Part<'_>, String> {
        let key = format!("textures/{prefix}_{suffix}.png").to_lowercase();
        let png = files.get(&key).ok_or_else(|| format!("missing {key}"))?;
        if png.len() < 24 || &png[12..16] != b"IHDR" {
            return Err("invalid pane texture".into());
        }
        let width = u32::from_be_bytes(png[16..20].try_into().unwrap()) as usize;
        let height = u32::from_be_bytes(png[20..24].try_into().unwrap()) as usize;
        if !(1..=WIDTH).contains(&width) || !(1..=HEIGHT).contains(&height) {
            return Err("invalid pane texture size".into());
        }
        Ok(Part { png, width, height })
    };
    let end = read("frame_end")?;
    let edge = read("frame_edge")?;
    let grade = read("fieldgrade")?;
    let fill = read("fieldfill")?;
    let iw = w.checked_sub(2 * end.width).ok_or("pane too narrow")?;
    let title_h = if field(ctrl, "noTitleBar").ok() == Some("0") {
        let tab = read("titletab")?;
        if tab.height < 4 || !tab.height.is_multiple_of(2) || iw < 2 * tab.width {
            return Err("invalid title atlas".into());
        }
        let height = tab.height / 2 - 1;
        if height + edge.height > h {
            return Err("title too tall".into());
        }
        let left = x + end.width;
        let mut data = vec![0; tab.width * tab.height * 4];
        if unsafe {
            decode_shell(
                tab.png.as_ptr(),
                tab.png.len(),
                data.as_mut_ptr(),
                tab.width,
                tab.height,
                tab.width * 4,
            )
        } != 1
        {
            return Err("bad title".into());
        }
        // The two strips start after their magenta separator rows.
        for j in 0..height {
            for i in 0..iw {
                let side = i.min(iw - 1 - i);
                let (u, v) = if side < tab.width {
                    (side, j + 1)
                } else {
                    (
                        (i - tab.width) * tab.width / (iw - 2 * tab.width),
                        j + height + 2,
                    )
                };
                let src = 4 * (v * tab.width + u);
                let dst = 4 * ((y + j) * WIDTH + left + i);
                over(&mut pixels[dst..dst + 4], &data[src..src + 4]);
            }
        }
        height
    } else {
        0
    };
    let y = y + title_h;
    let h = h - title_h;
    let ih = h.checked_sub(edge.height).ok_or("pane too short")?;
    let left = x + end.width;
    let upper = grade.height.min(ih / 2);
    let lower = grade.height.min(ih - upper);
    grade.draw(pixels, [left, y, iw, upper], false, false)?;
    fill.draw(
        pixels,
        [left, y + upper, iw, ih - upper - lower],
        false,
        false,
    )?;
    grade.draw(pixels, [left, y + ih - lower, iw, lower], false, true)?;
    edge.draw(pixels, [left, y + ih, iw, edge.height], false, false)?;
    let length = h.min(end.height);
    end.draw(pixels, [x, y + h - length, end.width, length], false, false)?;
    end.draw(
        pixels,
        [left + iw, y + h - length, end.width, length],
        true,
        false,
    )?;
    Ok(title_h)
}

struct Part<'a> {
    png: &'a [u8],
    width: usize,
    height: usize,
}
impl Part<'_> {
    fn draw(
        &self,
        pixels: &mut [u8],
        [x, y, w, h]: Rect,
        flip_x: bool,
        flip_y: bool,
    ) -> Result<(), String> {
        if w == 0 || h == 0 {
            return Ok(());
        }
        let mut data = vec![0; w * h * 4];
        if unsafe {
            decode_shell(
                self.png.as_ptr(),
                self.png.len(),
                data.as_mut_ptr(),
                w,
                h,
                w * 4,
            )
        } != 1
        {
            return Err("invalid pane image".into());
        }
        for row in 0..h {
            let v = if flip_y { h - 1 - row } else { row };
            for col in 0..w {
                let u = if flip_x { w - 1 - col } else { col };
                let src = 4 * (v * w + u);
                let dst = 4 * ((y + row) * WIDTH + x + col);
                over(&mut pixels[dst..dst + 4], &data[src..src + 4]);
            }
        }
        Ok(())
    }
}
