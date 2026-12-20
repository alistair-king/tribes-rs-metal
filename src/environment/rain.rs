use super::{texture, Block};
use crate::{invalid, settings::Settings, Inventory, Mesh, Terrain};
use std::io;

pub(crate) struct MissionRain {
    pub block: String,
    count: u32,
    pub fraction: f32,
    color: [f32; 4],
    radius: f32,
    velocity: [f32; 2],
    drift: f32,
}
impl MissionRain {
    pub fn read(text: &str) -> io::Result<Option<Self>> {
        let tag = "new Precipitation(";
        if !text.contains(tag) {
            return Ok(None);
        }
        let p = Block::read(text, tag)?;
        let sky = Block::read(text, "new Sky(")?;
        let fraction = p.number("percentage")?;
        let count = p
            .field("maxNumDrops")?
            .parse::<u32>()
            .map_err(|_| invalid("bad precipitation count"))?;
        let radius = p.number("maxRadius")?;
        let velocity = [p.number("minVelocity")?, p.number("maxVelocity")?];
        let block = p.field("dataBlock")?.to_ascii_lowercase();
        if !matches!(block.as_str(), "rain" | "snow")
            || !(0.0..=1.).contains(&fraction)
            || count > 65536
            || radius <= 0.
            || velocity[0] <= 0.
            || velocity[1] < velocity[0]
        {
            return Err(invalid("unsupported precipitation"));
        }
        let drift = if sky.number("windEffectPrecipitation")? != 0. {
            p.number("offsetSpeed")?
        } else {
            0.
        };
        Ok(Some(Self {
            block,
            count: (fraction * count as f32).round() as u32,
            fraction,
            color: p.vector("color1")?,
            radius,
            velocity,
            drift,
        }))
    }
}

pub struct Rain {
    pub pixels: Vec<u8>,
    pub roofs: Vec<f32>,
    pub params: [[f32; 4]; 4],
    pub count: u32,
}

impl Inventory {
    pub fn rain(&self, t: &Terrain, settings: &Settings, mesh: &Mesh) -> io::Result<Option<Rain>> {
        let Some(m) = &t.rain else { return Ok(None) };
        let data = settings
            .precipitation
            .get(&m.block)
            .ok_or_else(|| invalid("missing precipitation datablock"))?;
        let list = self.asset(&format!("textures/{}", data.list))?;
        let name = std::str::from_utf8(list).map_err(|_| invalid("bad rain material list"))?;
        let mut pixels = vec![0; 256 * 256 * 4];
        self.decode_texture(&texture(name), &mut pixels)?;
        let params = [
            m.color,
            [data.size[0], data.size[1], m.radius, m.drift],
            [m.velocity[0], m.velocity[1], data.speed[0], data.speed[1]],
            [
                data.front_radius,
                data.height_divisor,
                data.top_fraction,
                data.kind as f32,
            ],
        ];
        Ok(Some(Rain {
            pixels,
            params,
            roofs: roofs(mesh),
            count: m.count,
        }))
    }
}

// One sample per world unit across the playable square. Project solid
// structures from above before vegetation is appended to the render mesh.
fn roofs(mesh: &Mesh) -> Vec<f32> {
    let mut grid = vec![f32::NEG_INFINITY; 2048 * 2048];
    for tri in mesh.vertices.as_chunks::<3>().0 {
        let [a, b, c] = tri.map(|p| [p[0] + 1024., p[1] + 1024., p[2]]);
        let (bx, by, cx, cy) = (b[0] - a[0], b[1] - a[1], c[0] - a[0], c[1] - a[1]);
        let det = bx * cy - by * cx;
        if det.abs() < 1e-6 {
            continue;
        }
        let bounds = |i: usize| {
            (a[i].min(b[i]).min(c[i]) as usize)
                ..(a[i].max(b[i]).max(c[i]).ceil().min(2048.) as usize)
        };
        for y in bounds(1) {
            for x in bounds(0) {
                let (dx, dy) = (x as f32 + 0.5 - a[0], y as f32 + 0.5 - a[1]);
                let u = (dx * cy - dy * cx) / det;
                let v = (dy * bx - dx * by) / det;
                if u >= 0. && v >= 0. && u + v <= 1. {
                    let z = a[2] + u * (b[2] - a[2]) + v * (c[2] - a[2]);
                    let h = &mut grid[y * 2048 + x];
                    *h = h.max(z);
                }
            }
        }
    }
    grid
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rain_percentage_and_wind_switch_control_the_effect() {
        let text = r#"new Sky() {
            windEffectPrecipitation = "0";
        }
        new Precipitation(Precipitation) {
            dataBlock = "Rain";
            percentage = "0.25";
            maxNumDrops = "400";
            maxRadius = "12";
            color1 = "1 1 1 1";
            minVelocity = "2";
            maxVelocity = "3";
            offsetSpeed = "0.6";
        }"#;
        let rain = MissionRain::read(text).unwrap().unwrap();
        assert_eq!(rain.count, 100);
        assert_eq!(rain.drift, 0.);
        let windy = text.replace("\"0\"", "\"1\"");
        assert_eq!(MissionRain::read(&windy).unwrap().unwrap().drift, 0.6);
        for invalid in [
            text.replace("400", "99999999"),
            text.replace("0.25", "1.2"),
            text.replace("\"3\"", "\"1\""),
        ] {
            assert!(MissionRain::read(&invalid).is_err());
        }
        assert!(MissionRain::read("").unwrap().is_none());
    }

    #[test]
    fn shelter_uses_the_highest_surface_and_leaves_openings_clear() {
        let mut mesh = Mesh::default();
        for (x, y, z) in [
            (0., 0., 4.),
            (4., 0., 4.),
            (0., 4., 4.),
            (0., 0., 8.),
            (0., 2., 10.),
            (2., 0., 8.),
        ] {
            let mut vertex = [0.; 12];
            vertex[..3].copy_from_slice(&[x, y, z]);
            mesh.vertices.push(vertex);
        }
        let mask = roofs(&mesh);
        let sample = |x: usize, y: usize| mask[(1024 + y) * 2048 + 1024 + x];
        assert_eq!(sample(0, 0), 8.5);
        assert_eq!(sample(2, 0), 4.);
        assert_eq!(sample(3, 3), f32::NEG_INFINITY);
    }
}
