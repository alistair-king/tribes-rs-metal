use std::path::Path;
use tribes::{Inventory, INSTALLER};

#[test]
#[ignore = "requires the local base game installer"]
fn base_game() {
    let (inv, settings) = Inventory::load_game(Path::new(INSTALLER)).unwrap();
    assert_eq!((inv.streams, inv.archives, inv.entries), (215, 19, 10257));
    for (ext, count) in [
        ("cs", 290),
        ("mis", 84),
        ("ter", 86),
        ("dif", 325),
        ("dts", 244),
        ("dsq", 428),
    ] {
        assert_eq!(inv.counts[ext], count);
    }
    let tracer = settings.tracer;
    assert_eq!(tracer.color, [211. / 255., 215. / 255., 120. / 255., 0.75]);
    assert_eq!(
        (tracer.length, tracer.width, tracer.min_pixels),
        (15., 0.1, 6.)
    );
    assert_eq!(
        (
            tracer.cross_size,
            tracer.cross_cos,
            tracer.render_cross,
            tracer.alpha
        ),
        (0.2, 0.99, 1, 0)
    );
    let pixels = inv.tracer_tiles(&settings).unwrap();
    let [streak, cross] = pixels.as_chunks::<{ 256 * 256 * 4 }>().0 else {
        panic!("expected two tracer textures")
    };
    assert_ne!(streak, cross);
    for tile in [streak, cross] {
        assert!(tile[(128 * 256 + 128) * 4] > tile[0]);
    }
    let assets = tribes::player_assets(&inv, &settings).unwrap();
    for image in &assets[..13] {
        assert!(image.starts_with(b"\x89PNG"));
    }
    for wav in &assets[13..] {
        let decoded = tribes::audio::playable(wav).unwrap();
        assert!(decoded.starts_with(b"RIFF"));
        assert_eq!(&decoded[20..22], &[1, 0]);
        assert!(decoded.len() > 44);
    }
    let grenade = inv.grenade_model(&settings).unwrap();
    assert_eq!(grenade.rotation.len(), 21);
    assert!((grenade.duration - 0.7).abs() < 0.0001);
    assert_eq!(grenade.vertices.len(), 64 * 3);
    assert_eq!(grenade.pixels.len(), 13 * 256 * 256 * 4);
    let arsenal = inv.arsenal().unwrap();
    let mortar = inv.mortar_model(&settings).unwrap();
    assert_eq!(mortar.rotation.len(), 21);
    assert!(!mortar.vertices.is_empty());
    assert_eq!(mortar.pixels.len(), 8 * 256 * 256 * 4);
    let [wave, wet] = settings.mortar_wave;
    assert_eq!((wet.life, wet.velocity, wet.acceleration), (0.9, 10., 20.));
    assert_eq!(wet.colors[0], [0.4, 0.4, 1., 0.5]);
    assert_eq!(std::mem::size_of_val(&wave), 96);
    assert_eq!((wave.segments, wave.rows), (32, 6));
    assert_eq!(
        (wave.life, wave.velocity, wave.acceleration),
        (0.5, 15., 20.)
    );
    assert_eq!(wave.colors[1], [0.4, 1., 0.4, 0.25]);
    assert_eq!(
        wave.velocity * wave.life + 0.5 * wave.acceleration * wave.life * wave.life,
        10.
    );
    assert_eq!(arsenal.starts, [0, 1770, 2826, 4407, 5931]);
    let mut models = inv.armour(&settings).unwrap();
    for (model, gun) in models.iter_mut().zip(tribes::combat::TARGET_WEAPONS) {
        model.equip(&arsenal, gun);
    }
    let mesh = arsenal.mesh;
    assert_eq!(mesh.names.len(), 69);
    assert_eq!(mesh.names[40], "chg_fmzl");
    assert!(mesh.tiles[40 * 256 * 256 * 4..41 * 256 * 256 * 4]
        .as_chunks::<4>()
        .0
        .iter()
        .any(|px| px[0] > 100));
    assert_eq!(mesh.vertices.len(), arsenal.starts[4]);
    assert!(mesh.vertices[..1770].iter().any(|v| v[6] == 7.));
    for (range, layer) in [
        (1770..2826, 37.),
        (2826..4407, 38.),
        (4407..arsenal.starts[4], 39.),
    ] {
        assert!(mesh.vertices[range]
            .iter()
            .all(|v| v[3] == layer && v.iter().all(|x| x.is_finite())));
    }
    for (map, samples) in [
        ("raindance", [1996, 3211, 3311, 3045]),
        ("titan", [3444, 1748, 2142, 1651]),
    ] {
        let t = inv.terrain(map).unwrap();
        let sky = inv.sky(map).unwrap();
        let env = sky.settings;
        assert_eq!(env.direction[3], 450.);
        assert_eq!(sky.pixels.len(), sky.paths.len() * 512 * 512 * 4);
        if map == "raindance" {
            assert!(sky.water_audio.is_none());
            assert_eq!(settings.water_effect(&sky), 0.);
            assert_eq!(sky.paths.len(), 11);
            assert_eq!(env.wind[3], 3.);
            assert_eq!(env.fog[3], 200.);
            assert!((env.water[2] - 49.2351).abs() < 0.001);
            assert_eq!(env.water[3], 0.6);
            assert_eq!(&env.tile[2..], &[1., 15.]);
            assert_eq!(&env.extent[..2], &[320., 96.]);
            assert_eq!(sky.paths[10], "textures/liquidtiles/bluewater.png");
            assert!(t.heights[109 * 256 + 117] < env.water[2]);
            assert!(t.heights[103 * 256 + 117] > env.water[2]);
        } else {
            assert_eq!(sky.paths.len(), 8);
            assert_eq!(env.wind[3], 1.);
            assert_eq!(env.fog[3], 350.);
            assert_eq!(env.water, [0.; 4]);
        }
        let (base, names) = if map == "raindance" {
            (
                [-239.928, 215.045, 83.6287, 0.],
                [
                    "GMD.GrassMixed",
                    "LushWorld.RockLight",
                    "GMD.SandBurnt",
                    "LushWorld.GrassLight",
                ],
            )
        } else {
            (
                [-343.002, 212.534, 109.269, 0.],
                [
                    "LushWorld.GrassLight",
                    "LushWorld.Lakebed",
                    "LushWorld.RockLight",
                    "LushWorld.DirtMossy",
                ],
            )
        };
        let mesh = inv.interiors(&t.instances).unwrap();
        let layers = if map == "raindance" { 22 } else { 18 };
        assert_eq!(settings.alarm_modes, 1);
        assert_eq!(t.generators.len(), 2);
        assert_eq!(t.generators[0][3], 1.);
        assert_eq!(t.generators[1][3], 2.);
        let mut switched = 0;
        assert_eq!(mesh.lightmaps.len(), layers * 256 * 256 * 4);
        assert!(mesh.vertices.iter().any(|v| v[11] > 0.));
        assert!(mesh.vertices.iter().any(|v| v[11] < 0.));
        let expected = if map == "raindance" {
            (16, 6976, 29, 58)
        } else {
            (33, 16374, 60, 23)
        };
        assert_eq!(
            (
                t.instances.len(),
                mesh.vertices.len() / 3,
                mesh.names.len(),
                t.holes.iter().filter(|&&v| v != 0).count()
            ),
            expected
        );
        assert_eq!(mesh.tiles.len(), mesh.names.len() * 256 * 256 * 4);
        for tri in mesh.vertices.as_chunks::<3>().0 {
            for v in tri {
                assert_eq!(v[3], tri[0][3]);
                assert_eq!(v[11], tri[0][11]);
                let packed = v[11].abs() as usize;
                assert!((1..=layers).contains(&(packed & 255)));
                if packed >> 16 != 0 {
                    let alarm = (packed >> 8) & 255;
                    assert!((1..=layers).contains(&alarm));
                    if alarm != packed & 255 {
                        switched |= packed >> 16;
                    }
                }
                assert!(v[6..8].iter().all(|x| (0.0..1.0).contains(x)));
                assert!((v[3] as usize) < mesh.names.len());
                assert!(v[..2].iter().all(|x| x.abs() < 1024.));
            }
        }
        assert_eq!(switched, 3);
        if map == "titan" {
            assert!(t
                .instances
                .iter()
                .filter(|i| i.file.contains("tunl"))
                .all(|i| i.power_sources == 0));
            // The +90 degree wall runs east from its origin, joining the next section.
            let wall = t
                .instances
                .iter()
                .find(|i| i.position == [-335.505, 164.485, 114.6])
                .unwrap();
            let section = inv.interiors(std::slice::from_ref(wall)).unwrap();
            let east = section
                .vertices
                .iter()
                .map(|v| v[0])
                .fold(f32::NEG_INFINITY, f32::max);
            assert!((east - (-311.505)).abs() < 0.01);
        }
        {
            use tribes::movement::{Input, Simulation};
            let mut sim = Simulation::new(&t, &mesh, settings.clone());
            let rain = inv.rain(&t, &settings, &mesh).unwrap();
            if map == "raindance" {
                let r = rain.unwrap();
                assert_eq!(r.count, 2000);
                assert_eq!(r.params[1], [0.2, 0.45, 80., 0.25]);
                assert_eq!(r.params[2], [1.25, 4., 20., 30.]);
                assert!(r.pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 128));
                assert!((r.roofs[1250 * 2048 + 768] - 93.6287).abs() < 0.001);
                assert!(sim.place([-256., 226., 93.]));
                for _ in 0..4 {
                    sim.advance(0.1, Input::default());
                }
                assert_eq!(sim.ground_audio().ambient_gain, 0.);
                assert!(sim.place(t.start_eye));
                for _ in 0..4 {
                    sim.advance(0.1, Input::default());
                }
                assert_eq!(sim.ground_audio().ambient_gain, 1.);
            } else {
                assert!(rain.is_none());
            }
            assert_eq!(
                sim.emitter_paths().count(),
                if map == "raindance" { 4 } else { 8 }
            );
            if map == "titan" {
                assert_eq!(
                    sim.emitter_paths()
                        .filter(|p| p.ends_with("base_1.wav"))
                        .count(),
                    3
                );
            } else {
                assert!(sim.emitter_paths().all(|p| p.ends_with("frog1.wav")));
            }
            sim.set_target_armour(&models);
            let origin = if map == "raindance" {
                [-155., -380., 155.]
            } else {
                [-343., -55., 227.]
            };
            assert!(sim.place(origin));
            let start = sim.advance(0., Input::default());
            assert!(start.grounded);
            if map == "raindance" {
                // The same shot hits the same riverbed in both views. Only
                // the preview is deep enough to switch the impact effect.
                for flooded in [false, true] {
                    let mut water = env;
                    if flooded {
                        water.water[2] += 16.;
                    }
                    sim.set_water(water);
                    let mut hit = false;
                    for i in 0..900 {
                        let state = sim.advance(
                            0.008,
                            Input {
                                select: (i == 0).then_some(tribes::combat::Weapon::Mortar),
                                fire: i < 70,
                                pitch: std::f32::consts::FRAC_PI_4,
                                ..Default::default()
                            },
                        );
                        if let Some(e) = state.combat.effects[32..].iter().find(|e| e[3] < 0.) {
                            assert_eq!(e[7], 3.);
                            assert_eq!(e[5], if flooded { 1. } else { 0. });
                            assert!(e[2] < env.water[2]);
                            hit = true;
                            break;
                        }
                    }
                    assert!(hit);
                    for _ in 0..70 {
                        sim.advance(0.008, Input::default());
                    }
                    let [smoke, arcs, bubbles, sparks] = sim.mortar_bursts();
                    assert_eq!(smoke.is_empty() && arcs.is_empty(), flooded);
                    assert_eq!(!bubbles.is_empty() && !sparks.is_empty(), flooded);
                    assert!(bubbles.iter().chain(sparks).all(|p| p[2] < water.water[2]));
                    sim.reset();
                    assert!(sim.mortar_bursts().iter().all(|p| p.is_empty()));
                }
                sim.set_water(Default::default());
            }
            let mut impact = false;
            for i in 0..8 {
                let s = sim.advance(
                    0.008,
                    Input {
                        fire: i == 0,
                        pitch: -1.5,
                        ..Default::default()
                    },
                );
                if s.combat.events & tribes::combat::IMPACT != 0 {
                    assert!(s.combat.health < 0.66);
                    assert_eq!(s.combat.ammo, 14);
                    impact = true;
                }
            }
            assert!(impact);
            sim.reset();
            let mut state = start;
            for i in 0..360 {
                state = sim.advance(
                    1. / 60.,
                    Input {
                        forward: 1.,
                        jump: (90..260).contains(&i),
                        jet: (100..175).contains(&i),
                        ..Input::default()
                    },
                );
                assert!(state.eye.iter().all(|v| v.is_finite()));
            }
            println!("{map} start {start:?}, end {state:?}");
            assert!(state.eye[1] > origin[1] + 5.);
            sim.reset();
            assert_eq!(sim.advance(0., Input::default()).eye, start.eye);
            // Aim at nearby ground, then at the center of the placed target.
            assert!((0..8).any(|i| sim.place_target(
                i as f32 * std::f32::consts::FRAC_PI_4,
                -0.2,
                0
            )));
            let [x, y, z, ..] = sim.targets().instances[0];
            let dx = x - start.eye[0];
            let dy = y - start.eye[1];
            // Allow a full reload and flight to the 180 m placement limit.
            let mut hits = 0;
            for _ in 0..480 {
                let current = sim.advance(
                    0.008,
                    Input {
                        fire: true,
                        yaw: dx.atan2(dy),
                        pitch: (z - start.eye[2]).atan2(dx.hypot(dy)),
                        ..Input::default()
                    },
                );
                if current.combat.events & tribes::combat::IMPACT != 0 {
                    hits += 1;
                    assert!((sim.targets().last_damage - 0.5).abs() < 1e-5);
                }
                if sim.targets().count == 0 {
                    break;
                }
            }
            assert_eq!(hits, 2, "{map}");
            assert_eq!(sim.targets().count, 0, "{map}");
            sim.reset();
            assert_eq!(sim.targets().count, 1);
            assert_eq!(sim.targets().instances[0][3], 1.);
            sim.cycle_target_motion();
            for _ in 0..50 {
                sim.advance(0.008, Input::default());
            }
            let frame = sim.targets();
            let [mx, my, ..] = frame.instances[0];
            assert!(((mx - x).hypot(my - y) - 1.).abs() < 0.005, "{map}");
            assert!((frame.travel[0] - 1.).abs() < 0.001);
            sim.cycle_target_motion();
            sim.cycle_target_motion();
            sim.reset();
            assert_eq!(sim.targets().return_fire, 0);
            sim.toggle_return_fire();
            let mut fired = false;
            let mut flyby = false;
            let mut hurt = false;
            for _ in 0..350 {
                let state = sim.advance(0.008, Input::default());
                let targets = sim.targets();
                let [mx, my, mz, strength, ..] = targets.muzzles[0];
                if !fired && strength > 0. {
                    let [ex, ey, ez] = state.eye;
                    let distance = (mx - ex).hypot(my - ey).hypot(mz - ez);
                    println!("{map} muzzle {distance} gain {}", targets.shot_volume[0]);
                    assert_eq!(targets.poses[0].count, 32);
                    let expected = 0.42 * ((100. - distance) / 80.).clamp(0., 1.);
                    assert!((targets.shot_volume[0] - expected).abs() < 0.001);
                    if expected > 0. {
                        let yaw = (mx - ex).atan2(my - ey);
                        let quarter = std::f32::consts::FRAC_PI_2;
                        let pan = |angle| sim.spatial_audio(state.eye, angle).report_pan[0];
                        assert!(pan(yaw).abs() < 0.001);
                        assert!(pan(yaw + quarter) < -0.9);
                        assert!(pan(yaw - quarter) > 0.9);
                    }
                    fired = true;
                }
                flyby |= sim.projectile_audio(state.eye)[0] > 0.;
                if state.combat.health < sim.max_health() {
                    hurt = true;
                    break;
                }
            }
            assert!(
                fired && flyby && hurt,
                "{map} fired={fired}, flyby={flyby}, hurt={hurt}"
            );
            sim.clear_targets();
            assert_eq!(sim.targets().return_fire, 0);
            assert_eq!(sim.targets().placed, 0);
        }
        let mut scene = mesh;
        inv.append_shapes(&mut scene, &t.shapes).unwrap();
        println!(
            "{map} {} shapes {} vertices {} textures",
            t.shapes.len(),
            scene.vertices.len(),
            scene.names.len()
        );
        assert_eq!(t.landmarks.len(), if map == "raindance" { 9 } else { 7 });
        assert_eq!(t.shapes.len(), if map == "raindance" { 142 } else { 108 });
        assert_eq!(scene.tiles.len(), scene.names.len() * 256 * 256 * 4);
        assert!(scene
            .vertices
            .iter()
            .all(|v| v.iter().all(|x| x.is_finite()) && (v[3] as usize) < scene.names.len()));
        if map == "raindance" {
            assert!(t.landmarks.contains(&[-177.493, 234.317, 68.049, 4.]));
            assert!(scene.names.iter().any(|s| s == "skins/vpad_arm"));
            assert!(scene.names.iter().any(|s| s == "skins/station_vpad"));
            for shape in t
                .shapes
                .iter()
                .filter(|s| s.file.starts_with("vehicle_pad"))
            {
                let mut part = tribes::Mesh::default();
                inv.append_shapes(&mut part, [shape]).unwrap();
                let [x, y, z] = shape.position;
                assert!(!part.vertices.is_empty());
                assert!(part
                    .vertices
                    .iter()
                    .all(|v| (v[0] - x).hypot(v[1] - y) < 26. && (v[2] - z).abs() < 15.));
            }
        }
        for name in ["skins/borg1", "skins/borg4", "skins/branch5"] {
            let layer = scene.names.iter().position(|n| n == name).unwrap();
            let tile = &scene.tiles.as_chunks::<{ 256 * 256 * 4 }>().0[layer];
            let alpha = tile.as_chunks::<4>().0.iter().map(|p| p[3]);
            assert_eq!(alpha.clone().min(), Some(0));
            assert!(alpha.max().unwrap() > 102);
        }
        assert!(t.landmarks.contains(&base));
        assert_eq!(t.materials.names, names);
        assert!(t
            .materials
            .weights
            .iter()
            .all(|p| (252..=255).contains(&p.iter().map(|&v| v as u16).sum::<u16>())));
        let tiles = inv.tiles(&t.materials).unwrap();
        assert_eq!(tiles.len(), 5 * 256 * 256 * 4);
        for tile in tiles.as_chunks::<{ 256 * 256 * 4 }>().0 {
            assert!(tile.as_chunks::<4>().0.iter().any(|p| p[0] != tile[0]));
        }
        assert_eq!(t.origin, [-1024., -1024., 0.]);
        assert_eq!(t.spacing, 8.);
        assert_eq!(
            [0, 32896, 32897, 33152].map(|i| t.heights[i] * 32.),
            samples.map(|v| v as f32)
        );
    }
}

#[test]
#[ignore = "requires the local base game installer"]
fn script_survey() {
    use tribes::script::{Survey, Value};
    let mut s = Survey::default();
    Inventory::visit_scripts(Path::new(INSTALLER), |file, data| {
        s.add(file, data).unwrap_or_else(|e| panic!("{file}: {e}"));
    })
    .unwrap();
    assert_eq!(s.files, 290);
    assert_eq!(s.blocks.values().map(Vec::len).sum::<usize>(), 1494);
    assert_eq!(s.blocks.values().filter(|b| b.len() > 1).count(), 6);
    for (name, key, n) in [
        ("LightMaleHumanArmor", "jetForce", 2358.9),
        ("MediumMaleHumanArmor", "runForce", 5980.),
        ("HeavyMaleHumanArmor", "runForce", 40.25 * 180.),
        ("LightFemaleHumanArmor", "runForce", 4968.),
        ("LightMaleHumanArmor", "max[DiscAmmo]", 15.),
        (
            "LightMaleHumanArmor",
            "damageScale[$DamageType::Bullet]",
            1.2,
        ),
        ("DiscProjectile", "dryVelocity", 90.),
        ("ChaingunBullet", "dryVelocity", 425.),
        ("BasicGrenade", "muzzleVelocity", 47.),
        ("DiscImage", "stateTimeoutValue[3]", 1.25),
        ("GrenadeLauncherImage", "stateTimeoutValue[3]", 0.4),
    ] {
        assert_eq!(
            s.field(name, key).unwrap(),
            &Value::Number(n),
            "{name}.{key}"
        );
    }
    assert_eq!(
        s.field("ChaingunImage", "stateScript[4]").unwrap(),
        &Value::Text("onFire".into())
    );
}

#[test]
#[ignore = "requires the local base game installer"]
fn script_changes_reach_simulation() {
    use tribes::{
        movement::{Input, Simulation},
        script::{Definitions, Value},
        settings::Settings,
    };
    let mut files = std::collections::BTreeMap::new();
    Inventory::visit_scripts(Path::new(INSTALLER), |name, data| {
        files.insert(name.to_owned(), data.to_vec());
    })
    .unwrap();
    let defs = Definitions::load(&files).unwrap();
    assert_eq!(
        defs.survey
            .field("DiscProjectile", "radiusDamageType")
            .unwrap(),
        &Value::Number(4.)
    );
    assert_eq!(
        defs.survey
            .field("LightMaleHumanArmor", "damageScale[3]")
            .unwrap(),
        &Value::Number(1.2)
    );
    // Inject an extra assignment inside a declaration in memory. Whitespace
    // and existing field order are immaterial. No local resource is rewritten.
    fn override_field(bytes: &mut Vec<u8>, block: &str, field: &str) {
        let pos = bytes
            .windows(block.len())
            .position(|s| s.eq_ignore_ascii_case(block.as_bytes()))
            .unwrap();
        let end = pos + bytes[pos..].windows(2).position(|s| s == b"};").unwrap();
        bytes.splice(end..end, field.bytes());
    }
    override_field(
        files.get_mut("scripts/weather.cs").unwrap(),
        "PrecipitationData(Rain)",
        "sizeX = 0.3 * 2;",
    );
    let armour = files.get_mut("scripts/player.cs").unwrap();
    override_field(
        armour,
        "PlayerData(LightMaleHumanArmor)",
        "maxEnergy = 2 * 42; max[DiscAmmo] = 7; underwaterJetEnergyDrain = 0.2 * 2;",
    );
    let disc = files.get_mut("scripts/weapons/disc.cs").unwrap();
    override_field(
        disc,
        "ShapeBaseImageData(DiscImage)",
        "stateTimeoutValue[3] = 2; stateSound[2] = DiscSwitchSound;",
    );
    override_field(
        disc,
        "LinearProjectileData(DiscProjectile)",
        "dryVelocity = 110;",
    );
    // Alter the actual function body too. A native single-round decrement
    // would give six rounds remaining and fail this test.
    let callback = files.get_mut("scripts/projectiles.cs").unwrap();
    let call = b"decInventory(%data.ammo,1)";
    let cost = callback
        .windows(call.len())
        .position(|s| s == call)
        .unwrap()
        + call.len()
        - 2;
    callback[cost] = b'2';
    let mut defs = Definitions::load(&files).unwrap();
    // Change only the in-memory profile. Its falloff must reach the mixer.
    let flight = &mut defs.survey.blocks.get_mut("projectilelooping3d").unwrap()[0].fields;
    flight.insert("volume".into(), Value::Number(0.6));
    flight.insert("maxdistance".into(), Value::Number(35.));
    let inv = Inventory::load(Path::new(INSTALLER)).unwrap();
    defs.survey.blocks.get_mut("underwater").unwrap()[0]
        .fields
        .insert("effectvolume".into(), Value::Number(0.35));
    let settings = Settings::read(&defs, &inv).unwrap();
    let mut sky = inv.sky("archipelago").unwrap();
    assert_eq!(settings.water_effect(&sky), 0.35);
    sky.water_audio = Some("SmallRoom".into());
    assert_eq!(settings.water_effect(&sky), 0.);
    let terrain = inv.terrain("raindance").unwrap();
    let mesh = inv.interiors(&terrain.instances).unwrap();
    assert_eq!(
        inv.rain(&terrain, &settings, &mesh)
            .unwrap()
            .unwrap()
            .params[1][0],
        0.6
    );
    let sounds = settings.sounds.clone();
    let mut sim = Simulation::new(&terrain, &mesh, settings);
    assert!(sim.place([-155., -380., 155.]));
    assert_eq!(
        sim.ambient_paths(),
        &["audio/fx/environment/rain_light_1.wav"]
    );
    let ready = &sounds[sim.state_sound() as usize - 1];
    assert_eq!(ready.path, "audio/fx/weapons/blaster_activate.wav");
    assert!(!ready.looping);
    for _ in 0..2 {
        let s = sim.advance(
            0.008,
            Input {
                fire: true,
                ..Default::default()
            },
        );
        assert_eq!(s.energy, 84.);
        assert_eq!(s.combat.ammo, 5);
        assert_eq!(s.combat.cooldown, 2.5);
        assert_eq!(s.combat.effects[0][5], 110.);
        let [x, y, z, ..] = s.combat.effects[0];
        assert!((sim.projectile_audio([x + 20., y, z])[0] - 0.3).abs() < 1e-5);
        assert_eq!(sim.projectile_audio([x + 35., y, z])[0], 0.);
        sim.reset();
    }
    sim.set_water(tribes::Environment {
        water: [-200., -400., 200., 1.],
        extent: [100., 100., 0., 0.],
        tile: [32., 32., 1., 5.],
        ..Default::default()
    });
    let wet = sim.advance(
        0.032,
        Input {
            jet: true,
            ..Default::default()
        },
    );
    assert!((wet.energy - 83.6).abs() < 0.001);
    defs.survey.blocks.get_mut("projectilelooping3d").unwrap()[0]
        .fields
        .insert("maxdistance".into(), Value::Number(5.));
    assert!(Settings::read(&defs, &inv)
        .unwrap_err()
        .contains("sound range"));
    defs.survey.blocks.get_mut("projectilelooping3d").unwrap()[0]
        .fields
        .insert("maxdistance".into(), Value::Number(35.));
    defs.survey.blocks.get_mut("lightmalehumanarmor").unwrap()[0]
        .fields
        .insert("mass".into(), Value::Number(0.));
    assert!(Settings::read(&defs, &inv).unwrap_err().contains("mass"));
}

#[test]
#[ignore = "requires the local base game installer"]
fn archipelago_shoreline_mortar() {
    use tribes::{
        combat::Weapon,
        movement::{Input, Simulation},
    };
    let (inv, settings) = Inventory::load_game(Path::new(INSTALLER)).unwrap();
    let t = inv.terrain("Archipelago").unwrap();
    let sky = inv.sky("archipelago").unwrap();
    let env = sky.settings;
    assert_eq!((env.fog[3], env.direction[3]), (250., 500.));
    assert!((env.water[2] - 160.2).abs() < 0.001);
    assert_eq!(&env.extent[..2], &[2048., 2048.]);
    assert_eq!(env.tile, [32., 32., 1., 5.]);
    assert_eq!(settings.water_effect(&sky), 0.6);
    assert_eq!(env.ocean_fog[3], 50.);
    assert_eq!(sky.paths.len(), 11);
    assert_eq!(sky.paths[10], "textures/liquidtiles/bluewater.png");
    assert_eq!(inv.tiles(&t.materials).unwrap().len(), 5 * 256 * 256 * 4);
    assert!(t
        .materials
        .weights
        .iter()
        .all(|p| (252..=255).contains(&p.iter().map(|&v| v as u16).sum::<u16>())));
    assert_eq!(t.holes.iter().filter(|&&v| v != 0).count(), 71);
    assert_eq!(
        (t.instances.len(), t.shapes.len(), t.landmarks.len()),
        (25, 46, 10)
    );
    let stations: Vec<_> = t
        .shapes
        .iter()
        .filter(|s| s.file == "vehicle_pad_station.dts")
        .collect();
    assert_eq!(stations.len(), 2);
    for expected in [[-295.497, 596.397, 171.31], [152.606, -471.711, 167.51]] {
        assert!(stations.iter().any(|s| s
            .position
            .iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() < 0.01)));
    }
    let mut mesh = inv.interiors(&t.instances).unwrap();
    assert_eq!(t.generators.len(), 4);
    assert_eq!(
        t.generators.iter().map(|g| g[3] as u8).collect::<Vec<_>>(),
        [3, 3, 12, 12]
    );
    assert!(t
        .instances
        .iter()
        .filter(|i| i.file.contains("towr"))
        .all(|i| i.power_sources == 0));
    assert_eq!(mesh.lightmaps.len(), 26 * 256 * 256 * 4);
    let (pads, plants): (Vec<_>, Vec<_>) = t
        .shapes
        .iter()
        .partition(|s| s.file.starts_with("vehicle_pad"));
    inv.append_shapes(&mut mesh, pads).unwrap();
    let mut sim = Simulation::new(&t, &mesh, settings);
    sim.set_water(env);
    assert!(sim.place(t.start_eye));
    let mut hit = false;
    let mut peaks = [0; 3];
    let mut entry = None;
    let mut previous = None;
    for tick in 0..395 {
        let state = sim.advance(
            0.008,
            Input {
                select: (tick == 0).then_some(Weapon::Mortar),
                fire: tick < 70,
                pitch: -0.12,
                ..Default::default()
            },
        );
        assert!(state.eye[2] > env.water[2]);
        let shell = state.combat.effects[..32]
            .iter()
            .find(|e| e[7] == 3. && e[3] > 0.);
        let [trail, drops, rings, _] = sim.splash(Weapon::Mortar);
        for (peak, count) in peaks
            .iter_mut()
            .zip([trail.len(), drops.len(), rings.len()])
        {
            *peak = (*peak).max(count);
        }
        if let Some(shell) = shell {
            if shell[2] > env.water[2] {
                assert!(trail.is_empty() && drops.is_empty() && rings.is_empty());
            } else if entry.is_none() {
                let [y, z]: [f32; 2] = previous.unwrap();
                let fraction = (z - env.water[2]) / (z - shell[2]);
                entry = Some(y + (shell[1] - y) * fraction);
                assert_eq!(rings.len(), 1);
            }
            previous = Some([shell[1], shell[2]]);
        }
        assert!(trail.iter().all(|p| p[2] < env.water[2]));
        assert!(drops.iter().all(|p| p[2] >= env.water[2]));
        for ring in rings {
            assert!((ring[1] - entry.unwrap()).abs() < 0.001);
            assert!((ring[2] - env.water[2]).abs() < 0.001);
            assert_eq!((ring[9], ring[10]), (5., 10.));
        }
        if let Some(e) = state.combat.effects[32..].iter().find(|e| e[3] < 0.) {
            assert_eq!(e[7], 3.);
            assert_eq!(e[5], 1.);
            assert!(env.water[2] - e[2] > 10.);
            hit = true;
        }
    }
    assert!(hit);
    assert!(peaks[0] > 80);
    assert_eq!(&peaks[1..], &[25, 4]);
    let [trail, drops, rings, _] = sim.splash(Weapon::Mortar);
    assert!(!trail.is_empty() && drops.is_empty() && rings.is_empty());
    let [smoke, arcs, bubbles, sparks] = sim.mortar_bursts();
    assert!(smoke.is_empty() && arcs.is_empty());
    assert!(!bubbles.is_empty() && !sparks.is_empty());
    for _ in 0..270 {
        sim.advance(0.008, Input::default());
    }
    assert!(sim.splash(Weapon::Mortar).iter().all(|p| p.is_empty()));
    inv.append_shapes(&mut mesh, plants).unwrap();
    assert_eq!(mesh.vertices.len() / 3, 55916);

    sim.reset();
    let mut peak = 0;
    for _ in 0..460 {
        sim.advance(
            0.008,
            Input {
                forward: 1.,
                ..Default::default()
            },
        );
        let [bubbles, drops, rings, mist] = sim.player_splash();
        assert!(bubbles.iter().all(|p| p[2] < env.water[2]));
        peak = peak.max(rings.len());
        if rings.len() == 5 {
            assert!(!drops.is_empty() && !mist.is_empty());
        }
        for ring in rings {
            assert!((ring[2] - env.water[2]).abs() < 0.001);
            assert_eq!(ring[10], 15.);
        }
    }
    assert_eq!(peak, 5);
    assert_eq!(sim.ground_audio().immersion, 1.);
    assert_eq!(sim.emitter_frames().len(), 17);
    assert!(sim
        .emitter_frames()
        .iter()
        .all(|f| f.volume == 0. && f.looping == 0));
    assert_eq!(sim.ground_audio().breath, 1.);
    let [bubbles, drops, rings, mist] = sim.player_splash();
    assert!(!bubbles.is_empty());
    assert!(drops.is_empty() && rings.is_empty() && mist.is_empty());
    let mut exits = 0;
    for _ in 0..160 {
        sim.advance(
            0.008,
            Input {
                jet: true,
                ..Default::default()
            },
        );
        exits += usize::from(sim.ground_audio().splash == 4);
    }
    assert_eq!(exits, 1);
    assert_eq!(sim.ground_audio().immersion, 0.);
    assert!(sim.emitter_frames().iter().any(|f| f.volume > 0.));
    assert_eq!(sim.ground_audio().breath, 0.);
    assert!(sim.advance(0., Input::default()).eye[2] > env.water[2]);
    sim.reset();
    assert!(sim.player_splash().iter().all(|batch| batch.is_empty()));

    assert!(sim.has_rooms());
    assert_eq!(sim.ambient_paths(), &["audio/fx/environment/base_2.wav"]);
    let wav = inv.asset(&sim.ambient_paths()[0]).unwrap();
    assert_eq!(tribes::audio::playable(wav).unwrap().len(), 141950);
    let mut counts = [0; 2];
    for instance in &t.instances {
        let Some(name) = &instance.audio_environment else {
            continue;
        };
        let index = match name.as_str() {
            "smallroom" => 0,
            "bigroom" => 1,
            _ => panic!("unexpected environment {name}"),
        };
        counts[index] += 1;
        let [x, y, z] = instance.position;
        // The same XY leads to an interior floor or the exposed roof.
        assert!(sim.place([x, y, z + 6.]));
        sim.advance(0.1, Input::default());
        let mut expected = [0.; 2];
        expected[index] = 0.4;
        assert_eq!(sim.ground_audio().rooms, expected);
        assert_eq!(sim.ground_audio().ambient_slot, 1);
        assert!((0.2..0.4).contains(&sim.ground_audio().ambient_gain));
        assert!(sim.place([x, y, z + 60.]));
        sim.advance(0.1, Input::default());
        assert_eq!(sim.ground_audio().rooms, [0.; 2]);
        assert_eq!(sim.ground_audio().ambient_gain, 0.);
    }
    assert_eq!(counts, [6, 2]);

    // Walk north through the bunker doorway, then back inside.
    assert!(sim.place([-66.588, 630.79, 210.432]));
    sim.advance(0.1, Input::default());
    for (forward, expected) in [(1., 0.), (-1., 0.4)] {
        let mut fading = false;
        for _ in 0..160 {
            sim.advance(
                0.008,
                Input {
                    forward,
                    ..Default::default()
                },
            );
            let [stone, hall] = sim.ground_audio().rooms;
            assert_eq!(hall, 0.);
            fading |= stone > 0. && stone < 0.4;
        }
        assert!(fading);
        assert_eq!(sim.ground_audio().rooms[0], expected);
        if forward < 0. {
            // The room effect has settled but the longer ambience fade is still in progress.
            assert!(sim.emitter_frames().iter().any(|f| f.volume > 0.));
            assert!((0.0..1.).contains(&sim.ground_audio().ambient_gain));
            sim.advance(
                0.1,
                Input {
                    yaw: std::f32::consts::PI,
                    ..Default::default()
                },
            );
        }
        assert_eq!(
            sim.emitter_frames().iter().any(|f| f.volume > 0.),
            forward > 0.
        );
        assert_eq!(
            sim.ground_audio().ambient_gain,
            if forward > 0. { 0. } else { 1. }
        );
    }
}

#[test]
#[ignore = "requires the local base game installer"]
fn dangerous_crossing_bridge_run() {
    use tribes::movement::{Input, Simulation};
    let (inv, settings) = Inventory::load_game(Path::new(INSTALLER)).unwrap();
    let t = inv.terrain("Dangerous Crossing").unwrap();
    let sky = inv.sky("dangerouscrossing").unwrap();
    assert_eq!(sky.paths.len(), 7);
    assert_eq!(sky.settings.water, [0.; 4]);
    assert_eq!(
        (sky.settings.fog[3], sky.settings.direction[3]),
        (220., 420.)
    );
    assert_eq!(inv.tiles(&t.materials).unwrap().len(), 5 * 256 * 256 * 4);
    assert_eq!((t.instances.len(), t.shapes.len()), (18, 178));
    assert_eq!(t.landmarks.iter().filter(|p| p[3] == 0.).count(), 2);
    assert_eq!(t.landmarks.iter().filter(|p| p[3] == 2.).count(), 4);
    let mut mesh = inv.interiors(&t.instances).unwrap();
    assert!(t.generators.is_empty());
    assert!(t.instances.iter().all(|i| i.power_sources == 0));
    assert_eq!(mesh.lightmaps.len(), 8 * 256 * 256 * 4);
    let mut sim = Simulation::new(&t, &mesh, settings);
    assert!(sim.place(t.start_eye));
    assert_eq!(sim.emitter_paths().count(), 17);
    assert_eq!(
        sim.emitter_paths()
            .filter(|p| p.contains("bird_echo"))
            .count(),
        8
    );
    // Holding forward should carry the player over all six pieces to the ridge.
    let input = Input {
        yaw: t.start_yaw,
        forward: 1.,
        ..Default::default()
    };
    let mut eye = t.start_eye;
    let mut contacts = Vec::new();
    for _ in 0..1750 {
        let state = sim.advance(0.008, input);
        eye = state.eye;
        if state.grounded {
            let pair = sim.ground_audio().steps;
            if contacts.last() != Some(&pair) {
                contacts.push(pair);
            }
        }
        assert!(eye[2] > 75., "fell below the bridge at {eye:?}");
    }
    println!("bridge contacts {contacts:?}");
    assert!(
        contacts.windows(3).any(|ids| ids == [0, 2, 0]),
        "expected terrain, bridge, then terrain, got {contacts:?}"
    );
    assert!(eye[0] < 80. && eye[1] > -160., "stopped at {eye:?}");
    inv.append_shapes(&mut mesh, &t.shapes).unwrap();
    assert_eq!(mesh.vertices.len() / 3, 45216);
}

#[test]
#[ignore = "requires the local base game installer"]
fn archipelago_generator_pair() {
    use tribes::{
        combat::Weapon,
        movement::{Input, Simulation},
    };
    let (inv, settings) = Inventory::load_game(Path::new(INSTALLER)).unwrap();
    let t = inv.terrain("archipelago").unwrap();
    let mut mesh = inv.interiors(&t.instances).unwrap();
    inv.append_generators(&mut mesh, &t, &settings).unwrap();
    let (debris, pieces) = settings.debris_mesh().unwrap();
    assert_eq!(pieces, 13);
    assert_eq!(debris.names.len(), 10);
    assert!(debris
        .vertices
        .iter()
        .all(|v| v[3] < 10. && v[7] < 13. && v.iter().all(|f| f.is_finite())));
    // The two slides share the opaque draw. Only the eleven lamps are additive.
    assert_eq!(mesh.power_keys.len(), 4 * 13 * 59);
    assert!((mesh.power_duration - 1.966667).abs() < 0.00001);
    assert_eq!(mesh.power_lights.len(), 4 * 180);
    let receiver = |v: &[f32; 12]| [v[0], v[1], v[2], v[6], v[7]].map(f32::to_bits);
    let surfaces = mesh
        .vertices
        .iter()
        .filter(|v| v[6] != 0. && v[11] == 0.)
        .map(receiver)
        .collect::<std::collections::HashSet<_>>();
    for (i, channels) in mesh
        .power_keys
        .as_chunks::<{ 13 * 59 }>()
        .0
        .iter()
        .enumerate()
    {
        let bit = (1 << i) as f32;
        // Each mark reuses the receiving surface position and animation key.
        let mut stages = std::collections::BTreeSet::new();
        let mut moving = false;
        let mut wreck = false;
        for v in mesh.generator_marks.iter().filter(|v| v[6].abs() == bit) {
            assert!(v.iter().all(|x| x.is_finite()));
            assert!(surfaces.contains(&receiver(v)));
            if v[6] > 0. {
                stages.insert((v[11] * 16.) as u32);
                moving |= v[7] > 0.;
            } else {
                wreck = true;
                assert_eq!(v[7], 0.);
            }
        }
        assert!(moving && wreck);
        assert_eq!(stages, (1..=9).collect());
        let slides = mesh
            .vertices
            .iter()
            .filter(|v| v[6] == bit && v[7] > 0. && v[11] == 0.);
        assert_eq!(slides.count(), 84);
        let lamps = mesh
            .power_lights
            .iter()
            .filter(|v| v[6] == bit)
            .map(|v| (-v[7] as usize - 1) - i * 13 * 59)
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(lamps, (2..13).map(|n| n * 59).collect());
        for (id, track) in channels.as_chunks::<59>().0.iter().enumerate() {
            if id < 2 {
                assert!(track[0][4..7].iter().all(|n| n.abs() < 0.001));
                assert!(track[15][2].abs() > 0.5);
            } else {
                assert!(track.iter().any(|v| v[7] < 0.3));
                assert!(track.iter().any(|v| v[7] > 0.6));
            }
        }
    }
    // The generator Visibility track selects only the 224-triangle hulk.
    for i in 0..4 {
        let bit = (1u32 << i) as f32;
        let count = |id: f32| {
            mesh.vertices
                .iter()
                .filter(|v| v[11] == 0. && v[6] == id)
                .count()
                / 3
        };
        assert_eq!((count(bit), count(-bit)), (184, 224));
    }
    let mut arsenal = inv.arsenal().unwrap();
    let start = arsenal.loader.len();
    let params = inv.append_repair(&mut arsenal, &settings).unwrap();
    assert_eq!(&params[3..], &[10., 0.15, 20., 0.2, 10.]);
    assert_eq!(arsenal.loader.len(), start + 30 * 34);
    assert_eq!(arsenal.mesh.tiles.len(), 72 * 256 * 256 * 4);
    assert!(arsenal.mesh.vertices[arsenal.starts[4]..]
        .iter()
        .all(|v| v[3] == 69.
            && v[11] as usize >= start
            && v[11] as usize + 33 < arsenal.loader.len()));
    let modes = settings.alarm_modes;
    let mut sim = Simulation::new(&t, &mesh, settings);
    let middle = [-167., 661., 220.];
    let audio = sim.generator_hum(middle, 0.);
    assert!(audio[0][1] > 0.99 && audio[1][1] < -0.99);
    assert!(sim.generator_hum(middle, std::f32::consts::PI)[0][1] < -0.99);
    assert!((0.5..0.7).contains(&audio[0][0]));
    assert_eq!(audio[2][0], 0.);
    for (i, &[x, y, z, bank]) in t.generators[..2].iter().enumerate() {
        assert_eq!(sim.generator_hum([x, y, z], 0.)[i][0], 1.);
        assert!(sim.place([x, y - 6., z + 1.5]));
        let mut explosions = 0;
        let mut shutdown = false;
        for j in 0..650 {
            let frame = sim.advance(
                0.016,
                Input {
                    fire: true,
                    select: (j == 0).then_some(Weapon::Chain),
                    ..Default::default()
                },
            );
            let bit = 1 << i;
            if sim.generator_status().0 & bit != 0 && sim.destroyed_generators() & bit == 0 {
                if !shutdown {
                    assert_eq!(sim.generator_fragments().len(), i * pieces);
                    let now = sim.generator_hum(middle, 0.);
                    assert_eq!(now[i], [0., 0.]);
                    if i == 0 {
                        assert_eq!(now[1], audio[1]);
                    }
                }
                shutdown = true;
            }
            if sim.spatial_audio(frame.eye, 0.).generator_gain > 0. {
                assert!(shutdown);
                let parts = sim.generator_fragments();
                assert_eq!(parts.len(), (i + 1) * pieces);
                assert!(parts.iter().flatten().all(|f| f.is_finite()));
                assert!(frame.combat.effects[32..].iter().any(|e| e[3] < 0.));
                assert!(frame.combat.health < sim.max_health());
                explosions += 1;
            }
        }
        assert_eq!(explosions, 1);
        assert_eq!(sim.destroyed_generators(), [1, 3][i]);
        let (disabled, info) = sim.generator_status();
        assert_eq!(disabled, [1, 3][i]);
        assert_eq!(info, [i as f32 + 1., 0., 0.]);
        let active = (bank as u32 & !disabled).count_ones();
        assert_eq!((modes >> active) & 1, i as u32);
    }
    // Place at the same shooting position after the secondary blast.
    let [x, y, z, _] = t.generators[0];
    assert!(sim.place([x, y - 6., z + 1.5]));
    sim.equip_repair();
    let fire = Input {
        fire: true,
        ..Default::default()
    };
    for _ in 0..50 {
        sim.advance(0.016, fire);
    }
    assert_eq!(sim.repair_frame().unwrap().target, 1);
    assert_eq!(sim.destroyed_generators(), 2);
    assert_eq!(sim.generator_status().0, 3);
    let damage = sim.repair_frame().unwrap().fraction;
    sim.advance(
        0.016,
        Input {
            yaw: std::f32::consts::PI,
            ..fire
        },
    );
    assert_eq!(sim.repair_frame().unwrap().target, 0);
    sim.advance(0.016, fire);
    assert!(sim.repair_frame().unwrap().fraction > damage);
    for _ in 0..340 {
        sim.advance(0.016, fire);
    }
    assert_eq!(sim.generator_status().0, 2);
    let restored = sim.generator_hum(middle, 0.);
    assert_eq!(restored[0], audio[0]);
    assert_eq!(restored[1], [0., 0.]);
    assert_eq!(sim.repair_frame().unwrap().target, 1);
    for _ in 0..420 {
        sim.advance(0.016, fire);
    }
    assert_eq!(sim.repair_frame().unwrap().target, 0);
    sim.advance(
        0.016,
        Input {
            select: Some(Weapon::Disc),
            ..Default::default()
        },
    );
    assert!(sim.repair_frame().is_none());
    sim.restore_generators();
    assert!(sim.generator_fragments().is_empty());
    assert_eq!(sim.destroyed_generators(), 0);
    assert_eq!(sim.generator_status(), (0, [0.; 3]));
}
