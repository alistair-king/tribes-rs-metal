//! Pictures of real matches, drawn without a window. They are also saved in
//! `target/pictures`, so that a person can look at them.
use super::play::{join, ticks};
use crate::{
    draw,
    sim::{scene::Scene, Sim},
    vm::Vm,
};

use std::sync::{LazyLock, Mutex, PoisonError};
use tribes_gpu::Still;

const SIZE: [u32; 2] = [960, 600];
/// How far two renderers may differ in a colour.
const ROUNDING: u8 = 3;

pub(super) fn picture(vm: &mut Vm<Sim>, name: &str) -> draw::Picture {
    // After a second everything has opened.
    shoot(&mut Scene::default(), vm, 1., name)
}
/// Draw what comes some seconds after the last picture.
pub(super) fn shoot(
    scene: &mut Scene,
    vm: &mut Vm<Sim>,
    seconds: f32,
    name: &str,
) -> draw::Picture {
    scene.reload();
    scene.draw(vm, 1., SIZE.map(|n| n as f32), seconds);
    let new = scene.feed.take_new();
    scene.feed.put_back(new.clone());
    let picture = tribes_mac::picture(&mut scene.feed, SIZE[0], SIZE[1]).unwrap();
    save(&picture, "pictures", name);
    // The browser's renderer has to draw the same, and nothing see-through, or
    // the page shows. Tests take turns with it.
    static GPU: LazyLock<Mutex<Still>> = LazyLock::new(|| Mutex::new(Still::new().unwrap()));
    let gpu = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let other = gpu.picture(&scene.feed, new, SIZE).unwrap();
    drop(gpu);
    save(&other, "pictures-gpu", name);
    let pairs = picture.pixels.iter().zip(&other.pixels);
    let worst = pairs.map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    assert!(worst <= ROUNDING, "{name}: {worst} of 255 off");
    picture
}
fn save(picture: &draw::Picture, folder: &str, name: &str) {
    let folder = std::path::Path::new(crate::ROOT)
        .join("target")
        .join(folder);
    std::fs::create_dir_all(&folder).unwrap();
    let mut file = format!("P6 {} {} 255\n", picture.width, picture.height).into_bytes();
    let pixels = picture.pixels.as_chunks::<4>().0;
    file.extend(pixels.iter().flat_map(|[r, g, b, _]| [*r, *g, *b]));
    std::fs::write(folder.join(format!("{name}.ppm")), file).unwrap();
}
/// How many different colours a part of the picture has.
fn colours(picture: &draw::Picture, rows: std::ops::Range<u32>) -> usize {
    let width = picture.width as usize * 4;
    let rows = rows.start as usize * width..rows.end as usize * width;
    let pixels = picture.pixels[rows].as_chunks::<4>().0;
    let set: std::collections::HashSet<_> = pixels.iter().map(|p| p.map(|n| n / 8)).collect();
    set.len()
}

#[test]
#[ignore = "requires the local installer"]
fn a_match_is_visible() {
    let (mut vm, _user) = join("visible");
    let first = picture(&mut vm, "first-person");
    // Ground below and sky or buildings above.
    let [_, height] = SIZE;
    assert!(colours(&first, height / 2..height) > 50);
    vm.eval_text("$firstPerson = false;");
    let outside = picture(&mut vm, "third-person");
    assert!(outside.pixels != first.pixels);
    // From the side, a few metres away.
    vm.eval_text(
        "$p = LocalClientConnection.player; $c = LocalClientConnection.camera;
         $c.setFlyMode();
         $c.setTransform(vectorAdd($p.position, \"0 -6 2\") SPC \"1 0 0 0.1\");
         LocalClientConnection.setControlObject($c);",
    );
    ticks(&mut vm, 1);
    picture(&mut vm, "player");
    vm.eval_text("$d = nameToID(\"MissionGroup/ObserverDropPoints\").getObject(0); $c.setTransform($d.getTransform());");
    ticks(&mut vm, 1);
    picture(&mut vm, "outside");
}
/// The field at the bottom of a shaft in the second base.
#[test]
#[ignore = "requires the local installer"]
fn a_field_is_visible_while_it_is_closed() {
    let (mut vm, _user) = join("field-visible");
    vm.eval_text(
        "function look(%group) {
            for (%i = 0; %i < %group.getCount(); %i++) {
               %o = %group.getObject(%i);
               if (%o.getClassName() $= SimGroup) look(%o);
               else if (%o.getClassName() $= ForceFieldBare) $field = %o;
            }
         }
         look(MissionGroup); $c = LocalClientConnection.camera; $c.setFlyMode();
         $c.setTransform(vectorAdd(getBoxCenter($field.getWorldBox()), \"0 -3 3\")
                         SPC \"1 0 0 0.8\");
         LocalClientConnection.setControlObject($c);",
    );
    ticks(&mut vm, 1);
    let closed = picture(&mut vm, "field-closed");
    vm.eval_text("$field.open();");
    ticks(&mut vm, 40);
    let open = picture(&mut vm, "field-open");
    let pairs = closed.pixels.iter().zip(&open.pixels);
    let changed = pairs.filter(|(a, b)| a.abs_diff(**b) > 8).count();
    assert!(changed > closed.pixels.len() / 50, "{changed}");
}
#[test]
#[ignore = "requires the local installer"]
fn water_and_plants_are_visible() {
    for (mission, name) in [("Archipelago", "water"), ("DustToDust", "desert")] {
        let user = super::folder(name);
        let mut vm = super::play::host(&user, mission, &[]);
        super::boot::run(&mut vm, 2000);
        picture(&mut vm, name);
        for (_, line) in vm
            .console
            .iter()
            .filter(|(_, line)| line.contains("textures/"))
        {
            println!("{line}");
        }
    }
}

#[test]
#[ignore = "requires the local installer"]
fn the_camera_keeps_up_with_a_runner() {
    let (mut vm, _user) = join("runner");
    vm.eval_text("$firstPerson = false; $mvForwardAction = 1;");
    ticks(&mut vm, 40);
    let me = vm.eval_text("return LocalClientConnection.player;");
    let me: u32 = me.parse().unwrap();
    let mut scene = Scene::default();
    let (mut last, mut worst, mut way) = (None::<[f32; 3]>, 0_f32, 0.);
    let far = |a: [f32; 3], b: [f32; 3]| {
        let parts = (0..3).map(|i| (a[i] - b[i]).powi(2));
        parts.sum::<f32>().sqrt()
    };
    for _ in 0..30 {
        let from = vm.host.position(me);
        scene.remember(&mut vm);
        vm.tick();
        way += far(from, vm.host.position(me));
        for part in [0., 0.25, 0.5, 0.75] {
            scene.draw(&mut vm, part, SIZE.map(|n| n as f32), 0.008);
            let seen = scene.seen_at(me);
            worst = worst.max(last.map_or(0., |last| far(last, seen)));
            last = Some(seen);
        }
    }
    assert!(way > 5., "it only ran {way} m");
    // The eye bobs a little. A tick of running is about 30 cm.
    assert!(worst < 0.04, "the runner jumps by {worst} m");
}

#[test]
#[ignore = "requires the local installer"]
fn a_body_seen_in_the_menu_still_runs() {
    let user = super::folder("menubody");
    let mut vm = super::play::start(&user, &["-nologin"]);
    let mut scene = Scene::default();
    let mut show = |vm: &mut Vm<Sim>| scene.draw(vm, 1., SIZE.map(|n| n as f32), 0.03);
    vm.eval_text(
        "new GuiPlayerView(View) { extent = \"400 400\"; };
         Canvas.pushDialog(View); View.setModel(\"light_male\", \"beagle\");",
    );
    show(&mut vm);
    vm.eval_text("Canvas.popDialog(View); LaunchGame(\"HOST\");");
    ticks(&mut vm, 10);
    let start = super::interface::number(&mut vm, "GMH_StartGameBtn.getId()");
    super::interface::click(&mut vm, start, None);
    ticks(&mut vm, 200);
    // Always the same place, as some face a wall.
    vm.seed_random(1);
    super::play::press(&mut vm, "mouse", "button0");
    super::play::wait_for_match(&mut vm);
    ticks(&mut vm, 60);
    vm.eval_text("$firstPerson = false; $mvForwardAction = 1;");
    let player = vm.eval_text("return LocalClientConnection.player;");
    let player = player.parse().unwrap();
    assert_eq!(&*vm.shape_file(player), "light_male.dts");
    let (mut low, mut high) = (f32::MAX, f32::MIN);
    for _ in 0..30 {
        ticks(&mut vm, 1);
        show(&mut vm);
        let [_, y, _] = vm.node(player, "Bip01 L Foot").unwrap().position;
        (low, high) = (low.min(y), high.max(y));
    }
    assert!(high - low > 0.5, "the foot moves by {} m", high - low);
}

/// What only the last mission needed has to leave the graphics card.
#[test]
#[ignore = "requires the local installer"]
fn many_missions_need_no_more_memory() {
    let (mut vm, _user) = join("rotation");
    let mut scene = Scene::default();
    let mut kept = Vec::new();
    for mission in [
        "Katabatic",
        "DeathBirdsFly",
        "Katabatic",
        "DeathBirdsFly",
        "Katabatic",
    ] {
        if !kept.is_empty() {
            vm.eval_text(&format!("loadMission({mission}, CTF, false);"));
            crate::boot::run(&mut vm, 20_000);
        }
        assert_eq!(&*vm.global("CurrentMission"), mission);
        let terrain = vm.host.terrain().expect("a terrain");
        let file = vm.host.text(terrain, "terrainFile").to_ascii_lowercase();
        assert!(file.contains(&mission.to_ascii_lowercase()), "{file}");
        // Look around, so that everything near is loaded.
        for turn in 0..4 {
            vm.eval_text(&format!(
                "$c = LocalClientConnection.camera; $c.setTransform(getWords($c.getTransform(), 0, 2) SPC \"0 0 1\" SPC {turn} * 1.57);
                 LocalClientConnection.setControlObject($c);"
            ));
            ticks(&mut vm, 2);
            scene.draw(&mut vm, 1., SIZE.map(|n| n as f32), 0.03);
        }
        let [buffers, pictures] = scene.feed.kept();
        println!(
            "{mission}: {} KB of vertices, {} KB of pictures",
            buffers >> 10,
            pictures >> 10
        );
        kept.push([buffers, pictures]);
    }
    for i in 0..2 {
        let [second, third] = [kept[2][i], kept[4][i]];
        assert!(third < second + (4 << 20), "{kept:?}");
        assert!(kept[3][i] < kept[1][i] + (4 << 20), "{kept:?}");
    }
    // A picture still comes out after numbers were used again.
    let picture = shoot(&mut Scene::default(), &mut vm, 1., "rotation");
    assert!(colours(&picture, 100..500) > 50);
}

/// Missions can share a terrain file and still have other holes or squares.
#[test]
#[ignore = "requires the local installer"]
fn a_terrain_is_drawn_as_its_mission_wants() {
    let (mut vm, _user) = join("holes");
    let mut scene = Scene::default();
    let terrain = vm.host.terrain().unwrap();
    let mut vertices = |vm: &mut Vm<Sim>, change: &str| {
        vm.eval_text(&format!("{terrain}.{change};"));
        scene.draw(vm, 1., SIZE.map(|n| n as f32), 0.03);
        scene.feed.kept()[0]
    };
    // 1000 squares from the first one on.
    let whole = vertices(&mut vm, "emptySquares = \"\"");
    let holes = vertices(&mut vm, &format!("emptySquares = {}", 1000 << 16));
    assert!(holes < whole, "{holes} {whole}");
    assert_eq!(vertices(&mut vm, "emptySquares = \"\""), whole);
    let wide = |scene: &Scene| scene.ground_square();
    assert_eq!(wide(&scene), Some(8.));
    vm.eval_text(&format!("{terrain}.squareSize = 16;"));
    scene.draw(&mut vm, 1., SIZE.map(|n| n as f32), 0.03);
    assert_eq!(wide(&scene), Some(16.));
}

/// Another thread unpacks pictures before they are needed. They must be the
/// same, and the ones that weapons need in play must be among them.
#[test]
#[ignore = "requires the local installer"]
fn pictures_are_ready_before_they_are_needed() {
    let (mut vm, _user) = join("ahead");
    let mut scene = Scene::default();
    let ready = scene.all_ahead(&mut vm);
    let bytes: usize = ready.values().map(|p| p.pixels.len()).sum();
    println!("{} pictures, {} MB", ready.len(), bytes >> 20);
    for part in ["disc", "mortar", "vehicle"] {
        assert!(ready.keys().any(|path| path.contains(part)), "{part}");
    }
    for (path, picture) in ready.iter().step_by(7) {
        let own = crate::picture::read(&vm.files.read(path).unwrap()).unwrap();
        assert!(own.pixels == picture.pixels, "{path}");
    }
}
