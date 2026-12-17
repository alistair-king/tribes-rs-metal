use std::path::Path;
use tribes::{Inventory, INSTALLER};

#[test]
#[ignore = "requires the local base game installer"]
fn base_game() {
    let inv = Inventory::load(Path::new(INSTALLER)).unwrap();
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
    let assets = tribes::player_assets(&inv).unwrap();
    for image in &assets[..10] {
        assert!(image.starts_with(b"\x89PNG"));
    }
    for wav in &assets[10..] {
        let decoded = tribes::audio::playable(wav).unwrap();
        assert!(decoded.starts_with(b"RIFF"));
        assert_eq!(&decoded[20..22], &[1, 0]);
        assert!(decoded.len() > 44);
    }
    let arsenal = inv.arsenal().unwrap();
    assert_eq!(arsenal.starts, [0, 1770, 2826, 4407]);
    let mesh = arsenal.mesh;
    assert_eq!(mesh.names.len(), 39);
    assert_eq!(mesh.vertices.len(), arsenal.starts[3]);
    assert!(mesh.vertices[..1770].iter().any(|v| v[6] == 7.));
    for (range, layer) in [(1770..2826, 37.), (2826..4407, 38.)] {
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
            let mut sim = Simulation::new(&t, &mesh);
            let origin = if map == "raindance" {
                [-155., -380., 155.]
            } else {
                [-343., -55., 227.]
            };
            assert!(sim.place(origin));
            let start = sim.advance(0., Input::default());
            assert!(start.grounded);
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
