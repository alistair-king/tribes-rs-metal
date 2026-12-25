//! Particles, explosions and shots, counted and saved as pictures.
use super::{
    play::{join, join_on, ticks, ME},
    scene::shoot,
};
use crate::engine::{
    sim::{scene::Scene, Sim},
    vm::{number::to_float, Vm},
};

const SECONDS: f32 = 0.032;

/// Play some ticks and draw after each. The result is the most there was of
/// particles, explosions, rings and pieces.
fn watch(vm: &mut Vm<Sim>, scene: &mut Scene, count: u32) -> [usize; 4] {
    let mut most = [0; 4];
    for _ in 0..count {
        scene.remember(vm);
        ticks(vm, 1);
        scene.draw(vm, 1., [960., 600.], SECONDS);
        for (most, now) in most.iter_mut().zip(scene.effect_counts()) {
            *most = (*most).max(now);
        }
    }
    most
}

#[test]
#[ignore = "requires the local installer"]
fn weapons_leave_traces() {
    let (mut vm, _user) = join("traces");
    let mut scene = Scene::default();
    // Look a little down, at the snow in front.
    vm.eval_text(&format!(
        "$me = {ME}; $me.setInventory(EnergyPack, 1); $mvPitch = 0.12;"
    ));
    watch(&mut vm, &mut scene, 2);
    let mut seen = Vec::new();
    for (weapon, early, late) in [
        ("Disc", 4, 16),
        ("Plasma", 6, 14),
        ("Chaingun", 26, 10),
        ("GrenadeLauncher", 12, 60),
        ("Mortar", 14, 30),
        ("Blaster", 5, 10),
        ("SniperRifle", 3, 12),
        ("MissileLauncher", 14, 30),
        ("TargetingLaser", 6, 4),
    ] {
        let armor = match weapon {
            "Mortar" | "MissileLauncher" => "Heavy",
            _ => "Light",
        };
        vm.eval_text(&format!(
            "$me.setArmor({armor}); $me.setInventory({weapon}, 1); $me.setInventory({weapon}Ammo, 10);
             $me.setInventory(Beacon, 1); $me.setEnergyLevel(60); $me.use({weapon});"
        ));
        watch(&mut vm, &mut scene, 60);
        vm.input("mouse", "button0", 1.);
        let first = watch(&mut vm, &mut scene, early);
        shoot(&mut scene, &mut vm, 0., &format!("shot-{weapon}-1"));
        vm.input("mouse", "button0", 0.);
        let then = watch(&mut vm, &mut scene, late);
        shoot(&mut scene, &mut vm, 0., &format!("shot-{weapon}-2"));
        let rest = watch(&mut vm, &mut scene, 60);
        let most: [usize; 4] = std::array::from_fn(|i| first[i].max(then[i]).max(rest[i]));
        eprintln!(
            "{weapon}: {most:?}, {}",
            vm.eval_text("return $me.getDamageLevel();")
        );
        seen.push(most);
        vm.eval_text("$me.setDamageLevel(0);");
    }
    // All but the lasers explode.
    assert!(
        seen.iter().filter(|most| most[1] > 0).count() >= 6,
        "{seen:?}"
    );
}

/// Put a camera somewhere above the ground at the player and look along a way.
const WATCH: &str = "
    function lookFrom(%up, %turn) {
        %at = getWords($me.getPosition(), 0, 1);
        %hit = containerRayCast(%at SPC 2000, %at SPC -500, $TypeMasks::TerrainObjectType);
        %z = getWord(%hit, 3) + %up;
        $c = LocalClientConnection.camera;
        $c.setFlyMode();
        $c.setTransform(%at SPC %z SPC %turn);
        LocalClientConnection.setControlObject($c);
    }";

#[test]
#[ignore = "requires the local installer"]
fn drops_fall_outdoors() {
    let (mut vm, _user) = join_on("rain", "Quagmire");
    let mut scene = Scene::default();
    vm.eval_text(&format!("$me = {ME}; {WATCH}"));
    vm.eval_text("lookFrom(40, \"0 0 1 0\");");
    watch(&mut vm, &mut scene, 40);
    let drops = scene.drops();
    assert!(drops > 1000, "{drops}");
    shoot(&mut scene, &mut vm, 0., "rain");
    // The storm fades within a second.
    let rain = vm.first_of("Precipitation").unwrap();
    vm.eval_text(&format!("{rain}.stormPrecipitation(0, 1);"));
    watch(&mut vm, &mut scene, 16);
    let fewer = scene.drops();
    assert!(fewer > 0 && fewer < drops, "{fewer}");
    watch(&mut vm, &mut scene, 20);
    assert_eq!(scene.drops(), 0);
}

#[test]
#[ignore = "requires the local installer"]
fn lightning_strikes_and_hurts() {
    let (mut vm, _user) = join("lightning");
    let mut scene = Scene::default();
    vm.eval_text(&format!(
        "$me = {ME}; {WATCH}
         $storm = new Lightning() {{
             dataBlock = DefaultStorm; position = $me.getPosition(); scale = \"400 400 900\";
             strikesPerMinute = 0; strikeWidth = 5; strikeRadius = 50; boltStartRadius = 20;
             color = \"1 1 1 1\"; fadeColor = \"0.1 0.1 1 1\";
         }};"
    ));
    let hurt = |vm: &mut Vm<Sim>| to_float(&vm.eval_text("return $me.getDamageLevel();"));
    assert_eq!(hurt(&mut vm), 0.);
    vm.eval_text("$storm.strikeObject($me);");
    assert!(hurt(&mut vm) > 0.);
    vm.eval_text("lookFrom(60, \"0 0 1 0\");");
    watch(&mut vm, &mut scene, 2);
    for _ in 0..12 {
        vm.eval_text("$storm.strikeRandomPoint();");
    }
    watch(&mut vm, &mut scene, 3);
    shoot(&mut scene, &mut vm, 0., "lightning");
    watch(&mut vm, &mut scene, 30);
    assert!(vm.host.weather.bolts.is_empty());
    // By itself, once a second.
    vm.eval_text("$storm.strikesPerMinute = 60;");
    watch(&mut vm, &mut scene, 40);
    assert_eq!(vm.host.weather.bolts.len(), 1);
}

#[test]
#[ignore = "requires the local installer"]
fn rocks_fall_from_the_sky() {
    let (mut vm, _user) = join("rocks");
    let mut scene = Scene::default();
    vm.eval_text(&format!(
        "$me = {ME}; {WATCH}
         $rocks = new FireballAtmosphere() {{
             dataBlock = Fireball; position = $me.getPosition();
             dropRadius = 150; dropsPerMinute = 600; minDropAngle = 0; maxDropAngle = 10;
             startVelocity = 300; dropHeight = 400; dropDir = \"0.2 0.2 -0.95\";
         }};
         lookFrom(80, \"0 0 1 0\");"
    ));
    let most = watch(&mut vm, &mut scene, 50);
    shoot(&mut scene, &mut vm, 0., "rocks");
    // Smoke, blasts and the rocks themselves.
    assert!(most[0] > 100 && most[1] > 0 && most[3] > 0, "{most:?}");
}
