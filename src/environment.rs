pub(crate) mod emitter;
pub(crate) mod rain;
use crate::{invalid, Inventory};
use std::io;

// Each row maps to one float4 in the Metal frame. Alpha channels unused
// by the mission colours carry scalar settings for the same effect.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Environment {
    pub fog: [f32; 4],       // RGB and onset
    pub direction: [f32; 4], // direction of incident sunlight and visible distance
    pub sun: [f32; 4],
    pub ambient: [f32; 4],
    pub cloud_height: [f32; 4],
    pub cloud_x: [f32; 4],
    pub cloud_y: [f32; 4],
    pub wind: [f32; 4],      // XYZ and number of cloud layers
    pub water: [f32; 4],     // lower XY, surface Z, opacity
    pub extent: [f32; 4],    // width, length, reflection intensity, wave magnitude
    pub tile: [f32; 4],      // texture repeat XY, liquid density and viscosity
    pub ocean_fog: [f32; 4], // RGB and submerged visibility distance
    // Additional volumes sharing the primary material. Each record carries
    // water, extent and the vertical bounds. Zero width terminates the list.
    pub pools: [[[f32; 4]; 3]; 9],
}

const _: () = assert!(std::mem::size_of::<Environment>() == 624);

// Numeric callback argument documented by ItemData::onEnterLiquid in item.cs.
// Keep the mission fields outside the Metal frame layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum LiquidType {
    #[default]
    Water = 0,
    OceanWater = 1,
    RiverWater = 2,
    StagnantWater = 3,
    Lava = 4,
    HotLava = 5,
    CrustyLava = 6,
    QuickSand = 7,
}
impl LiquidType {
    fn parse(name: &str) -> io::Result<Self> {
        match name.to_ascii_lowercase().as_str() {
            "water" => Ok(Self::Water),
            "oceanwater" => Ok(Self::OceanWater),
            "riverwater" => Ok(Self::RiverWater),
            "stagnantwater" => Ok(Self::StagnantWater),
            "lava" => Ok(Self::Lava),
            "hotlava" => Ok(Self::HotLava),
            "crustylava" => Ok(Self::CrustyLava),
            "quicksand" => Ok(Self::QuickSand),
            _ => Err(invalid(&format!("unknown liquidType {name}"))),
        }
    }
}

pub struct Sky {
    pub liquid_type: LiquidType,
    pub liquid_bottom: Option<f32>,
    pub water_audio: Option<String>,
    pub settings: Environment,
    pub paths: Vec<String>,
    pub pixels: Vec<u8>,
}

struct Block<'a>(&'a str);
impl<'a> Block<'a> {
    fn read(text: &'a str, tag: &str) -> io::Result<Self> {
        text.split_once(tag)
            .and_then(|(_, s)| s.split_once('}'))
            .map(|(s, _)| Self(s))
            .ok_or_else(|| invalid(&format!("missing or incomplete {tag}")))
    }
    fn optional(&self, key: &str) -> Option<&str> {
        self.0.lines().find_map(|line| {
            let (name, value) = line.split_once('=')?;
            (name.trim().eq_ignore_ascii_case(key))
                .then(|| value.trim().trim_end_matches(';').trim_matches('"'))
        })
    }
    fn field(&self, key: &str) -> io::Result<&str> {
        self.optional(key)
            .ok_or_else(|| invalid(&format!("missing environment field {key}")))
    }
    fn vector<const N: usize>(&self, key: &str) -> io::Result<[f32; N]> {
        crate::interior::vector(self.field(key)?)
            .map_err(|_| invalid(&format!("invalid environment field {key}")))
    }
    fn number(&self, key: &str) -> io::Result<f32> {
        Ok(self.vector::<1>(key)?[0])
    }
}

fn texture(name: &str) -> String {
    let name = name.trim().to_ascii_lowercase();
    format!(
        "textures/{}.png",
        name.strip_suffix(".png").unwrap_or(&name)
    )
}

impl Inventory {
    pub fn sky(&self, map: &str) -> io::Result<Sky> {
        self.mission_sky(self.mission(map)?)
    }
    pub(crate) fn mission_sky(&self, bytes: &[u8]) -> io::Result<Sky> {
        let mission = String::from_utf8_lossy(bytes);
        let sky = Block::read(&mission, "new Sky(")?;
        let sun = Block::read(&mission, "new Sun(")?;
        let list = format!(
            "textures/{}",
            sky.field("materialList")?.to_ascii_lowercase()
        );
        let data = self
            .resources
            .get(&list)
            .ok_or_else(|| invalid(&format!("missing {list}")))?;
        // Front, right, back, left, top, bottom, environment map and up to three clouds.
        let mut paths: Vec<_> = std::str::from_utf8(data)
            .map_err(|_| invalid("bad sky list"))?
            .lines()
            .filter(|s| !s.trim().is_empty())
            .map(texture)
            .map(|path| {
                if !self.resources.contains_key(&path) {
                    // sky_ice_blue.dml lists the ice reflection under desert.
                    if path == "textures/desert/skies/ice_blue_emap.png" {
                        return "textures/ice/skies/ice_blue_emap.png".into();
                    }
                    // The SOM TR2 lists prefix this missing face with "volcanic_".
                    // sky_volcanic_starrynight.dml pairs this bottom with the same emap.
                    if path == "textures/lava/skies/volcanic_starrynite_v5_dn.png" {
                        return "textures/lava/skies/starrynite_v5_dn.png".into();
                    }

                    let bmp = format!("{}.bmp", path.trim_end_matches(".png"));
                    if self.resources.contains_key(&bmp) {
                        return bmp;
                    }
                }
                path
            })
            .collect();
        if !(7..=10).contains(&paths.len()) {
            return Err(invalid("unexpected sky layers"));
        }
        let [x, y, z] = sun.vector("direction")?;
        let [wx, wy, wz] = if sky.optional("windVelocity").is_some() {
            sky.vector("windVelocity")?
        } else {
            [0.; 3]
        };
        let mut settings = Environment {
            fog: sky.vector("fogColor")?,
            direction: [x, y, z, sky.number("visibleDistance")?],
            sun: sun.vector("color")?,
            ambient: sun.vector("ambient")?,
            wind: [wx, wy, wz, (paths.len() - 7) as f32],
            ..Default::default()
        };
        settings.fog[3] = sky.number("fogDistance")?;
        if settings.fog[3] < 0.
            || settings.direction[3] <= settings.fog[3]
            || x * x + y * y + z * z == 0.
        {
            return Err(invalid("invalid fog or sun direction"));
        }
        for i in 0..paths.len() - 7 {
            settings.cloud_height[i] = sky.number(&format!("cloudHeightPer[{i}]"))?;
            // Older skies give independent XY drift per layer.
            let key = format!("cloudSpeed[{i}]");
            let [dx, dy] = if sky.optional(&key).is_some() {
                sky.vector(&key)?
            } else {
                let speed = sky.number(&format!("cloudSpeed{}", i + 1))?;
                [wx * speed, wy * speed]
            };
            settings.cloud_x[i] = dx;
            settings.cloud_y[i] = dy;
        }
        let mut water_audio = None;
        let mut liquid_type = LiquidType::default();
        let mut liquid_bottom = None;
        if mission.contains("new WaterBlock(") {
            let water = Block::read(&mission, "new WaterBlock(")?;
            water_audio = water.optional("audioEnvironment").map(str::to_owned);
            let [x, y, z] = water.vector("position")?;
            let [w, h, depth] = water.vector("scale")?;
            liquid_type = LiquidType::parse(water.optional("liquidType").unwrap_or("Water"))?;
            liquid_bottom = Some(z);
            // Archipelago omits textureSize. Raindance, Lakefront and
            // Starfallen all specify a 32-unit repeat for BlueWater.
            // SolsDescent supplies the missing IslandWater02 repeat for Alcatraz.
            // PhasmaDust uses this same repeat for Training 1's GreenWater.
            let surface = water.field("surfaceTexture")?;
            let [u, v] = match water.optional("textureSize") {
                None if surface.eq_ignore_ascii_case("liquidtiles/bluewater")
                    || surface.eq_ignore_ascii_case("liquidtiles/greenwater")
                    // Provisional repeat for Gehenna and Myrkwood.
                    || surface.eq_ignore_ascii_case("liquidtiles/lava")
                    || surface.eq_ignore_ascii_case("liquidtiles/algaewater")
                    || surface.eq_ignore_ascii_case("liquidtiles/islandwater02") =>
                {
                    [32., 32.]
                }
                _ => water.vector("textureSize")?,
            };
            if [w, h, depth, u, v].iter().any(|&value| value <= 0.) {
                return Err(invalid("bad water dimensions"));
            }
            settings.water = [x, y, z + depth, water.number("surfaceOpacity")?];
            settings.extent = [
                w,
                h,
                water.number("envMapIntensity")?,
                water.number("waveMagnitude")?,
            ];
            let density = water.number("density")?;
            let viscosity = water.number("viscosity")?;
            if density <= 0. || viscosity < 0. {
                return Err(invalid("bad water density or viscosity"));
            }
            settings.tile = [u, v, density, viscosity];
            if liquid_type == LiquidType::OceanWater {
                let [distance, low, high] = sky.vector("fogVolume1")?;
                // Only a fog layer ending at the surface is underwater fog.
                // TR2 also authors atmospheric layers extending far above it.
                if distance > 0. && low < high && (high - settings.water[2]).abs() <= 1. {
                    let [r, g, b, _] = sky.vector("fogVolumeColor1")?;
                    settings.ocean_fog = [r, g, b, distance];
                }
            }
            let mut extra = settings.pools.iter_mut();
            for part in mission.split("new WaterBlock(").skip(2) {
                let other = Block(
                    part.split_once('}')
                        .ok_or_else(|| invalid("incomplete water block"))?
                        .0,
                );
                if !other.field("surfaceTexture")?.eq_ignore_ascii_case(surface)
                    || LiquidType::parse(other.optional("liquidType").unwrap_or("Water"))?
                        != liquid_type
                    || other.number("density")? != density
                    || other.number("viscosity")? != viscosity
                {
                    continue;
                }
                let [x, y, z] = other.vector("position")?;
                let [w, h, depth] = other.vector("scale")?;
                if w <= 0. || h <= 0. || depth <= 0. {
                    return Err(invalid("invalid pool dimensions"));
                }
                *extra
                    .next()
                    .ok_or_else(|| invalid("too many water blocks"))? = [
                    [x, y, z + depth, other.number("surfaceOpacity")?],
                    [
                        w,
                        h,
                        other.number("envMapIntensity")?,
                        other.number("waveMagnitude")?,
                    ],
                    [z, 0., 0., 0.],
                ];
            }
            paths.push(texture(surface));
        }
        const SIZE: usize = 512 * 512 * 4;
        let mut pixels = vec![0; SIZE * paths.len()];
        for (path, tile) in paths.iter().zip(pixels.as_chunks_mut::<SIZE>().0) {
            self.decode_texture(path, tile)?;
        }
        Ok(Sky {
            liquid_type,
            liquid_bottom,
            water_audio,
            settings,
            paths,
            pixels,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mission_liquid_names_map_to_item_callback_values() {
        for (id, name) in [
            "Water",
            "OceanWater",
            "RiverWater",
            "StagnantWater",
            "Lava",
            "HotLava",
            "CrustyLava",
            "QuickSand",
        ]
        .iter()
        .enumerate()
        {
            assert_eq!(LiquidType::parse(name).unwrap() as usize, id);
        }
        assert!(LiquidType::parse("unrecognized").is_err());
    }
    #[test]
    fn normalizes_mixed_sky_paths() {
        assert_eq!(texture("nef/Blue.PNG\r"), "textures/nef/blue.png");
        assert_eq!(texture("desert/DF2"), "textures/desert/df2.png");
    }
    #[test]
    fn ignores_high_distance_when_reading_base_setting() {
        let b = Block::read(
            "new Sky(Sky) {\nhigh_fogDistance = \"450\";\nfogDistance = \"350\";\n}",
            "new Sky(",
        )
        .unwrap();
        assert_eq!(b.number("fogDistance").unwrap(), 350.);
        assert!(b.number("visibleDistance").is_err());
    }
}
