//! PlayGui status controls in top-left GUI coordinates. Compose premultiplied
//! RGBA in logical pixels for both the native overlay and installer tests.
use super::ctf::hud::panel::{decode_rgba, pair, Typeface};
use crate::settings::equipment::gui_fields;
pub(crate) mod aim;
pub(crate) mod chat;
mod sensor;
type Rect = [usize; 4];
struct Bar {
    rect: Rect,
    color: [f32; 4],
    pulse: u32,
    span: usize,
}
impl Bar {
    // The native bar draw truncates the scaled subregion before clipping.
    fn width(&self, value: f32) -> usize {
        match (value.clamp(0., 1.) * self.span as f32) as usize {
            1 => 2,
            n => n,
        }
    }
    fn tint(&self, index: usize, value: f32, heat_warning: f32, ms: u32) -> [f32; 4] {
        let [r, g, b, a] = self.color;
        // HudDamage::getColor uses the remaining fraction. HudEnergy
        // leaves the pulse flag clear. HudHeat uses its own warning field.
        let [r, g, b] = match index {
            0 if value <= 0.25 => [1., 0., 0.],
            0 if value < 0.6 => [1., 178. / 255., 0.],
            _ => [r, g, b],
        };
        let opacity = (a * 255.) as u8;
        let alpha = if (index == 0 && value <= 0.25) || (index == 2 && value > heat_warning) {
            // The stock x86 draw negates the truncated product as a byte.
            ((opacity as f32 * sensor::pulse(ms, self.pulse)) as u8).wrapping_neg()
        } else {
            opacity
        };
        [r, g, b, alpha as f32 / 255.]
    }
}
pub(crate) struct Cluster {
    pub rect: [u32; 4],
    base: Vec<u8>,
    pixels: Vec<u8>,
    sensor: Rect,
    ping: Vec<u8>,
    backdrop: Vec<u8>,
    signal: sensor::Sensor,
    ping_rate: Option<u32>,
    bars: [Bar; 3],
    heat_warning: f32,
    compass: Rect,
    strokes: Vec<[[f32; 2]; 2]>,
    text: [u8; 3],
}
// The stock control rotates whole paths, including the lettering.
fn compass_paths(bytes: &[u8]) -> Option<Vec<[[f32; 2]; 2]>> {
    let (words, []) = bytes.as_chunks::<4>() else {
        return None;
    };
    let mut words = words.iter().copied().map(f32::from_le_bytes);
    let mut segments = Vec::new();
    loop {
        let n = words.next()?;
        if n == -1. {
            return (!segments.is_empty() && words.next().is_none()).then_some(segments);
        }
        if !(2.0..=12.0).contains(&n) || n.fract() != 0. {
            return None;
        }
        let mut previous = None;
        for _ in 0..n as usize {
            let point = [words.next()?, words.next()?];
            if !point.iter().all(|v| v.abs() <= 40.) {
                return None;
            }
            if let Some(start) = previous.replace(point) {
                segments.push([start, point]);
            }
        }
    }
}
fn unit(value: &str) -> Result<f32, String> {
    value
        .parse()
        .ok()
        .filter(|n| (0. ..=1.).contains(n))
        .ok_or_else(|| format!("bad HUD fraction {value}"))
}
fn period(value: &str) -> Result<u32, String> {
    value
        .parse()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| format!("bad HUD pulse {value}"))
}
fn rgb(s: &str) -> Result<[u8; 3], String> {
    let values = s
        .split_whitespace()
        .take(3)
        .map(str::parse::<u8>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "bad HUD color")?;
    values
        .try_into()
        .map_err(|_| "missing HUD color channels".into())
}
fn within(pos: &str, extent: &str, limits: [usize; 2]) -> Result<Rect, String> {
    let [x, y] = pair(pos)?;
    let [w, h] = pair(extent)?;
    if w == 0 || h == 0 || x.saturating_add(w) > limits[0] || y.saturating_add(h) > limits[1] {
        return Err("HUD control outside parent".into());
    }
    Ok([x, y, w, h])
}
fn blend(dst: &mut [u8], source: [f32; 4]) {
    let inv = 1. - source[3];
    for i in 0..4 {
        dst[i] = (source[i] * 255. + dst[i] as f32 * inv).round() as u8;
    }
}
fn layer(
    out: &mut [u8],
    stride: usize,
    [x, y, w, h]: Rect,
    rgba: &[u8],
    tint: [u8; 3],
    opacity: f32,
) {
    for row in 0..h {
        for col in 0..w {
            let p = 4 * (row * w + col);
            let i = 4 * ((y + row) * stride + x + col);
            let color = std::array::from_fn(|k| {
                rgba[p + k] as f32 / 255. * opacity * if k < 3 { tint[k] as f32 / 255. } else { 1. }
            });
            blend(&mut out[i..i + 4], color);
        }
    }
}
impl Cluster {
    pub fn read(inv: &crate::Inventory) -> Result<Self, String> {
        let source = |path| {
            inv.asset(path)
                .map(String::from_utf8_lossy)
                .map_err(|e| e.to_string())
        };
        let gui = source("gui/playgui.gui")?;
        let tokens = super::lex(&gui)?;
        let root = gui_fields(&tokens, "GameTSCtrl", "PlayGui")?;
        let screen = pair(root("extent")?)?;
        let cluster = gui_fields(&tokens, "HudBitmapCtrl", "hudClusterBack")?;
        let [x, y, w, h] = within(cluster("position")?, cluster("extent")?, screen)?;
        if w > 1024
            || h > 256
            || cluster("horizSizing")? != "left"
            || cluster("vertSizing")? != "bottom"
        {
            return Err("unsupported cluster layout".into());
        }
        fn bounds<'a>(
            control: &impl Fn(&str) -> Result<&'a str, String>,
            size: [usize; 2],
        ) -> Result<Rect, String> {
            within(control("position")?, control("extent")?, size)
        }
        let image = |name: &str, [_, _, width, height]: Rect| -> Result<Vec<u8>, String> {
            let path = format!("textures/{}.png", name.to_lowercase());
            let png = inv.asset(&path).map_err(|e| format!("{path} {e}"))?;
            let mut pixels = vec![0; 4 * width * height];
            if unsafe {
                decode_rgba(
                    png.as_ptr(),
                    png.len(),
                    pixels.as_mut_ptr(),
                    width,
                    height,
                    width * 4,
                )
            } != 1
            {
                return Err(format!("invalid HUD bitmap {path}"));
            }
            Ok(pixels)
        };
        let mut base = vec![0; 4 * w * h];
        let bg = [0, 0, w, h];
        layer(
            &mut base,
            w,
            bg,
            &image(cluster("bitmap")?, bg)?,
            [255; 3],
            unit(cluster("opacity")?)?,
        );
        let back = gui_fields(&tokens, "HudBitmapCtrl", "hudCompassBack")?;
        let dial = bounds(&back, [w, h])?;
        layer(
            &mut base,
            w,
            dial,
            &image(back("bitmap")?, dial)?,
            [255; 3],
            unit(back("opacity")?)?,
        );
        let sensor_bg = gui_fields(&tokens, "HudPulsingBitmap", "sensorHudBack")?;
        let region = bounds(&sensor_bg, [w, h])?;
        let mut backdrop = base.clone();
        layer(
            &mut backdrop,
            w,
            region,
            &image(sensor_bg("bitmap")?, region)?,
            rgb(sensor_bg("color")?)?,
            unit(sensor_bg("opacity")?)?,
        );
        let sensor = gui_fields(&tokens, "HudPulsingBitmap", "sensorHud")?;
        let ping_rect = bounds(&sensor, [w, h])?;
        let mut ping = image(sensor("bitmap")?, ping_rect)?;
        let opacity = unit(sensor("opacity")?)?;
        for byte in &mut ping {
            *byte = (*byte as f32 * opacity).round() as u8;
        }
        let bar = |class, name| -> Result<Bar, String> {
            let field = gui_fields(&tokens, class, name)?;
            let rect = bounds(&field, [w, h])?;
            let mut color =
                crate::interior::vector::<4>(field("fillColor")?).map_err(|e| e.to_string())?;
            color[3] = unit(field("opacity")?)?;
            Ok(Bar {
                rect,
                color,
                pulse: period(field("pulseRate")?)?,
                span: field("subRegion")?
                    .split_whitespace()
                    .nth(2)
                    .and_then(|v| v.parse().ok())
                    .filter(|w| *w > 0 && *w <= 1024)
                    .ok_or("invalid bar subregion")?,
            })
        };
        let heat = gui_fields(&tokens, "HudHeat", "HeatHud")?;
        let compass = gui_fields(&tokens, "GuiControl", "compassHud")?;
        let [dx, dy, dw, dh] = bounds(&compass, [w, h])?;
        let dial = gui_fields(&tokens, "HudCompass", "compass")?;
        let [cx, cy, cw, ch] = bounds(&dial, [dw, dh])?;
        let compass = [dx + cx, dy + cy, cw, ch];
        let strokes = compass_paths(&inv.compass_strokes).ok_or("invalid HudCompass paths")?;
        Ok(Self {
            rect: [screen[0] - x - w, y, w, h].map(|n| n as u32),
            pixels: base.clone(),
            base,
            sensor: ping_rect,
            ping,
            backdrop,
            signal: sensor::Sensor::read(&source("scripts/hud.cs")?, &tokens)?,
            ping_rate: (sensor("pulse")? == "1")
                .then(|| period(sensor("pulseRate")?))
                .transpose()?,
            bars: [
                bar("HudDamage", "damageHud")?,
                bar("HudEnergy", "energyHud")?,
                bar("HudHeat", "HeatHud")?,
            ],
            heat_warning: unit(heat("heatWarning")?)?,
            compass,
            strokes,
            text: rgb(dial("textColor")?)?,
        })
    }
}
impl Cluster {
    pub fn draw(&mut self, values: [f32; 3], yaw: f32, ms: u32, ping: bool, jam: bool) -> &[u8] {
        let stride = self.rect[2] as usize;
        if let Err(error) = self.signal.update([ping, jam]) {
            eprintln!("sensor HUD update failed {error}");
        }
        let (back, tint) = self.signal.layers();
        self.pixels
            .copy_from_slice(if back { &self.backdrop } else { &self.base });
        if let Some(color) = tint {
            layer(
                &mut self.pixels,
                stride,
                self.sensor,
                &self.ping,
                color,
                self.ping_rate.map_or(1., |rate| sensor::pulse(ms, rate)),
            );
        }
        for (i, (bar, value)) in self.bars.iter().zip(values).enumerate() {
            let [x, y, w, h] = bar.rect;
            let [r, g, b, a] = bar.tint(i, value, self.heat_warning, ms);
            let length = bar.width(value).min(w);
            for row in y..y + h {
                for col in x..x + length {
                    let start = (row * stride + col) * 4;
                    blend(&mut self.pixels[start..start + 4], [r * a, g * a, b * a, a]);
                }
            }
        }
        let [x, y, w, h] = self.compass;
        let (s, c) = yaw.sin_cos();
        let rotate = |[u, v]: [f32; 2]| {
            [
                (w as f32 * 0.5 + c * u + s * v) as i32,
                (h as f32 * 0.5 + c * v - s * u) as i32,
            ]
        };
        let [r, g, b] = self.text;
        for segment in &self.strokes {
            let [[ax, ay], [bx, by]] = segment.map(rotate);
            let steps = (bx - ax).abs().max((by - ay).abs()).max(1);
            for i in 0..=steps {
                let t = i as f32 / steps as f32;
                let col = (ax as f32 + (bx - ax) as f32 * t).round() as usize;
                let row = (ay as f32 + (by - ay) as f32 * t).round() as usize;
                if col < w && row < h {
                    let offset = ((y + row) * stride + x + col) * 4;
                    self.pixels[offset..offset + 4].copy_from_slice(&[r, g, b, 255]);
                }
            }
        }
        &self.pixels
    }
}
#[test]
fn compass_requires_complete_bounded_paths() {
    let mut bytes: Vec<_> = [2., 0., 1., 3., 2., -1.]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    assert_eq!(compass_paths(&bytes), Some(vec![[[0., 1.], [3., 2.]]]));
    for end in 0..bytes.len() {
        assert!(compass_paths(&bytes[..end]).is_none());
    }
    bytes[8..12].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(compass_paths(&bytes).is_none());
}

#[test]
#[ignore = "local installer"]
fn playgui_cluster() {
    let inv = crate::Inventory::load(std::path::Path::new(crate::INSTALLER)).unwrap();
    let mut panel = Cluster::read(&inv).unwrap();
    assert_eq!(panel.strokes.len(), 26);
    let [x, y, 81, 77] = panel.compass else {
        panic!("unexpected dial")
    };
    assert_eq!(panel.rect, [8, 8, 188, 81]);
    let clock = super::ctf::hud::panel::Clock::read(&inv.resources).unwrap();
    for [width, height] in [[640, 480], [1440, 900]] {
        let origin = |[right, top, w, h]: [u32; 4]| (width - right - w, height - top - h);
        let (x, y) = origin(panel.rect);
        let (cx, cy) = origin(clock.rect);
        assert_eq!((cx - x, cy - y), (115, 28));
    }
    let full = panel.draw([1., 1., 0.], 0., 0, false, false).to_vec();
    assert_eq!(full.len(), 188 * 81 * 4);
    let sample = |x: usize, y: usize| 4 * (y * 188 + x);
    let green = |u, v| sample(x + u, y + v)..sample(x + u, y + v) + 4;
    for (u, v) in [(38, 4), (42, 10), (69, 10), (12, 66)] {
        assert_eq!(full[green(u, v)], [0, 255, 0, 255]);
    }
    let east = panel.draw([1., 1., 0.], std::f32::consts::FRAC_PI_2, 0, false, false);
    assert_eq!(east[green(6, 40)], [0, 255, 0, 255]);
    assert_ne!(east[green(39, 6)], [0, 255, 0, 255]);
    assert!(full[sample(50, 8) + 1] > full[sample(50, 8)]);
    assert!(full[sample(50, 25) + 2] > full[sample(50, 25)]);
    let hot = panel.draw([0.5, 0.25, 1.], 0., 125, false, false);
    for point in [sample(90, 8), sample(90, 25), sample(90, 31)] {
        assert_ne!(full[point..point + 4], hot[point..point + 4]);
    }
    assert_ne!(full, panel.draw([1., 1., 0.], 1., 0, false, false));
    let ping = panel.draw([1., 1., 0.], 0., 500, true, false).to_vec();
    assert_ne!(full, ping);
    assert_ne!(ping, panel.draw([1., 1., 0.], 0., 500, true, true));
    assert_eq!(panel.signal.layers(), (false, Some([253, 255, 2])));
    assert_ne!(full, panel.draw([1., 1., 0.], 0., 0, true, false));
    assert_eq!(panel.signal.layers(), (false, Some([255, 22, 22])));
    assert_eq!(full, panel.draw([1., 1., 0.], 0., 0, false, false));
    assert_eq!(panel.signal.layers(), (true, None));
    let low = panel.draw([0.2, 0.2, 0.8], 0., 0, false, false).to_vec();
    let dim = panel.draw([0.2, 0.2, 0.8], 0., 250, false, false);
    let energy = sample(10, 25);
    assert_eq!(low[energy..energy + 4], dim[energy..energy + 4]);
    for i in [sample(10, 8), sample(10, 31)] {
        assert_ne!(low[i..i + 4], dim[i..i + 4]);
    }
}

#[test]
fn status_bar_native_thresholds_and_subregion() {
    let bar = Bar {
        span: 93,
        rect: [0, 0, 93, 8],
        pulse: 500,
        color: [0., 1., 0., 0.8],
    };
    assert_eq!([0., 0.015, 0.5, 1.].map(|v| bar.width(v)), [0, 2, 46, 93]);
    assert_eq!(bar.tint(0, 0.6, 0.6, 0), bar.color);
    assert_eq!(bar.tint(0, 0.5, 0.6, 0), [1., 178. / 255., 0., 0.8]);
    assert_eq!(bar.tint(0, 0.25, 0.6, 250), [1., 0., 0., 52. / 255.]);
    assert_eq!(bar.tint(1, 0.1, 0.6, 250), bar.color);
    assert_eq!(bar.tint(2, 0.6, 0.6, 250), bar.color);
    assert_eq!(bar.tint(2, 0.7, 0.6, 0)[3], 0.);
}
