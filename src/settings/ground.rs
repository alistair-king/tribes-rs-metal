//! Player contact sounds and the sound IDs in the supplied property maps.
use super::{Data, Inventory};
use std::collections::BTreeMap;

// Order documented in the property map scripts. The three wet step pairs
// follow these four dry pairs in the native sound bank.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub(crate) enum Surface {
    #[default]
    Soft,
    Hard,
    Metal,
    Snow,
}
const DRY: [Surface; 4] = [Surface::Soft, Surface::Hard, Surface::Metal, Surface::Snow];

#[derive(Debug, Default)]
pub(crate) struct Ground {
    pub paths: Vec<String>,
    pub footsteps: Vec<super::StateSound>,
    pub breath_volume: f32,
    surfaces: BTreeMap<String, Surface>,
    shallow: f32,
    splash: [f32; 3],
    exit: f32,
}

impl Ground {
    pub(super) fn read(armour: &Data, inv: &Inventory) -> Result<Self, String> {
        let mut ground = Self {
            shallow: armour.positive("footstepSplashHeight")?,
            splash: [
                armour.positive("splashVelocity")?,
                armour.positive("mediumSplashSoundVelocity")?,
                armour.positive("hardSplashSoundVelocity")?,
            ],
            exit: armour.positive("exitSplashSoundVelocity")?,
            ..Default::default()
        };
        if !ground.splash.windows(2).all(|s| s[0] < s[1]) {
            return Err("unordered player splash velocities".into());
        }
        let path = |field: &str| {
            let profile = Data(armour.0, armour.symbol(field)?);
            let name = format!("audio/{}", profile.text("filename")?.to_ascii_lowercase());
            if !name.starts_with("audio/fx/armor/")
                || !name.ends_with(".wav")
                || name.contains("..")
            {
                return Err(format!("unsupported player sound {name}"));
            }
            inv.asset(&name).map_err(|e| e.to_string())?;
            Ok(name)
        };
        let dry = ["Soft", "Hard", "Metal", "Snow"];
        // All supplied ski profiles point to the same loop.
        let ski = path("skiSoftSound")?;
        for surface in dry {
            if path(&format!("ski{surface}Sound"))? != ski {
                return Err("distinct ski loops unsupported".into());
            }
        }
        ground.paths.extend([path("jetSound")?, ski]);
        for surface in dry {
            ground.paths.push(path(&format!("impact{surface}Sound"))?);
        }
        for surface in dry.into_iter().chain(["Shallow", "Wading", "Underwater"]) {
            for side in ["L", "R"] {
                let field = format!("{side}Foot{surface}Sound");
                let clip = path(&field)?;
                let profile = Data(armour.0, armour.symbol(&field)?);
                ground.footsteps.push(super::StateSound::from_description(
                    armour.0,
                    profile.symbol("description")?,
                    clip.clone(),
                    0,
                    crate::combat::Weapon::Disc,
                )?);
                ground.paths.push(clip);
            }
        }
        for field in [
            "impactWaterEasy",
            "impactWaterMedium",
            "impactWaterHard",
            "exitingWater",
        ] {
            ground.paths.push(path(field)?);
        }
        let breath = Data(armour.0, armour.symbol("waterBreathSound")?);
        let description = Data(armour.0, breath.symbol("description")?);
        if description.flag("isLooping")? == 0 {
            return Err("expected looping underwater breath".into());
        }
        ground.breath_volume = description.fraction("volume")?;
        ground.paths.push(path("waterBreathSound")?);
        for (name, bytes) in &inv.resources {
            if name.ends_with("propmap.cs") {
                let text: String = bytes.iter().copied().map(char::from).collect();
                ground.add_map(&text).map_err(|e| format!("{name}: {e}"))?;
            }
        }
        Ok(ground)
    }

    // Read literal addMaterialMapping arguments only. No script execution.
    fn add_map(&mut self, text: &str) -> Result<(), String> {
        let tokens = crate::script::lex(text)?;
        for call in tokens.split(|t| *t == ";") {
            let [op, "(", name, args @ .., ")"] = call else {
                continue;
            };
            if !op.eq_ignore_ascii_case("addMaterialMapping") {
                continue;
            }
            for arg in args {
                let Some((key, value)) = arg.trim_matches('"').split_once(':') else {
                    continue;
                };
                if !key.trim().eq_ignore_ascii_case("sound") {
                    continue;
                }
                let id = value
                    .trim()
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| DRY.get(i))
                    .ok_or("invalid material sound ID")?;
                let name = name.trim_matches('"').to_ascii_lowercase();
                if self
                    .surfaces
                    .insert(name.clone(), *id)
                    .is_some_and(|old| old != *id)
                {
                    return Err(format!("conflicting sound for {name}"));
                }
            }
        }
        Ok(())
    }

    pub fn material(&self, name: &str, fallback: Surface) -> Surface {
        self.surfaces
            .get(&name.to_ascii_lowercase())
            .copied()
            .unwrap_or(fallback)
    }
    pub fn step(&self, surface: Surface, depth: f32) -> u32 {
        if depth <= 0. {
            surface as u32
        } else if depth >= crate::movement::EYE {
            6
        } else if depth <= self.shallow {
            4
        } else {
            5
        }
    }
    // Zero is silence. Entry sounds are ordered easy, medium, hard, then exit.
    pub fn crossing(&self, was_wet: bool, wet: bool, vertical: f32) -> u32 {
        match (was_wet, wet) {
            (false, true) => self.splash.partition_point(|&speed| speed <= -vertical) as u32,
            (true, false) if vertical >= self.exit => 4,
            _ => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn property_map_uses_literal_sound_ids_and_ignores_comments() {
        let mut ground = Ground::default();
        ground
            .add_map(
                r#"
            // addMaterialMapping("terrain/rock","sound: 2");
            addMaterialMapping("Terrain/Rock", "color: 1 0 0", "sound: 1");
            addMaterialMapping("wall","environment: metal");
        "#,
            )
            .unwrap();
        assert_eq!(
            ground.material("terrain/ROCK", Surface::Soft),
            Surface::Hard
        );
        assert_eq!(ground.material("wall", Surface::Metal), Surface::Metal);
        assert!(ground
            .add_map(r#"addMaterialMapping("x","sound: 4");"#)
            .is_err());
        assert!(ground
            .add_map(r#"addMaterialMapping("terrain/rock","sound: 0");"#)
            .is_err());
    }

    #[test]
    fn depth_and_velocity_pick_one_water_cue() {
        let g = Ground {
            shallow: 0.5,
            splash: [3., 8., 12.],
            exit: 4.,
            ..Ground::default()
        };
        assert_eq!(g.step(Surface::Hard, 0.), 1);
        assert_eq!(g.step(Surface::Metal, 0.5), 4);
        assert_eq!(g.step(Surface::Snow, 0.51), 5);
        assert_eq!(g.step(Surface::Soft, crate::movement::EYE), 6);
        for (speed, index) in [(2., 0), (3., 1), (8., 2), (12., 3)] {
            assert_eq!(g.crossing(false, true, -speed), index);
            assert_eq!(g.crossing(true, true, -speed), 0);
        }
        assert_eq!(g.crossing(true, false, 3.9), 0);
        assert_eq!(g.crossing(true, false, 4.), 4);
    }

    #[test]
    #[ignore = "requires the local installer"]
    fn supplied_maps_and_player_profiles() {
        let (inv, settings) = Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let g = &settings.ground;
        assert_eq!(
            g.material("terrain/IceWorld.RockBlue", Surface::Metal),
            Surface::Snow
        );
        assert_eq!(
            g.material("terrain/GMD.DarkRock", Surface::Metal),
            Surface::Hard
        );
        assert_eq!(
            g.material("terrain/LushWorld.Lakebed", Surface::Metal),
            Surface::Soft
        );
        assert_eq!(g.paths.len(), 25);
        assert_eq!(g.footsteps.len(), 14);
        assert_eq!((g.footsteps[0].near, g.footsteps[0].far), (5., 30.));
        assert_eq!(g.paths[24], "audio/fx/armor/breath_uw.wav");
        assert_eq!(g.breath_volume, 1.);
        assert_eq!(g.paths[4], "audio/fx/armor/light_land_metal.wav");
        assert_eq!(g.paths[13], "audio/fx/armor/light_rf_snow.wav");
        assert_eq!(g.paths[14], "audio/fx/armor/light_lf_water.wav");
        assert_eq!(g.paths[17], "audio/fx/armor/light_rf_wade.wav");
        assert_eq!(g.paths[19], "audio/fx/armor/light_rf_uw.wav");
        assert_eq!(g.splash, [4., 10., 20.]);
        assert_eq!(g.shallow, 0.35);
        let mut t = inv.terrain("raindance").unwrap();
        t.heights.fill(0.);
        t.materials.names[0] = "IceWorld.Snow".into();
        t.materials.weights.fill([255, 0, 0, 0, 0, 0, 0, 0]);
        let mut sim = crate::movement::Simulation::new(&t, &crate::Mesh::default(), settings);
        assert!(sim.place([-155., -380., 155.]));
        assert_eq!(sim.ground_audio().steps, 3);
        let [x, y, z] = sim.advance(0., Default::default()).eye;
        for (depth, pair) in [(0.1, 4), (0.5, 5), (2., 6)] {
            sim.set_water(crate::Environment {
                water: [x - 10., y - 10., z - crate::movement::EYE + depth, 1.],
                extent: [20., 20., 0., 0.],
                ..Default::default()
            });
            assert_eq!(sim.ground_audio().steps, pair);
        }
        sim.set_water(crate::Environment {
            water: [x - 10., y - 10., 0.2, 1.],
            extent: [20., 20., 0., 0.],
            ..Default::default()
        });
        let mut crossings = Vec::new();
        for frame in 0..30 {
            sim.advance(
                0.04,
                crate::movement::Input {
                    jump: frame == 0,
                    ..Default::default()
                },
            );
            let audio = sim.ground_audio();
            if audio.splash != 0 {
                crossings.push(audio.splash);
            }
            assert_eq!(audio.landing, 0);
        }
        assert_eq!(crossings, [4, 1]);
        assert_eq!(sim.ground_audio().steps, 4);

        sim.reset();
        for _ in 0..8 {
            sim.advance(
                0.04,
                crate::movement::Input {
                    forward: 1.,
                    ..Default::default()
                },
            );
        }
        let counts = sim.player_splash().map(|batch| batch.len());
        assert!(counts[1] > 0 && counts[3] > 0);
        assert_eq!((counts[0], counts[2]), (0, 0));
        assert_eq!(sim.player_splash().map(|batch| batch.len()), counts);
        for _ in 0..40 {
            sim.advance(0.04, Default::default());
        }
        assert!(sim.player_splash().iter().all(|batch| batch.is_empty()));
    }
}
