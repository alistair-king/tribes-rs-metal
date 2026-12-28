//! What needs the game itself.
use super::*;
use crate::{
    disk::File,
    vfs::{self, Vfs},
    vm::Vm,
};
use palette::{Kind, Palettes};
use std::{collections::BTreeMap, path::PathBuf};

/// A folder without anything of a player.
fn nobody() -> PathBuf {
    std::env::temp_dir().join("no-such-player")
}
/// Start a server. What its scripts write goes away again.
fn begin(mission: &str) -> Vm<world::World> {
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let number = COUNT.fetch_add(1, Ordering::Relaxed);
    let name = format!("tribes-first-{}-{number}", std::process::id());
    let user = std::env::temp_dir().join(name);
    let vm = server::start(&installed(), &user, mission).unwrap();
    let _ = std::fs::remove_dir_all(user);
    vm
}
pub(crate) fn installed() -> PathBuf {
    let root = std::path::Path::new(crate::ROOT);
    unpack::game_data(&root.join(ARCHIVE), &root.join("cache")).unwrap()
}
/// All volumes of the game with their files.
pub(crate) fn volumes() -> BTreeMap<String, BTreeMap<String, Vec<u8>>> {
    let game = Vfs::open(&installed(), &nobody());
    let mut game = game.unwrap();
    let mut volumes = BTreeMap::new();
    for pattern in ["*.vol", "*.ted"] {
        let mut next = game.find_first(pattern);
        while let Some(name) = next {
            next = game.find_next();
            let file = File::open(&installed().join(vfs::BASE).join(&name)).unwrap();
            let entries = volume::directory(&file).unwrap();
            let read = |entry: volume::Entry| {
                let bytes = file.read_at(entry.at, entry.size).unwrap();
                (entry.name.to_ascii_lowercase(), bytes)
            };
            volumes.insert(
                name.to_ascii_lowercase(),
                entries.into_iter().map(read).collect(),
            );
        }
    }
    volumes
}

#[test]
#[ignore = "requires the first game"]
fn all_volumes_and_pictures_can_be_read() {
    let volumes = volumes();
    assert_eq!(volumes.len(), 135);
    let mut palettes: Vec<_> = volumes.values().flatten().collect();
    palettes.retain(|(name, _)| name.ends_with(".ppl"));
    assert_eq!(palettes.len(), 13);
    let palettes: Vec<_> = palettes
        .iter()
        .map(|(_, bytes)| Palettes::read(bytes).unwrap())
        .collect();
    let mut kinds = BTreeMap::new();
    for (volume, files) in &volumes {
        for (name, bytes) in files.iter().filter(|(name, _)| name.ends_with(".bmp")) {
            // Each world has pictures for its own palettes only.
            let found = palettes
                .iter()
                .find_map(|p| palette::picture(bytes, p).ok());
            let kind = match found {
                Some((picture, kind)) => {
                    let size = picture.width * picture.height * 4;
                    assert_eq!(picture.pixels.len(), size as usize, "{name}");
                    format!("{kind:?}")
                }
                None => {
                    assert!(
                        name.ends_with(".bmp") && bytes.starts_with(b"PBMP"),
                        "{volume} {name}"
                    );
                    "no palette".into()
                }
            };
            *kinds.entry(kind).or_insert(0) += 1;
        }
    }
    println!("{kinds:?}");
    assert!(kinds[&format!("{:?}", Kind::Solid)] > 2500);
}

#[test]
#[ignore = "requires the first game"]
fn all_ground_can_be_read() {
    let volumes = volumes();
    let grounds = volumes.iter().filter(|(name, _)| name.ends_with(".ted"));
    let mut count = 0;
    std::thread::scope(|scope| {
        for (volume, files) in grounds {
            count += 1;
            scope.spawn(move || {
                let end = |end: &str| {
                    files
                        .iter()
                        .find(|(name, _)| name.ends_with(end))
                        .unwrap()
                        .1
                };
                let ground = ground::read(end(".dtf"), end(".dtb"));
                let ground = ground.unwrap_or_else(|e| panic!("{volume}: {e}"));
                assert_eq!(ground.square, 8.);
                assert_eq!(ground.light.len(), ground::CORNERS * ground::CORNERS);
                // The block knows its own lowest and highest place.
                let block = end(".dtb");
                let limit = |at: usize| f32::from_le_bytes(block[at..at + 4].try_into().unwrap());
                let low = ground.heights.iter().copied().fold(f32::MAX, f32::min);
                let high = ground.heights.iter().copied().fold(f32::MIN, f32::max);
                assert_eq!([low, high], [limit(36), limit(40)], "{volume}");
            });
        }
    });
    assert_eq!(count, 45);
}

/// All files of the game with this ending, with the volume they are in.
fn files(ending: &str) -> Vec<(String, String, Vec<u8>)> {
    let mut found = Vec::new();
    for (volume, files) in volumes() {
        for (name, bytes) in files {
            if name.ends_with(ending) {
                found.push((volume.clone(), name, bytes));
            }
        }
    }
    found
}

#[test]
#[ignore = "requires the first game"]
fn all_shapes_can_be_read() {
    use crate::model::{Material, Model};
    let shapes = files(".dts");
    assert_eq!(shapes.len(), 209);
    let (mut inside, mut faces) = (0, 0);
    for (_, name, bytes) in &shapes {
        let model = Model::read(bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        let pose = model.pose(&[]);
        assert!(!model.details.is_empty(), "{name}");
        let [objects, _] = &model.subshapes[0];
        let mut farthest = 0f32;
        for object in &model.objects[objects.clone()] {
            let mesh = model.meshes[object.meshes.start].as_ref().unwrap();
            for face in &mesh.faces {
                faces += 1;
                assert!(
                    face.material.is_none_or(|m| m < model.materials.len()),
                    "{name}"
                );
            }
            for point in &mesh.positions[..mesh.frame.min(mesh.positions.len())] {
                let at = pose.nodes[object.node.unwrap()].point(*point);
                for (i, at) in at.iter().enumerate() {
                    let out = (model.bounds[0][i] - at).max(at - model.bounds[1][i]);
                    farthest = farthest.max(out);
                }
            }
        }
        inside += u32::from(farthest <= model.radius * 0.05 + 0.02);
    }
    println!("{inside} of 209 fit into their own box, {faces} faces");
    let pictures: std::collections::BTreeSet<_> = files(".bmp").into_iter().map(|f| f.1).collect();
    let mut missing = std::collections::BTreeSet::new();
    let lists = files(".dml");
    for (_, name, bytes) in &lists {
        let (list, _) = materials::read(bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        let named = |m: &Material| !m.name.is_empty() && !pictures.contains(&m.name);
        missing.extend(
            list.into_iter()
                .filter(named)
                .map(|m| (name.clone(), m.name)),
        );
    }
    println!("{} lists, missing pictures: {missing:?}", lists.len());
}

#[test]
#[ignore = "requires the first game"]
fn all_buildings_can_be_read() {
    use crate::interior::first;
    let volumes = volumes();
    // Light and form may be in different volumes.
    let find = |own: &str, name: &str| -> Option<&Vec<u8>> {
        let own = volumes[own].get(name);
        own.or_else(|| volumes.values().find_map(|files| files.get(name)))
    };
    let indices: Vec<_> = volumes
        .iter()
        .flat_map(|(volume, files)| files.iter().map(move |(name, bytes)| (volume, name, bytes)))
        .filter(|(_, name, _)| name.ends_with(".dis"))
        .collect();
    assert_eq!(indices.len(), 736);
    let results = std::sync::Mutex::new([0u32; 3]);
    std::thread::scope(|scope| {
        for part in indices.chunks(indices.len().div_ceil(8)) {
            let (results, find) = (&results, &find);
            scope.spawn(move || {
                for (volume, name, bytes) in part {
                    let index = first::index(bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
                    let file = |name: &str| find(volume, name);
                    let (Some(form), Some(light), Some(list)) = (
                        file(&index.form),
                        file(&index.whole_light),
                        file(&index.materials),
                    ) else {
                        results.lock().unwrap()[1] += 1;
                        continue;
                    };
                    let changed = (index.light != index.whole_light)
                        .then(|| &**file(&index.light).unwrap_or_else(|| panic!("{name}")));
                    let looks = first::looks(form, light, changed, list, |_| Some([64, 64]));
                    let looks = looks.unwrap_or_else(|e| panic!("{volume} {name}: {e}"));
                    for vertex in &looks.vertices {
                        for i in 0..3 {
                            let [low, high] = looks.bounds.map(|corner| corner[i]);
                            assert!(
                                (low - 0.1..=high + 0.1).contains(&vertex.position[i]),
                                "{name}"
                            );
                        }
                    }
                    let mut results = results.lock().unwrap();
                    results[0] += 1;
                    results[2] = results[2].max(looks.lights.len() as u32);
                }
            });
        }
    });
    println!(
        "{:?} read, without all files, most sheets",
        results.into_inner().unwrap()
    );
}

/// Pictures of a mission, also saved in `target/pictures` for a person.
fn shoot(viewer: &mut viewer::Viewer, name: &str) -> crate::draw::Picture {
    use crate::draw::Game;
    let feed = viewer.frame(0., [960., 600.]);
    // The next picture needs everything again.
    let new = feed.take_new();
    feed.put_back(new.clone());
    let picture = tribes_mac::picture(feed, 960, 600).unwrap();
    feed.put_back(new);
    let mut file = b"P6 960 600 255\n".to_vec();
    let pixels = picture.pixels.as_chunks::<4>().0;
    file.extend(pixels.iter().flat_map(|[r, g, b, _]| [*r, *g, *b]));
    let folder = std::path::Path::new(crate::ROOT).join("target/pictures");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(format!("first-{name}.ppm")), file).unwrap();
    picture
}
fn view(mission: &str) -> viewer::Viewer {
    viewer::Viewer::open(&installed(), &nobody(), mission).unwrap()
}
#[test]
#[ignore = "requires the first game"]
fn all_missions_can_be_seen() {
    let missions = world::missions(&installed(), &nobody()).unwrap();
    assert_eq!(missions.len(), 46);
    let mut warnings = BTreeMap::<String, Vec<&str>>::new();
    let mut without_ground = Vec::new();
    for mission in &missions {
        let mut vm = begin(mission);
        if vm.host.all(&["SimTerrain"]).next().is_none() {
            without_ground.push(&**mission);
            continue;
        }
        let mut scene = scene::Scene::load(&mut vm).unwrap_or_else(|e| panic!("{mission}: {e}"));
        let (position, _) = scene.start;
        let eye = crate::matrix::Transform {
            position,
            rotation: crate::matrix::IDENTITY,
        };
        scene.draw(eye, [960., 600.]);
        assert!(scene.feed.draws.len() > 30, "{mission}");
        for (level, line) in &vm.console {
            if *level != crate::vm::Level::Info {
                warnings.entry(line.clone()).or_default().push(mission);
            }
        }
    }
    println!("without ground: {without_ground:?}");
    for (line, missions) in warnings {
        println!("{line} {missions:?}");
    }
}
#[test]
#[ignore = "requires the first game"]
fn the_camera_flies_where_the_mouse_looks() {
    use crate::draw::{Event, Game, Kind};
    let mut viewer = view("Raindance");
    let start = [0., 0., 500.];
    let mut fly = |x: f32, y: f32| {
        viewer.place(start, [0.; 2]);
        let pixels = std::f32::consts::FRAC_PI_4 / viewer::TURN;
        let event = |kind, name, down| Event {
            kind,
            name,
            code: 1,
            down,
            modifiers: 0,
            x: x * pixels,
            y: y * pixels,
        };
        let key = |down| event(Kind::Key, "w", down);
        viewer.event(event(Kind::Motion, "", 0));
        viewer.event(key(1));
        viewer.frame(1., [960., 600.]);
        viewer.event(key(0));
        let to = viewer.position();
        std::array::from_fn::<_, 3, _>(|i| (to[i] - start[i]).round() as i32)
    };
    // North, then to the right and up.
    assert_eq!(fly(0., 0.), [0, 30, 0]);
    assert_eq!(fly(1., 0.), [21, 21, 0]);
    assert_eq!(fly(0., -1.), [0, 21, 21]);
}
#[test]
#[ignore = "requires the first game"]
fn a_mission_can_be_seen() {
    let mut raindance = view("Raindance");
    shoot(&mut raindance, "raindance");
    // The base from outside, and a hall inside of it.
    raindance.place([-190., 110., 75.], [-2.5, -0.4]);
    assert!(raindance.warnings.is_empty(), "{:?}", raindance.warnings);
    shoot(&mut raindance, "raindance-base");
    raindance.place([-256.2, -14., 16.], [0., 0.]);
    shoot(&mut raindance, "raindance-generator");
    shoot(&mut view("DangerousCrossing"), "bridge");
    shoot(&mut view("Snowblind"), "snowblind");
    shoot(&mut view("Stonehenge"), "stonehenge");
}

/// The light in the files was computed from the same sun as the mission's, so it
/// shows which way the rows run and which part is which colour.
#[test]
#[ignore = "requires the first game"]
fn the_ground_has_the_light_of_the_sun() {
    use ground::{CORNERS, EDGE};
    let game = installed();
    let mut totals = BTreeMap::<String, (f32, u32)>::new();
    for mission in world::missions(&game, &nobody()).unwrap() {
        let vm = begin(&mission);
        let world = &vm.host;
        let (Some(sun), Some(land)) = (
            world.all(&["Planet"]).next(),
            world.all(&["SimTerrain"]).next(),
        ) else {
            continue;
        };
        let list = world.text(land, "tedFileName");
        let block = list.to_ascii_lowercase().replace(".dtf", "#0.dtb");
        let (Ok(list), Ok(block)) = (vm.files.read(list), vm.files.read(&block)) else {
            println!("{mission} has no ground");
            continue;
        };
        let ground = ground::read(&list, &block).unwrap();
        let turn = (world.number(sun, "azimuth") + 90.).to_radians();
        let up = world.number(sun, "incidence").to_radians();
        let to = [turn.cos() * up.cos(), turn.sin() * up.cos(), up.sin()];
        let [bright, dim]: [[f32; 3]; 2] = ["intensity", "ambient"].map(|f| world.floats(sun, f));
        let colored = (0..3).any(|i| (bright[i] - bright[0]).abs() > 0.05);
        for (rows, flip) in [("south first", 1.), ("north first", -1.)] {
            for (order, name) in [([0, 1, 2], "red first"), ([2, 1, 0], "blue first")] {
                let mut wrong = 0.;
                for i in (0..EDGE * EDGE).step_by(7) {
                    let (x, y) = (1 + i % (EDGE - 1), 1 + i / EDGE % (EDGE - 1));
                    let at = |x: usize, y: usize| ground.heights[y * CORNERS + x];
                    let rise = [
                        at(x - 1, y) - at(x + 1, y),
                        (at(x, y - 1) - at(x, y + 1)) * flip,
                        16.,
                    ];
                    let long = rise.iter().map(|n| n * n).sum::<f32>().sqrt();
                    let faces = (0..3).map(|i| rise[i] * to[i]).sum::<f32>() / long;
                    for c in 0..3 {
                        let wanted = (dim[c] + bright[c] * faces.max(0.)).min(1.);
                        let found = f32::from(ground.light[y * CORNERS + x][order[c]]) / 255.;
                        wrong += (wanted - found).abs();
                    }
                }
                let key = format!(
                    "{rows}, {name}{}",
                    if colored { ", coloured sun" } else { "" }
                );
                let total = totals.entry(key).or_default();
                total.0 += wrong / (EDGE * EDGE / 7 * 3) as f32;
                total.1 += 1;
            }
        }
    }
    let off = |key: &str| {
        let (wrong, count) = totals[key];
        wrong / count as f32
    };
    // The rest are shadows, which this leaves out.
    assert!(off("south first, red first") < 0.06);
    assert!(off("north first, red first") > 0.1);
    let [red, blue] =
        ["red", "blue"].map(|c| off(&format!("south first, {c} first, coloured sun")));
    assert!(red < blue * 0.9, "{red} {blue}");
}

/// Stations and generators stand on the floor of buildings that are turned the
/// right way.
#[test]
#[ignore = "requires the first game"]
fn stations_stand_on_floors() {
    use crate::{
        interior::first,
        matrix::{self, Transform},
        vm::Objects,
    };
    let game = installed();
    let mut stands = [0u32; 2];
    let mut total = 0;
    for mission in world::missions(&game, &nobody()).unwrap() {
        let vm = begin(&mission);
        let world = &vm.host;
        let mut forms = BTreeMap::new();
        for id in world.all(&["InteriorShape"]) {
            let file = world.text(id, "fileName").to_ascii_lowercase();
            let read = || {
                let index = first::index(&vm.files.read(&file)?)?;
                let form = vm.files.read(&index.form)?;
                let light = vm.files.read(&index.whole_light)?;
                let list = vm.files.read(&index.materials)?;
                first::looks(&form, &light, None, &list, |_| None)
            };
            forms.entry(file.clone()).or_insert_with(|| read().ok());
        }
        for id in world.all(&["StaticShape"]) {
            let data = world.find(world.text(id, "dataBlock"));
            let shape = data.map_or("", |data| world.text(data, "shapeFile"));
            if !["generator", "inventory_sta", "ammounit", "cmdpnl"].contains(&shape) {
                continue;
            }
            let at: [f32; 3] = world.floats(id, "position");
            let mut found = [false; 2];
            for id in world.all(&["InteriorShape"]) {
                let file = world.text(id, "fileName").to_ascii_lowercase();
                let Some(looks) = &forms[&file] else { continue };
                let turn: [f32; 3] = world.floats(id, "rotation");
                let half = (turn[2] / std::f32::consts::PI).rem_euclid(1.);
                // Half a turn is the same in both directions.
                if !(0.05..0.95).contains(&half) {
                    continue;
                }
                for (i, sign) in [1., -1.].into_iter().enumerate() {
                    let place = Transform {
                        position: world.floats(id, "position"),
                        rotation: matrix::from_euler(turn.map(|n| n * sign)),
                    };
                    let [x, y, z] = place.inverse().point(at);
                    let triangles = looks.vertices.as_chunks::<3>().0;
                    found[i] |= triangles.iter().any(|t| {
                        let [a, b, c] = t.map(|corner| corner.position);
                        let side = |p: [f32; 3], q: [f32; 3]| {
                            (q[0] - p[0]) * (y - p[1]) - (q[1] - p[1]) * (x - p[0])
                        };
                        let sides = [side(a, b), side(b, c), side(c, a)];
                        let inside =
                            sides.iter().all(|s| *s >= 0.) || sides.iter().all(|s| *s <= 0.);
                        let level = (a[2] - b[2]).abs() < 0.01 && (a[2] - c[2]).abs() < 0.01;
                        inside && level && (a[2] - z).abs() < 0.3
                    });
                }
            }
            total += u32::from(found[0] || found[1]);
            stands[0] += u32::from(found[0]);
            stands[1] += u32::from(found[1]);
        }
    }
    println!("{stands:?} of {total} stand on a floor, for both ways to turn");
    assert!(stands[0] > stands[1] * 2, "{stands:?}");
}

#[test]
#[ignore = "requires the first game"]
fn shapes_can_be_seen() {
    let mut vm = begin("Raindance");
    let names = [
        "larmor",
        "marmor",
        "harmor",
        "lfemale",
        "flyer",
        "hover_apc",
        "chaingun",
        "disc",
        "flag",
        "generator",
        "tree1",
        "mortar",
        "chainturret",
        "indoorgun",
        "paintgun",
        "repairgun",
        "shotgun",
        "rocket",
    ];
    let mut source = String::new();
    // Rows of six in the air, each as far away as it is large.
    for (i, name) in names.iter().enumerate() {
        let bytes = vm.files.read(&format!("{name}.dts")).unwrap();
        let model = crate::model::Model::read(&bytes).unwrap();
        let away = model.radius * 7.;
        let [x, y, z] = model.center;
        let across = (i % 6) as f32 * 0.33 - 0.82;
        let up = 0.33 - (i / 6) as f32 * 0.33;
        let (east, north, height) = (across * away - x, away - y, 1000. + up * away - z);
        source += &format!(
            "StaticShapeData Look{i} {{ shapeFile = \"{name}\"; }};
             instant StaticShape a {{ dataBlock = Look{i}; rotation = \"0 0 2.6\";
                                     position = \"{east} {north} {height}\"; }};"
        );
    }
    vm.eval_text(&source);
    let mut viewer = viewer::Viewer::new(vm).unwrap();
    assert!(viewer.warnings.is_empty(), "{:?}", viewer.warnings);
    viewer.place([0., 0., 1000.], [0.; 2]);
    shoot(&mut viewer, "shapes");
}

/// Walks that the original program made, tick by tick, in an emulator. Each
/// starts with a line `walk PLACE BUILDING TURN ARMOR POSITION SPEED TURNED`.
/// Every other line is a number of equal ticks with what the player wants, and
/// where that led to. The numbers were made by the first game itself; the file
/// holds nothing else of it.
#[test]
#[ignore = "requires the first game"]
fn players_move_as_in_the_original() {
    use crate::matrix::{self, numbers, Transform};
    use crate::vm::Objects;
    use collision::{Form, Solids, Thing};
    use player::{Armor, Move, Player};
    let text = match std::env::var("WALKS") {
        Ok(file) => std::fs::read_to_string(file).unwrap(),
        Err(_) => include_str!("walks.txt").into(),
    };
    let vm = server::start(&installed(), &nobody(), "Raindance").unwrap();
    let volumes = volumes();
    let mut results = BTreeMap::<&str, [u32; 2]>::new();
    for walk in text.split("walk ").skip(1) {
        let mut lines = walk.lines();
        let words: Vec<&str> = lines.next().unwrap().splitn(5, ' ').collect();
        let [place, building, turned, armor, start] = words[..] else {
            panic!("{words:?}")
        };
        let height = |x: usize, y: usize| match place {
            "flat" => 10.,
            "hills" => ((x * x + 3 * y * y + x * y) % 17) as f32 * 0.35,
            "steep" => ((x * 7 + y * 13) % 11) as f32,
            _ => -10_000.,
        };
        let corners = (0..ground::CORNERS).flat_map(|y| (0..ground::CORNERS).map(move |x| (x, y)));
        let ground = ground::Ground {
            materials: String::new(),
            square: 8.,
            heights: corners.map(|(x, y)| height(x, y)).collect(),
            squares: vec![ground::Square::default(); ground::EDGE * ground::EDGE],
            light: Vec::new(),
        };
        let form = volumes.values().find_map(|files| files.get(building));
        let thing = form.map(|bytes| {
            let at = Transform {
                position: [100., 100., 50.],
                rotation: matrix::from_euler([0., 0., turned.parse().unwrap()]),
            };
            let walls = crate::interior::first::walls(bytes).unwrap();
            Thing::new(at, Form::Walls(walls).into())
        });
        let solids = Solids {
            corner: [0.; 3],
            ground,
            things: thing.into_iter().collect(),
        };
        let armor = Armor::read(&vm.host, vm.host.find(armor).unwrap());
        let [x, y, z, vx, vy, vz, left] = numbers(start);
        let mut player = Player::new([x, y, z], &armor);
        player.velocity = [vx, vy, vz];
        player.turned = [left, 0.];
        player.energy = 60.;
        player.recharge = 8.;
        let result = results.entry(place).or_default();
        result[1] += 1;
        let mut same = true;
        for (i, line) in lines.enumerate() {
            let (wish, expected) = line.split_once(" = ").unwrap();
            let [count, side, ahead, left, jet, jump, crouch] = numbers(wish);
            let wish = Move {
                way: [side, ahead],
                turn: [left, 0.],
                jet: jet > 0.,
                jump: jump > 0.,
                crouch: crouch > 0.,
            };
            for _ in 0..count as u32 {
                player.tick(&wish, &armor, &solids, [0., 0., -20.]);
            }
            let expected: [f32; 8] = numbers(expected);
            let [x, y, z] = player.position;
            let [vx, vy, vz] = player.velocity;
            let contact = f32::from(u8::from(player.has_contact));
            let found = [x, y, z, vx, vy, vz, player.energy, contact];
            let off = |i: usize| (found[i] - expected[i]).abs();
            if (0..8).any(|i| off(i) > 0.001) {
                if std::env::var("WALKS").is_ok() {
                    println!("{} line {i}\n  {found:?}\n  {expected:?}", words.join(" "));
                }
                same = false;
                break;
            }
        }
        result[0] += u32::from(same);
    }
    println!("same as the original: {results:?}");
    assert!(results.values().all(|[same, all]| same == all));
}

/// Each line has a triangle in sixteenths of a metre and the middle of a ball,
/// and what the original program says: where the triangle faces and how far it
/// is, or nothing if they don't touch.
#[test]
fn a_ball_touches_triangles_as_in_the_original() {
    use crate::matrix::numbers;
    let mut touched = 0;
    for line in include_str!("balls.txt").lines() {
        let (case, expected) = line.split_once(" =").unwrap();
        let [ax, ay, az, bx, by, bz, cx, cy, cz, x, y, z] = numbers(case);
        let triangle = [[ax, ay, az], [bx, by, bz], [cx, cy, cz]];
        let triangle = triangle.map(|corner| corner.map(|n: f32| n / 16.));
        let found = collision::ball(&triangle, [x, y, z], 1.15);
        assert_eq!(found.is_some(), !expected.trim().is_empty(), "{line}");
        if let Some(([x, y, z], distance)) = found {
            let expected: [f32; 4] = numbers(expected);
            let same = |(a, b): (f32, f32)| (a - b).abs() < 1e-4;
            let found = [x, y, z, distance];
            assert!(
                found.into_iter().zip(expected).all(same),
                "{line} {found:?}"
            );
            touched += 1;
        }
    }
    println!("{touched} touch");
}

/// Players who start at any place that the missions have for this land on
/// something, and nobody falls through the ground.
#[test]
#[ignore = "requires the first game"]
fn players_land_where_they_start() {
    let missions = world::missions(&installed(), &nobody()).unwrap();
    let test = |mission: &String| {
        let mut vm = begin(mission);
        vm.host.all(&["SimTerrain"]).next()?;
        let markers = vm.host.all(&["Marker"]);
        let starts = markers.filter(|id| {
            let data = vm.host.text(*id, "dataBlock");
            data.eq_ignore_ascii_case("DropPointMarker")
        });
        let starts: Vec<[f32; 3]> = starts.map(|id| vm.host.floats(id, "position")).collect();
        let mut walker = walker::Walker::new(&mut vm, [0.; 3]).unwrap();
        assert_eq!(walker.player.recharge, 8., "{mission}");
        let mut lines = Vec::new();
        for start in &starts {
            walker.place(*start);
            // Some fall for a long time, and some slide down a slope then.
            let mut stood = 0;
            for _ in 0..400 {
                walker.walk(player::TICK, &player::Move::default(), [0.; 2]);
                stood += u32::from(walker.player.has_contact);
                if stood == 20 {
                    break;
                }
            }
            // Some bases are below the ground.
            let is_below = |[x, y, z]: [f32; 3]| {
                let ground = walker.solids.ground([x, y]);
                ground.is_some_and(|(height, _)| z < height - 0.5)
            };
            let end = walker.player.position;
            if stood < 20 || is_below(end) && !is_below(*start) {
                lines.push(format!("{mission} {start:?} {end:?} {stood}"));
            }
        }
        Some((starts.len(), lines))
    };
    let results = std::thread::scope(|scope| {
        let threads = missions.chunks(missions.len().div_ceil(8));
        let threads = threads.map(|part| scope.spawn(|| part.iter().filter_map(test).collect()));
        let threads: Vec<std::thread::ScopedJoinHandle<Vec<_>>> = threads.collect();
        let results = threads
            .into_iter()
            .flat_map(|thread| thread.join().unwrap());
        results.collect::<Vec<_>>()
    });
    let all: usize = results.iter().map(|(count, _)| count).sum();
    let bad: Vec<_> = results.into_iter().flat_map(|(_, lines)| lines).collect();
    println!("{all} starts");
    assert!(all > 2000 && bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
#[ignore = "requires the first game"]
fn a_player_walks_and_jets_in_the_window() {
    use crate::draw::{Event, Game, Kind};
    let mut viewer = view("Raindance");
    let event = |kind, name, code, down| Event {
        kind,
        name,
        code,
        down,
        modifiers: 0,
        x: 0.,
        y: 0.,
    };
    let run = |viewer: &mut viewer::Viewer, seconds: f64| {
        for _ in 0..(seconds * 120.) as u32 {
            viewer.frame(1. / 120., [960., 600.]);
        }
        viewer.position()
    };
    let start = run(&mut viewer, 6.);
    assert_eq!(run(&mut viewer, 1.), start, "stands still");
    viewer.event(event(Kind::Key, "w", 0, 1));
    let walked = run(&mut viewer, 1.);
    let far = (0..2).map(|i| (walked[i] - start[i]).powi(2)).sum::<f32>();
    assert!((4. ..12.).contains(&far.sqrt()), "{start:?} {walked:?}");
    // With a way to go, the jet mostly pushes there.
    viewer.event(event(Kind::Key, "w", 0, 0));
    viewer.event(event(Kind::Button, "", 1, 1));
    let risen = run(&mut viewer, 1.);
    assert!(risen[2] > walked[2] + 1.5, "{walked:?} {risen:?}");
    // Once flying, nothing pulls down any more.
    viewer.event(event(Kind::Focus, "", 0, 0));
    viewer.event(event(Kind::Key, "f", 0, 1));
    let flying = viewer.position();
    assert_eq!(run(&mut viewer, 1.), flying);
}

/// Functions that later parts bring: moving things, bots, and a few more.
const NOT_YET: [&str; 17] = [
    "ai::callwithid",
    "ai::directivetarget",
    "ai::directivetargetlaser",
    "ai::directivewaypoint",
    "ai::getid",
    "ai::setvar",
    "ai::spawn",
    "control::getvisible",
    "control::setvisible",
    "gamebase::playsound",
    "gamebase::startfadeout",
    "gamebase::throw",
    "issuecommand",
    "moveable::getposition",
    "moveable::getwaypointcount",
    "moveable::movetowaypoint",
    "player::applyimpulse",
];
/// Two players join, spawn and get their things. One of them dies and comes
/// back, the next mission starts, and one leaves. All by the game's scripts.
fn play_a_little(mission: &str) {
    let mut vm = begin(mission);
    let carries = |vm: &mut Vm<world::World>, client: u32, item: &str| {
        let args = [client.to_string().into(), item.into()];
        vm.call_in("Player", "getItemCount", &args).to_string()
    };
    let body = |vm: &Vm<world::World>, client| {
        let client = vm.host.server.client_by_id(client).unwrap();
        client.owned.unwrap_or_else(|| panic!("{mission}: no body"))
    };
    let clients = ["One", "Two"].map(|name| {
        let person = client::Person {
            name: name.into(),
            ..client::Person::default()
        };
        client::join(&mut vm, person)
    });
    let is_training = mission.starts_with(|c: char| c.is_ascii_digit());
    // The countdown takes 20 seconds.
    server::advance(&mut vm, 21.);
    for client in clients {
        client::watcher_fires(&mut vm, client, false);
        // Training missions have rules of their own, and so has deathmatch.
        if is_training {
            body(&vm, client);
            continue;
        }
        assert_eq!(carries(&mut vm, client, "Blaster"), "1", "{mission}");
        let is_deathmatch = vm.has_in("DM", "checkMissionObjectives");
        let more = if is_deathmatch {
            ["0"; 3]
        } else {
            ["1", "100", "15"]
        };
        for (item, count) in ["Chaingun", "BulletAmmo", "DiscAmmo"].iter().zip(more) {
            assert_eq!(carries(&mut vm, client, item), count, "{mission}: {item}");
        }
    }
    let first = body(&vm, clients[0]);
    client::remote(&mut vm, clients[0], "Kill", &[]);
    server::advance(&mut vm, 5.);
    client::watcher_fires(&mut vm, clients[0], false);
    // A training mission can have one drop point, where the other one stands.
    if !is_training {
        assert_ne!(body(&vm, clients[0]), first, "{mission}");
    }
    vm.call_in("Server", "nextMission", &["".into()]);
    server::advance(&mut vm, 20.);
    assert!(vm.host.object("MissionGroup").is_some(), "{mission}");
    client::leave(&mut vm, clients[1]);
    let unknown: Vec<_> = vm
        .missing
        .keys()
        .filter(|name| !NOT_YET.contains(&&***name))
        .collect();
    assert!(unknown.is_empty(), "{mission}: {unknown:?}");
}
#[test]
#[ignore = "requires the first game"]
fn players_join_every_mission() {
    let missions = world::missions(&installed(), &nobody()).unwrap();
    assert_eq!(missions.len(), 46);
    std::thread::scope(|scope| {
        for part in missions.chunks(missions.len().div_ceil(8)) {
            scope.spawn(|| part.iter().for_each(|mission| play_a_little(mission)));
        }
    });
}
