//! Particles, explosions and shots, counted and saved as pictures.
use super::{
    play::{join, join_on, ticks, ME},
    scene::shoot,
};
use crate::engine::{
    draw::Picture,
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

/// How much darker or brighter two pictures are, over all pixels.
fn change(a: &Picture, b: &Picture) -> [u64; 2] {
    let pairs = a.pixels.iter().zip(&b.pixels);
    pairs.fold([0; 2], |[darker, brighter], (a, b)| {
        let less = u64::from(a.saturating_sub(*b));
        [darker + less, brighter + u64::from(b.saturating_sub(*a))]
    })
}
/// Look at the player from the side.
const ASIDE: &str = "$c = LocalClientConnection.camera; $c.setFlyMode();
    $c.setTransform(vectorAdd($me.position, \"2 -7 4\") SPC \"1 0 0 0.45\");
    LocalClientConnection.setControlObject($c);";

#[test]
#[ignore = "requires the local installer"]
fn players_cast_shadows() {
    let (mut vm, _user) = join("shadows");
    let mut scene = Scene::default();
    vm.eval_text(&format!("$me = {ME}; {ASIDE}"));
    ticks(&mut vm, 30);
    let mut with = |level: &str| {
        vm.eval_text(&format!("$pref::Shadows = {level};"));
        shoot(&mut scene, &mut vm, 0., &format!("shadow-{level}"))
    };
    let [none, round, outline] = ["0", "0.2", "1"].map(&mut with);
    let [darker, brighter] = change(&none, &round);
    assert!(
        darker > 50_000 && brighter < darker / 50,
        "{darker} {brighter}"
    );
    let [darker, brighter] = change(&none, &outline);
    assert!(
        darker > 50_000 && brighter < darker / 50,
        "{darker} {brighter}"
    );
    assert!(round.pixels != outline.pixels);
}
#[test]
#[ignore = "requires the local installer"]
fn shields_light_up() {
    let (mut vm, _user) = join("shields");
    let mut scene = Scene::default();
    vm.eval_text(&format!("$me = {ME}; {ASIDE}"));
    ticks(&mut vm, 30);
    let before = shoot(&mut scene, &mut vm, 0., "shield-0");
    vm.eval_text("$me.playShieldEffect(\"0 0 1\");");
    let mut brighter = [0.1, 0.1, 0.2].map(|seconds| {
        let name = format!("shield-{seconds}");
        change(&before, &shoot(&mut scene, &mut vm, seconds, &name))[1]
    });
    brighter[2] /= 10;
    eprintln!("{brighter:?}");
    assert!(brighter[0] > 50_000 && brighter[1] > 10_000, "{brighter:?}");
    assert!(brighter[2] < brighter[1] / 10, "{brighter:?}");
}
#[test]
#[ignore = "requires the local installer"]
fn a_hard_landing_shows() {
    let (mut vm, _user) = join("landing");
    vm.eval_text(&format!("$me = {ME}; $me.setVelocity(\"0 0 -60\");"));
    let me = vm.eval_text("return $me.getId();").to_string();
    let me: u32 = me.parse().unwrap();
    let mut seen = Vec::new();
    for _ in 0..400 {
        ticks(&mut vm, 1);
        let animation = &vm.host.shape(me).animation;
        let now = animation.landing();
        if seen.last() != Some(&now) {
            seen.push(now);
        }
    }
    eprintln!("{seen:?}");
    // Down, up again, and then something else.
    let down = seen.iter().position(|now| *now == Some(true));
    let down = down.expect("a landing");
    assert_eq!(seen[down..][..3], [Some(true), Some(false), None]);
}

/// Beacons of both kinds, and where to point a grenade to hit one.
#[test]
#[ignore = "requires the local installer"]
fn beacons_are_marked() {
    let (mut vm, _user) = join("beacons");
    let mut scene = Scene::default();
    vm.eval_text(&format!(
        "$firstPerson = true; $me = {ME};
         $me.setInventory(GrenadeLauncher, 1); $me.setInventory(GrenadeLauncherAmmo, 10);
         $me.use(GrenadeLauncher);"
    ));
    ticks(&mut vm, 60);
    let none = shoot(&mut scene, &mut vm, 0., "beacon-none");
    let mut with = |kind: &str| {
        vm.eval_text(&format!(
            "$b = new BeaconObject() {{ dataBlock = DeployedBeacon; }};
             $b.setTransform(vectorAdd($me.getWorldBoxCenter(),
                 vectorScale($me.getEyeVector(), 12)));
             $b.setTarget($me.team);
             $b.setBeaconType({kind});"
        ));
        let picture = shoot(&mut scene, &mut vm, 0., &format!("beacon-{kind}"));
        vm.eval_text("$b.delete();");
        change(&none, &picture)
    };
    let [enemy, friend] = ["enemy", "friend"].map(&mut with);
    eprintln!("{enemy:?} {friend:?}");
    assert!(enemy != friend && enemy[1] > 1000 && friend[1] > 1000);
}

/// A weapon moves as its states say, and its shots light up what is near.
#[test]
#[ignore = "requires the local installer"]
fn weapons_move_and_shots_give_light() {
    let (mut vm, _user) = join("firing");
    let mut scene = Scene::default();
    vm.eval_text(&format!(
        "$firstPerson = true; $me = {ME};
         $me.setInventory(Chaingun, 1); $me.setInventory(ChaingunAmmo, 100);
         $me.setInventory(Plasma, 1); $me.setInventory(PlasmaAmmo, 10);
         $me.use(Chaingun);"
    ));
    ticks(&mut vm, 60);
    let me = vm.eval_text("return $me.getId();").to_string();
    let me: u32 = me.parse().unwrap();
    let mut barrel = |vm: &mut Vm<Sim>, name: &str| {
        shoot(&mut scene, vm, 0., name);
        let gun = vm.carried(me).into_iter().find(|image| {
            let shape = vm.model(&image.file).unwrap();
            shape.find_sequence("spin").is_some()
        });
        let gun = gun.expect("a chaingun");
        let shape = vm.model(&gun.file).unwrap();
        let named = |name: &str| {
            let number = shape.find_sequence(name)?;
            let found = gun.running.iter().find(|(own, _)| *own == number)?;
            Some(found.1)
        };
        [named("spin"), named("fire"), named("fire_vis")]
    };
    let still = [0, 1].map(|_| {
        ticks(&mut vm, 3);
        barrel(&mut vm, "gun-still")
    });
    assert_eq!(still[0][0], still[1][0]);
    vm.input("mouse", "button0", 1.);
    ticks(&mut vm, 30);
    let fires = [0, 1, 2].map(|i| {
        ticks(&mut vm, 2);
        barrel(&mut vm, &format!("gun-{i}"))
    });
    vm.input("mouse", "button0", 0.);
    eprintln!("{still:?} {fires:?}");
    assert!(fires[0][0] != fires[1][0] && fires[1][0] != fires[2][0]);
    assert!(fires.iter().any(|now| now[2].is_some_and(|at| at > 0.)));

    vm.eval_text("$me.use(Plasma);");
    ticks(&mut vm, 60);
    shoot(&mut scene, &mut vm, 0., "plasma-0");
    vm.input("mouse", "button0", 1.);
    let mut most = 0;
    for i in 1..14 {
        ticks(&mut vm, 1);
        shoot(&mut scene, &mut vm, 0.032, &format!("plasma-{i}"));
        most = most.max(scene.feed_lights());
    }
    assert!(most > 0, "no light");
}

/// Steps on sand leave prints and dust, bullets leave holes, and all of them
/// disappear again.
#[test]
#[ignore = "requires the local installer"]
fn feet_and_bullets_leave_marks() {
    let (mut vm, _user) = join("marks");
    let mut scene = Scene::default();
    vm.eval_text(&format!(
        "$firstPerson = true; $me = {ME};
         $me.setInventory(Chaingun, 1); $me.setInventory(ChaingunAmmo, 100);
         $me.use(Chaingun);"
    ));
    ticks(&mut vm, 60);
    shoot(&mut scene, &mut vm, 0., "holes-0");
    vm.input("mouse", "button0", 1.);
    for _ in 0..60 {
        ticks(&mut vm, 1);
        scene.draw(&mut vm, 1., [640., 400.], 0.032);
    }
    shoot(&mut scene, &mut vm, 0., "holes-1");
    vm.input("mouse", "button0", 0.);
    let holes = scene.mark_count();
    assert!(holes > 2, "{holes}");
    shoot(&mut scene, &mut vm, 6., "holes-2");
    assert_eq!(scene.mark_count(), 0);

    // Out on the ground, where it is flat.
    vm.eval_text(
        "function flat() {
             %from = $me.getPosition();
             %mask = $TypeMasks::TerrainObjectType | $TypeMasks::InteriorObjectType;
             for (%i = 0; %i < 400; %i++) {
                 %x = getWord(%from, 0) + (%i % 20) * 20 - 200;
                 %y = getWord(%from, 1) + mFloor(%i / 20) * 20 - 200;
                 %at = containerRayCast(%x SPC %y SPC 900, %x SPC %y SPC -100, %mask);
                 if (%at && %at.getClassName() $= \"TerrainBlock\" && getWord(%at, 6) > 0.985)
                     return $me.setTransform(getWords(%at, 1, 3) SPC \"0 0 1 0\");
             }
             error(\"no flat ground\");
         }
         flat(); $firstPerson = false;",
    );
    ticks(&mut vm, 60);
    vm.eval_text("$mvForwardAction = 1;");
    for _ in 0..50 {
        scene.draw(&mut vm, 1., [640., 400.], 0.1);
    }
    let before = scene.effect_counts()[0];
    let mut dust = 0;
    for _ in 0..60 {
        ticks(&mut vm, 1);
        scene.draw(&mut vm, 1., [640., 400.], 0.032);
        dust = dust.max(scene.effect_counts()[0]);
    }
    let c = "$c = LocalClientConnection.camera; $c.setFlyMode();
        $c.setTransform(vectorAdd($me.getPosition(), \"0 -3 2\") SPC \"1 0 0 1\");
        LocalClientConnection.setControlObject($c);";
    vm.eval_text(c);
    ticks(&mut vm, 1);
    shoot(&mut scene, &mut vm, 0., "prints");
    eprintln!("{holes} {} {before} {dust}", scene.mark_count());
    assert!(scene.mark_count() > 2 && dust > before + 10);
}
/// What scripts make when a station works.
#[test]
#[ignore = "requires the local installer"]
fn stations_glow_and_alarms_ring() {
    let (mut vm, _user) = join("glow");
    let mut scene = Scene::default();
    vm.eval_text(&format!(
        "$me = {ME};
         function near(%name) {{
             InitContainerRadiusSearch($me.getPosition(), 600, $TypeMasks::StaticShapeObjectType);
             while ((%it = containerSearchNext()) != 0)
                 if (%it.getDataBlock().getName() $= %name) return %it;
             return 0;
         }}
         function look(%it, %off) {{
             $c = LocalClientConnection.camera; $c.setFlyMode();
             $c.setTransform(vectorAdd(%it.getPosition(), %off) SPC \"1 0 0 0.35\");
             LocalClientConnection.setControlObject($c);
         }}"
    ));
    for (name, class, data, off, late) in [
        (
            "StationInventory",
            "StationFXPersonal",
            "PersonalInvFX",
            "0 -5 3",
            15,
        ),
        (
            "StationVehiclePad",
            "StationFXVehicle",
            "VehicleInvFX",
            "0 -26 12",
            125,
        ),
    ] {
        vm.eval_text(&format!("$it = near({name}); look($it, \"{off}\");"));
        assert_ne!(&*vm.eval_text("return $it;"), "0", "{name}");
        ticks(&mut vm, 5);
        let dark = shoot(&mut scene, &mut vm, 0., &format!("{class}-0"));
        vm.eval_text(&format!(
            "$fx = new {class}() {{ dataBlock = {data}; stationObject = $it; }};
             $it.playThread($ActivateThread, \"activate2\");"
        ));
        ticks(&mut vm, 1);
        shoot(&mut scene, &mut vm, 0., "glow-start");
        for _ in 0..late {
            ticks(&mut vm, 1);
            scene.draw(&mut vm, 1., [640., 400.], 0.032);
        }
        let lit = shoot(&mut scene, &mut vm, 0., &format!("{class}-1"));
        let [_, brighter] = change(&dark, &lit);
        eprintln!("{class} {brighter}");
        assert!(brighter > 100_000, "{class} {brighter}");
        // It goes by itself.
        ticks(&mut vm, 200);
        assert_eq!(&*vm.eval_text("return isObject($fx);"), "0");
    }

    vm.eval_text("LocalClientConnection.setControlObject($me); $firstPerson = true;");
    ticks(&mut vm, 5);
    let calm = shoot(&mut scene, &mut vm, 0., "alarm-0");
    // Scripts do this when a base has no power.
    for id in vm.host.placed_of("InteriorInstance") {
        vm.eval_text(&format!("{id}.powerCheck(0);"));
    }
    let alarm = shoot(&mut scene, &mut vm, 0., "alarm-1");
    let [darker, brighter] = change(&calm, &alarm);
    eprintln!("alarm {darker} {brighter}");
    assert!(darker + brighter > 100_000);
}
/// The sun shines into the lens unless something is in front of it.
#[test]
#[ignore = "requires the local installer"]
fn the_sun_flares() {
    let (mut vm, _user) = join("flares");
    let mut scene = Scene::default();
    let sun = vm.first_of("Sun").unwrap();
    vm.eval_text(&format!(
        "$sun = {sun}; $me = {ME}; $c = LocalClientConnection.camera; $c.setFlyMode();
         $c.setTransform(vectorAdd($me.getPosition(), \"0 0 300\") SPC \"1 0 0 0\");
         LocalClientConnection.setControlObject($c);"
    ));
    ticks(&mut vm, 5);
    let toward = "$d = vectorNormalize($sun.direction);
        $yaw = mAtan(-getWord($d, 0), -getWord($d, 1));
        $p = $c.getPosition();
        $c.setTransform($p SPC \"0 0 1\" SPC $yaw);";
    vm.eval_text(toward);
    // The pictures of the usual rings are missing, but there is another one.
    let nothing = shoot(&mut scene, &mut vm, 0., "flare-0");
    vm.eval_text("for ($i = 2; $i < 5; $i++) $sun.texture[$i] = \"special/LensFlare/Flare00\";");
    let with = shoot(&mut scene, &mut vm, 0., "flare-1");
    vm.eval_text("$sun.lensFlareIntensity = 0;");
    let without = shoot(&mut scene, &mut vm, 0., "flare-0");
    assert_eq!(change(&nothing, &without), [0; 2]);
    let [darker, brighter] = change(&without, &with);
    eprintln!("flare {darker} {brighter}");
    assert!(brighter > 50_000 && darker == 0, "{darker} {brighter}");
}
/// Armour reflects the sky, if the map has a picture for that.
#[test]
#[ignore = "requires the local installer"]
fn armour_shines() {
    let (mut vm, _user) = join_on("shiny", "Damnation");
    let mut scene = Scene::default();
    vm.eval_text("$firstPerson = false; $pref::environmentMaps = 0;");
    ticks(&mut vm, 60);
    let dull = shoot(&mut scene, &mut vm, 0., "shiny-0");
    vm.eval_text("$pref::environmentMaps = 1;");
    let shiny = shoot(&mut scene, &mut vm, 0., "shiny-1");
    let [darker, brighter] = change(&dull, &shiny);
    assert!(darker + brighter > 50_000, "{darker} {brighter}");
}

/// Effects follow the time of the game, and menus that of the player.
#[test]
#[ignore = "requires the local installer"]
fn effects_pause_with_the_game() {
    let (mut vm, _user) = join("pace");
    let mut scene = Scene::default();
    vm.input("mouse", "button0", 1.);
    let most = watch(&mut vm, &mut scene, 60);
    vm.input("mouse", "button0", 0.);
    assert!(most[1] > 0, "something explodes: {most:?}");
    while scene.effect_counts()[1] == 0 {
        vm.input("mouse", "button0", 1.);
        watch(&mut vm, &mut scene, 1);
    }
    vm.input("mouse", "button0", 0.);
    let before = scene.effect_counts();
    vm.eval_text("$timeScale = 0;");
    let clock = vm.host.screen.clock;
    for _ in 0..100 {
        scene.draw(&mut vm, 1., [960., 600.], 0.1);
    }
    assert_eq!(scene.effect_counts(), before);
    assert!(vm.host.screen.clock >= clock + 9_000);
    // At a quarter of the speed it takes four times as long.
    let until_over = |vm: &mut Vm<Sim>, scene: &mut Scene, pace: f32| {
        vm.set_global("timeScale", pace.to_string());
        let mut scene_seconds = 0.;
        while scene.effect_counts()[1] > 0 && scene_seconds < 100. {
            scene.draw(vm, 1., [960., 600.], SECONDS);
            scene_seconds += SECONDS;
        }
        scene_seconds
    };
    let slow = until_over(&mut vm, &mut scene, 0.25);
    assert!(slow > 0.2 && slow < 100., "{slow}");
}
