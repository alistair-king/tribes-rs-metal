//! Single-page version 1 GFont counters. The final 256 entries map character
//! codes to glyph records, independently of their order in the atlas.
use crate::{
    script::{evaluate, lex, Value},
    Inventory,
};
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct CounterFont {
    pub baseline: u8,
    pub height: u8,
    pub fill: [u8; 4],
    pub colors: [[u8; 3]; 3],
    // x, y, width, height, signed origin x/y, advance
    pub digits: [[u8; 7]; 10],
}
#[derive(Debug)]
pub(crate) struct Font {
    pub metrics: CounterFont,
    pub png: Vec<u8>,
}
impl Font {
    pub fn read(inv: &Inventory, gui: &[&str]) -> Result<Self, String> {
        let profile = super::gui_fields(gui, "HudWeapons", "weaponsHud")?("profile")?;
        let source = inv
            .asset("gui/guiprofiles.cs")
            .map_err(|e| e.to_string())?
            .iter()
            .copied()
            .map(char::from)
            .collect::<String>();
        let tokens = lex(&source)?;
        let field = super::gui_fields(&tokens, "GuiControlProfile", profile)?;
        let family = field("fontType")?;
        let name = if family.starts_with('$') {
            let assignment = tokens
                .windows(4)
                .find(|w| w[0].eq_ignore_ascii_case(family) && w[1] == "=" && w[3] == ";")
                .ok_or("missing counter font variable")?;
            let Value::Text(text) = evaluate(&assignment[2..3], &Default::default()) else {
                return Err("unsupported font variable".into());
            };
            text
        } else {
            family.to_owned()
        };
        let size = field("fontSize")?
            .parse::<u8>()
            .map_err(|_| "bad counter font size")?;
        let path = format!("fonts/{}_{}.gft", name.to_ascii_lowercase(), size);
        let rgb = |s: &str| -> Result<[u8; 3], String> {
            s.split_whitespace()
                .map(str::parse::<u8>)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| "invalid font color")?
                .try_into()
                .map_err(|_| "invalid RGB font color".into())
        };
        let color = |key| rgb(field(key)?);
        let mut font = Self::parse(inv.asset(&path).map_err(|e| e.to_string())?, size)?;
        if field("justify")? != "center" {
            return Err("unsupported counter alignment".into());
        }
        let [r, g, b] = color("fillColor")?;
        font.metrics.fill = [r, g, b, if field("opaque")? == "true" { 255 } else { 0 }];
        let pack = super::gui_fields(gui, "GuiTextCtrl", "backpackText")?("profile")?;
        let pack = super::gui_fields(&tokens, "GuiControlProfile", pack)?;
        if !pack("fontType")?.eq_ignore_ascii_case(&name)
            || pack("fontSize")? != field("fontSize")?
            || pack("justify")? != "center"
        {
            return Err("unsupported pack counter font".into());
        }
        font.metrics.colors = [
            color("fontColor")?,
            color("fontColorHL")?,
            rgb(pack("fontColor")?)?,
        ];
        Ok(font)
    }
    fn parse(data: &[u8], size: u8) -> Result<Self, String> {
        let word = |i: usize| -> Result<u32, String> {
            Ok(u32::from_le_bytes(
                data.get(i..i + 4).ok_or("short font")?.try_into().unwrap(),
            ))
        };
        let count = word(12)? as usize;
        if word(0)? != 1
            || word(4)? != u32::from(size)
            || word(8)? > u32::from(size)
            || !(1..=256).contains(&count)
            || word(16 + count * 9)? != 1
        {
            return Err("unsupported counter font".into());
        }
        let start = 20 + count * 9;
        if data.len() < start + 512 + 33 {
            return Err("missing font bitmap or map".into());
        }
        let (png, map) = data[start..].split_at(data.len() - start - 512);
        if !png.starts_with(b"\x89PNG\r\n\x1a\n")
            || &png[12..16] != b"IHDR"
            || png[24..26] != [8, 0]
            || &png[png.len() - 8..png.len() - 4] != b"IEND"
        {
            return Err("expected grayscale font PNG".into());
        }
        let width = u32::from_be_bytes(png[16..20].try_into().unwrap());
        let height = u32::from_be_bytes(png[20..24].try_into().unwrap());
        if width > 256 || height > 256 {
            return Err("oversized font atlas".into());
        }
        let mut metrics = CounterFont {
            height: size,
            baseline: word(8)? as u8,
            ..Default::default()
        };
        for (code, digit) in (b'0'..=b'9').zip(&mut metrics.digits) {
            let i = usize::from(code) * 2;
            let index = u16::from_le_bytes([map[i], map[i + 1]]) as usize;
            if index >= count {
                return Err("missing counter glyph".into());
            }
            let pos = 16 + 9 * index;
            digit.copy_from_slice(&data[pos + 2..pos + 9]);
            let [x, y, w, h, _, _, advance] = digit.map(u32::from);
            if data[pos..pos + 2] != [0, 0]
                || w == 0
                || h == 0
                || advance == 0
                || x + w > width
                || y + h > height
            {
                return Err("bad font glyph".into());
            }
        }
        Ok(Self {
            metrics,
            png: png.to_vec(),
        })
    }
}

#[test]
fn counter_rejects_missing_pages_and_invalid_glyph_references() {
    let mut data = vec![0u8; 29 + 45 + 512];
    for (offset, value) in [(0, 1), (4, 12), (8, 9), (12, 1), (25, 1)] {
        data[offset] = value;
    }
    data[18..25].copy_from_slice(&[0, 0, 4, 7, 0, 7, 5]);
    let png = &mut data[29..74];
    png[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
    png[12..16].copy_from_slice(b"IHDR");
    png[19] = 4;
    png[23] = 7;
    png[24] = 8;
    png[37..41].copy_from_slice(b"IEND");
    // Header-only fixture. ImageIO is responsible for decoding the image data.
    assert!(Font::parse(&data, 12).is_ok());
    for end in 0..data.len() {
        assert!(Font::parse(&data[..end], 12).is_err())
    }
    for offset in [16, 18, 19, 74 + 2 * usize::from(b'9')] {
        let mut bad = data.clone();
        bad[offset] = 1;
        assert!(Font::parse(&bad, 12).is_err());
    }
}
