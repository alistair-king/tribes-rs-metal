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
    for image in &assets[..12] {
        assert!(image.starts_with(b"\x89PNG"));
    }
    for wav in &assets[12..] {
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
            assert_eq!(sky.paths.len(), 11);
            assert_eq!(env.wind[3], 3.);
            assert_eq!(env.fog[3], 200.);
            assert!((env.water[2] - 49.2351).abs() < 0.001);
            assert_eq!(env.water[3], 0.6);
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
                assert!((v[3] as usize) < mesh.names.len());
                assert!(v[..2].iter().all(|x| x.abs() < 1024.));
            }
        }
        if map == "titan" {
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
            let mut heard = false;
            let mut hurt = false;
            for _ in 0..350 {
                let state = sim.advance(0.008, Input::default());
                if sim.targets().shot_volume[0] > 0. {
                    assert_eq!(sim.targets().poses[0].count, 32);
                    heard = true;
                }
                if state.combat.health < sim.max_health() {
                    hurt = true;
                    break;
                }
            }
            assert!(heard && hurt, "{map} heard={heard}, hurt={hurt}");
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
    let armour = files.get_mut("scripts/player.cs").unwrap();
    override_field(
        armour,
        "PlayerData(LightMaleHumanArmor)",
        "maxEnergy = 2 * 42; max[DiscAmmo] = 7;",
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
    let inv = Inventory::load(Path::new(INSTALLER)).unwrap();
    let settings = Settings::read(&defs, &inv).unwrap();
    let terrain = inv.terrain("raindance").unwrap();
    let mesh = inv.interiors(&terrain.instances).unwrap();
    let sounds = settings.sounds.clone();
    let mut sim = Simulation::new(&terrain, &mesh, settings);
    assert!(sim.place([-155., -380., 155.]));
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
        sim.reset();
    }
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
    assert_eq!(&env.tile[..2], &[32., 32.]);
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
    let mut sim = Simulation::new(&t, &mesh, settings);
    assert!(sim.place(t.start_eye));
    // Holding forward should carry the player over all six pieces to the ridge.
    let input = Input {
        yaw: t.start_yaw,
        forward: 1.,
        ..Default::default()
    };
    let mut eye = t.start_eye;
    for _ in 0..1750 {
        eye = sim.advance(0.008, input).eye;
        assert!(eye[2] > 75., "fell below the bridge at {eye:?}");
    }
    assert!(eye[0] < 80. && eye[1] > -160., "stopped at {eye:?}");
    inv.append_shapes(&mut mesh, &t.shapes).unwrap();
    assert_eq!(mesh.vertices.len() / 3, 45216);
}
