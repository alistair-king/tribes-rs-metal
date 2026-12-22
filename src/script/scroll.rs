//! Vertical ShellScrollCtrl geometry shared by the message and results panes.
use super::ctf::hud::panel::decode_rgba;
use crate::{settings::equipment::gui_fields, Inventory};

pub(super) const WIDTH: usize = 16;
#[derive(Clone, Copy, Default)]
pub(super) struct Bar {
    pub x: usize,
    pub y: usize,
    pub height: usize,
    pub visible: usize,
    pub total: usize,
    pub first: usize,
    grab: Option<usize>,
}
impl Bar {
    pub fn update(
        &mut self,
        [x, y, height]: [usize; 3],
        visible: usize,
        total: usize,
        first: usize,
    ) {
        self.x = x;
        self.y = y;
        self.height = height;
        self.visible = visible;
        self.total = total;
        self.first = first.min(self.max());
    }
    fn max(self) -> usize {
        self.total.saturating_sub(self.visible)
    }
    fn thumb(self) -> (usize, usize, usize) {
        let track = self.height - 2 * WIDTH;
        let size = (track * self.visible / self.total.max(1)).clamp(WIDTH, track);
        let travel = track - size;
        let top = self.y + WIDTH + (self.first * travel + self.max() / 2) / self.max().max(1);
        (top, size, travel)
    }
    pub fn pointer(&mut self, [x, y]: [usize; 2], drag: bool) -> Option<usize> {
        if !drag {
            self.grab = None;
        }
        if self.max() == 0 || self.height < 3 * WIDTH {
            return None;
        }
        let (top, size, travel) = self.thumb();
        if drag {
            let delta = y.saturating_sub(self.y + WIDTH + self.grab?).min(travel);
            return Some((delta * self.max() + travel / 2) / travel.max(1));
        }
        if !(self.x..self.x + WIDTH).contains(&x) || !(self.y..self.y + self.height).contains(&y) {
            return None;
        }
        if y < self.y + WIDTH {
            Some(self.first.saturating_sub(1))
        } else if y >= self.y + self.height - WIDTH {
            Some((self.first + 1).min(self.max()))
        } else if y < top {
            Some(self.first.saturating_sub(self.visible))
        } else if y >= top + size {
            Some((self.first + self.visible).min(self.max()))
        } else {
            self.grab = Some(y - top);
            None
        }
    }
}
pub(super) struct Skin {
    always: bool,
    buttons: Vec<u8>,
    track: Vec<u8>,
    thumb: Vec<u8>,
}
impl Skin {
    pub fn read(
        inv: &Inventory,
        gui: &[&str],
        styles: &[&str],
        name: &str,
    ) -> Result<Self, String> {
        let ctrl = gui_fields(gui, "ShellScrollCtrl", name)?;
        let profile = gui_fields(styles, "GuiControlProfile", ctrl("profile")?)?;
        let base = profile("bitmapBase")?;
        let read = |name: &str, w, h| -> Result<Vec<u8>, String> {
            let key = format!("textures/{base}_vert{name}.png");
            let data = inv
                .resources
                .get(&key)
                .ok_or_else(|| format!("missing {key}"))?;
            let mut out = vec![0; 4 * w * h];
            if unsafe { decode_rgba(data.as_ptr(), data.len(), out.as_mut_ptr(), w, h, 4 * w) } != 1
            {
                return Err(format!("invalid {key}"));
            }
            Ok(out)
        };
        let always = match ctrl("vScrollBar")? {
            "alwaysOn" => true,
            "dynamic" => false,
            _ => return Err("unsupported vertical scroll policy".into()),
        };
        Ok(Self {
            always,
            buttons: read("buttons", 104, 54)?,
            track: read("field", 36, 21)?,
            thumb: read("bar", 104, 25)?,
        })
    }
    pub fn width(&self, bar: Bar) -> usize {
        if self.always || bar.max() > 0 {
            WIDTH
        } else {
            0
        }
    }
    pub fn draw(&self, bar: Bar, pixels: &mut [u8], stride: usize, [left, top]: [usize; 2]) {
        if self.width(bar) == 0 || bar.height < WIDTH * 3 {
            return;
        }
        let (start, size, _) = bar.thumb();
        let active = bar.max() > 0;
        // Skip the magenta separator lines and the glow margins. The last
        // button column is disabled. The middle four rows of the thumb tile.
        for row in 0..bar.height {
            let y = bar.y + row;
            let (src, index) = if row < WIDTH || row >= bar.height - WIDTH {
                let v = if row < WIDTH {
                    6 + row
                } else {
                    33 + row + WIDTH - bar.height
                };
                (&self.buttons, 104 * v + 5 + if active { 0 } else { 78 })
            } else if active && (start..start + size).contains(&y) {
                let i = y - start;
                let v = if i < 4 {
                    6 + i
                } else if size - i <= 4 {
                    20 - (size - i)
                } else {
                    11 + i % 4
                };
                (&self.thumb, 104 * v + 5)
            } else {
                let v = if row < WIDTH + 6 {
                    1 + row - WIDTH
                } else if row + WIDTH + 6 >= bar.height {
                    21 - (bar.height - WIDTH - row)
                } else {
                    8 + row % 6
                };
                (&self.track, 36 * v + 1 + if active { 0 } else { 18 })
            };
            let dst = 4 * ((y - top) * stride + bar.x - left);
            pixels[dst..dst + 4 * WIDTH].copy_from_slice(&src[4 * index..4 * (index + WIDTH)]);
        }
    }
}
#[test]
fn vertical_scroll() {
    let mut bar = Bar::default();
    bar.update([10, 20, 132], 10, 100, 0);
    assert_eq!(bar.pointer([10, 20], false), Some(0));
    assert_eq!(bar.pointer([10, 151], false), Some(1));
    assert_eq!(bar.pointer([11, 60], false), Some(10));
    assert_eq!(bar.pointer([11, 38], false), None);
    assert_eq!(bar.pointer([0, 80], true), Some(45));
    assert_eq!(bar.pointer([0, 180], true), Some(90));
    assert_eq!(bar.pointer([0, 0], true), Some(0));
    assert_eq!(bar.pointer([0, 80], false), None);
    assert_eq!(bar.pointer([0, 80], true), None);
    bar.update([10, 20, 132], 10, 4, 0);
    assert_eq!(bar.pointer([11, 151], false), None);
}
