//! Pictures of real matches, drawn without a window. They are also saved in
//! `target/pictures`, so that a person can look at them.
use super::play::{join, ticks};
use crate::engine::{
    draw,
    sim::{scene::Scene, Sim},
    vm::Vm,
};

const SIZE: [u32; 2] = [960, 600];

fn picture(vm: &mut Vm<Sim>, name: &str) -> draw::Picture {
    let mut scene = Scene::default();
    scene.draw(vm, 1., SIZE.map(|n| n as f32), 0.);
    let picture = draw::picture(&mut scene.feed, SIZE[0], SIZE[1]).unwrap();
    let folder = std::path::Path::new("target/pictures");
    std::fs::create_dir_all(folder).unwrap();
    let mut file = format!("P6 {} {} 255\n", SIZE[0], SIZE[1]).into_bytes();
    let pixels = picture.pixels.as_chunks::<4>().0;
    file.extend(pixels.iter().flat_map(|[r, g, b, _]| [*r, *g, *b]));
    std::fs::write(folder.join(format!("{name}.ppm")), file).unwrap();
    picture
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
