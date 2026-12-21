//! Centred PlayGui controls. HudCrosshair autoResize uses the bitmap dimensions.
use super::*;
use std::collections::BTreeMap;

struct Image {
    rect: Rect,
    rgba: Vec<u8>,
}
impl Image {
    fn read(inv: &crate::Inventory, path: &str, [w, h]: [usize; 2]) -> Result<Self, String> {
        let data = inv.asset(path).map_err(|e| e.to_string())?;
        if data.len() < 24 || !data.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(format!("invalid crosshair {path}"));
        }
        let width = u32::from_be_bytes(data[16..20].try_into().unwrap()) as usize;
        let height = u32::from_be_bytes(data[20..24].try_into().unwrap()) as usize;
        if width == 0 || height == 0 || width > w || height > h {
            return Err(format!("invalid crosshair extent {path}: {width}x{height}"));
        }
        let mut rgba = vec![0; 4 * width * height];
        // The dimensions above bound the decoder's tightly packed output.
        if unsafe {
            decode_rgba(
                data.as_ptr(),
                data.len(),
                rgba.as_mut_ptr(),
                width,
                height,
                width * 4,
            )
        } != 1
        {
            return Err(format!("invalid reticle {path}"));
        }
        Ok(Self {
            rect: [(w - width) / 2, (h - height) / 2, width, height],
            rgba,
        })
    }
}
pub(crate) struct Aim {
    pub frame_visible: bool,
    pub rect: [u32; 4],
    pixels: Vec<u8>,
    icons: BTreeMap<u32, Image>,
    ring: Image,
    opacity: [f32; 2],
    font: Typeface,
    color: [u8; 3],
    ammo: Rect,
    last: Option<(u32, bool, String)>,
}
impl Aim {
    pub fn read(inv: &crate::Inventory) -> Result<Self, String> {
        let gui = String::from_utf8_lossy(inv.asset("gui/playgui.gui").map_err(|e| e.to_string())?);
        let tokens = crate::script::lex(&gui)?;
        let parent = gui_fields(&tokens, "GuiControl", "retCenterHud")?;
        let size @ [w, h] = pair(parent("extent")?)?;
        if !(1..=256).contains(&w)
            || !(1..=256).contains(&h)
            || parent("horizSizing")? != "center"
            || parent("vertSizing")? != "center"
        {
            return Err("unsupported reticle parent".into());
        }
        let cross = gui_fields(&tokens, "HudCrosshair", "reticleHud")?;
        let frame = gui_fields(&tokens, "HudCrosshair", "reticleFrameHud")?;
        for control in [&cross, &frame] {
            if control("autoCenter")? != "1" || control("autoResize")? != "1" {
                return Err("unsupported crosshair layout".into());
            }
        }
        let ring = Image::read(
            inv,
            &format!("textures/{}.png", frame("bitmap")?.to_lowercase()),
            size,
        )?;
        let mut icons = BTreeMap::new();
        for (id, path) in crate::PLAYER_PATHS[..crate::PLAYER_IMAGES]
            .iter()
            .enumerate()
        {
            if path.starts_with("textures/gui/ret_") || path.starts_with("textures/gui/hud_ret_") {
                icons.insert(id as u32, Image::read(inv, path, size)?);
            }
        }
        let ammo = gui_fields(&tokens, "GuiTextCtrl", "ammoHud")?;
        let profiles =
            String::from_utf8_lossy(inv.asset("gui/guiprofiles.cs").map_err(|e| e.to_string())?);
        let profiles = crate::script::lex(&profiles)?;
        let style = gui_fields(&profiles, "GuiControlProfile", ammo("profile")?)?;
        let pt = style("fontSize")?
            .parse::<u8>()
            .map_err(|_| "invalid ammo font size")?;
        let font = Typeface::read(
            &inv.resources,
            &format!("fonts/{}_{pt}.gft", style("fontType")?.to_lowercase()),
            pt,
        )?;
        Ok(Self {
            frame_visible: frame("visible")? == "1",
            rect: [0, 0, w as u32, h as u32],
            pixels: vec![0; 4 * w * h],
            icons,
            ring,
            opacity: [unit(cross("opacity")?)?, unit(frame("opacity")?)?],
            font,
            color: rgb(style("fontColor")?)?,
            ammo: within(ammo("position")?, ammo("extent")?, size)?,
            last: None,
        })
    }
    pub fn draw(&mut self, id: u32, frame: bool, text: &str) -> Option<&[u8]> {
        let image = self.icons.get(&id)?;
        if !self
            .last
            .as_ref()
            .is_some_and(|(i, f, t)| *i == id && *f == frame && t == text)
        {
            self.pixels.fill(0);
            let stride = self.rect[2] as usize;
            layer(
                &mut self.pixels,
                stride,
                image.rect,
                &image.rgba,
                [255; 3],
                self.opacity[0],
            );
            self.font
                .draw(&mut self.pixels, stride, self.ammo, text, self.color, 0);
            if frame {
                layer(
                    &mut self.pixels,
                    stride,
                    self.ring.rect,
                    &self.ring.rgba,
                    [255; 3],
                    self.opacity[1],
                );
            }
            self.last = Some((id, frame, text.to_owned()));
        }
        Some(&self.pixels)
    }
}
#[test]
#[ignore = "local installer"]
fn playgui_aim() {
    let inv = crate::Inventory::load(std::path::Path::new(crate::INSTALLER)).unwrap();
    let mut aim = Aim::read(&inv).unwrap();
    assert_eq!(aim.rect, [0, 0, 256, 256]);
    assert_eq!(aim.ammo, [75, 150, 80, 20]);
    let disc = aim.draw(0, false, "").unwrap().to_vec();
    assert!(disc.iter().any(|v| *v > 0));
    let ring = aim.draw(0, true, "").unwrap().to_vec();
    assert_ne!(disc, ring);
    let ammo = aim.draw(0, true, "12").unwrap();
    let mut changed = 0;
    for (i, (a, b)) in ammo
        .as_chunks::<4>()
        .0
        .iter()
        .zip(ring.as_chunks::<4>().0)
        .enumerate()
    {
        if a != b {
            changed += 1;
            assert!((75..155).contains(&(i % 256)) && (150..170).contains(&(i / 256)));
        }
    }
    assert!(changed > 0);
    assert_eq!(aim.draw(0, false, "").unwrap(), disc);
}
