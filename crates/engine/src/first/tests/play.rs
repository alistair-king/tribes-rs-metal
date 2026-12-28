//! Players and things in a mission, by the scripts of the game.

use super::*;
use crate::matrix::{add, Vector};

/// A player in light armor on Raindance, where the match has just begun.
struct Match {
    vm: Vm<world::World>,
    client: u32,
    body: u32,
}
impl Match {
    fn begin() -> Self {
        let mut vm = begin("Raindance");
        let client = client::join(&mut vm, client::Person::default());
        server::advance(&mut vm, 21.);
        client::watcher_fires(&mut vm, client, false);
        let body = vm.host.server.client_by_id(client).unwrap().owned.unwrap();
        // The scripts choose a random place to start, so this takes an open
        // and flat one.
        let world = &vm.host;
        let land = world.all(&["SimTerrain"]).next().unwrap();
        let place = (0..400).find_map(|i| {
            let [x, y] = [(i % 20) as f32 * 20. - 200., (i / 20) as f32 * 20. - 200.];
            let hit = ray::cast(world, [x, y, 1000.], [x, y, -1000.], body)?;
            let is_flat = hit.object == land && hit.normal[2] > 0.99;
            is_flat.then_some([x, y, 1000.5 - hit.part * 2000.])
        });
        let mut new = Match { vm, client, body };
        new.put(place.unwrap());
        new.wait(2.);
        assert!(new.body().velocity[2].abs() < 0.1, "stands on the ground");
        assert_eq!(new.body().damage, 0.);
        new
    }
    fn body(&self) -> &world::Base {
        self.vm.host.base(self.body).unwrap()
    }
    fn put(&mut self, place: Vector) {
        let base = self.vm.host.base_mut(self.body).unwrap();
        base.position = place;
        base.velocity = [0.; 3];
    }
    fn wait(&mut self, seconds: f64) {
        server::advance(&mut self.vm, seconds);
    }
    fn asks(&mut self, class: &str, function: &str, args: &[&str]) -> String {
        let args: Vec<_> = args.iter().map(|arg| (*arg).into()).collect();
        self.vm.call_in(class, function, &args).to_string()
    }
    /// The player's things.
    fn count(&mut self, item: &str) -> String {
        let client = self.client.to_string();
        self.asks("Player", "getItemCount", &[&client, item])
    }
    /// What a team has of a data block.
    fn find(&self, class: &str, data: &str, team: i32) -> u32 {
        let world = &self.vm.host;
        let is_it = |id: &u32| {
            let block = world.data(*id).map(|data| world.name(data));
            block.as_deref() == Some(data) && world.base(*id).is_some_and(|b| b.team == team)
        };
        let found = world.all(&[class]).find(is_it);
        found.unwrap_or_else(|| panic!("no {data} of team {team}"))
    }
    fn was_told(&self, text: &str) -> bool {
        let client = self.vm.host.server.client_by_id(self.client).unwrap();
        client.messages.iter().any(|(_, line)| line.contains(text))
    }
    fn number(&self, name: &str) -> f32 {
        self.vm.global(name).parse().unwrap()
    }
}

#[test]
#[ignore = "requires the first game"]
fn a_flag_taken_home_scores() {
    let mut game = Match::begin();
    let team = game.body().team;
    let [own, other] = [team, 1 - team].map(|team| {
        let flag = game.find("Item", "Flag", team);
        game.vm.host.place(flag).position
    });
    let client = game.client.to_string();
    game.put(other);
    game.wait(1.);
    let carried = game.asks("Player", "getMountedItem", &[&client, "2"]);
    assert_eq!(carried, "Flag");
    assert!(game.was_told("You took the"));
    game.put(own);
    game.wait(2.);
    let carried = game.asks("Player", "getMountedItem", &[&client, "2"]);
    assert_eq!(carried, "-1");
    assert!(game.was_told("You captured the"));
    assert_eq!(game.number(&format!("teamScore{team}")), 1.);
}

#[test]
#[ignore = "requires the first game"]
fn players_buy_at_a_station() {
    let mut game = Match::begin();
    let station = game.find("StaticShape", "InventoryStation", game.body().team);
    let place = game.vm.host.place(station);
    let turned = game.vm.host.base(station).unwrap().rotation;
    let is_active = |game: &Match| game.vm.host.base(station).unwrap().is_active;
    game.put(place.point([0., -3., 0.5]));
    game.vm.host.base_mut(game.body).unwrap().rotation = turned;
    let walk = player::Move {
        way: [0., 1.],
        ..Default::default()
    };
    assert!(!is_active(&game));
    client::steer(&mut game.vm, game.client, walk);
    game.wait(1.);
    client::steer(&mut game.vm, game.client, player::Move::default());
    game.wait(2.);
    assert!(is_active(&game));
    assert!(game.was_told("Station Access On"));
    // Light armor carries three weapons, and the player has as many.
    let world = &game.vm.host;
    let is_wanted = |item| &*world.name(item) == "PlasmaGun";
    let number = world.all_data("ItemData").position(is_wanted);
    let number = number.unwrap().to_string();
    let buy = |game: &mut Match| {
        client::remote(&mut game.vm, game.client, "BuyItem", &[(&*number).into()]);
        game.count("PlasmaGun")
    };
    assert_eq!(buy(&mut game), "0");
    let client = game.client.to_string();
    game.asks("Player", "setItemCount", &[&client, "Chaingun", "0"]);
    assert_eq!(buy(&mut game), "1");
    // Whoever walks away can't buy any more.
    game.put(place.point([0., -6., 0.5]));
    game.wait(3.);
    assert!(!is_active(&game));
}

#[test]
#[ignore = "requires the first game"]
fn dropped_things_fall_and_can_be_picked_up() {
    let mut game = Match::begin();
    let client = game.client.to_string();
    assert_eq!(game.count("Chaingun"), "1");
    game.asks("Player", "dropItem", &[&client, "Chaingun"]);
    assert_eq!(game.count("Chaingun"), "0");
    let item = game.vm.host.all(&["Item"]).last().unwrap();
    let start = game.vm.host.place(item).position;
    game.wait(4.);
    let base = game.vm.host.base(item).unwrap();
    let place = base.position;
    assert!(
        base.is_resting && place[2] < start[2],
        "{start:?} {place:?}"
    );
    assert_ne!(place[..2], start[..2]);
    // It lies on something.
    let below = add(place, [0., 0., -0.5]);
    assert!(ray::cast(&game.vm.host, place, below, item).is_some());
    game.put(place);
    game.wait(0.5);
    assert_eq!(game.count("Chaingun"), "1");
}

#[test]
#[ignore = "requires the first game"]
fn a_hard_landing_hurts() {
    let mut game = Match::begin();
    let armor = game.vm.host.data(game.body).unwrap();
    let limit = game.vm.host.number(armor, "minDamageSpeed");
    let scale = game.vm.host.number(armor, "damageScale");
    let start = game.body().position;
    // Down from 10 metres doesn't hurt, and from 60 it does.
    let mut fall = |height: f32| {
        game.put(add(start, [0., 0., height]));
        let mut speed = 0.;
        for _ in 0..250 {
            let now = -game.body().velocity[2];
            if now < speed {
                break;
            }
            speed = now;
            game.wait(player::TICK.into());
        }
        (speed, game.body().damage)
    };
    assert_eq!(fall(10.).1, 0.);
    let (speed, damage) = fall(60.);
    assert!(speed > limit);
    // The last tick adds a little to the speed.
    let expected = [speed, speed + 20. * player::TICK].map(|speed| (speed - limit) * scale);
    let part = game.number("DamageScalelarmor_0");
    assert!(
        (expected[0] * part - 1e-3..=expected[1] * part + 1e-3).contains(&damage),
        "{damage} is not in {expected:?}"
    );
}

#[test]
#[ignore = "requires the first game"]
fn explosions_hurt_whoever_they_reach() {
    let mut game = Match::begin();
    let [low, high] = game.vm.host.bounds(game.body);
    let middle: Vector = std::array::from_fn(|i| (low[i] + high[i]) * 0.5);
    let kind = game.vm.global("ExplosionDamageType").to_string();
    let part = game.number(&format!("DamageScalelarmor_{kind}"));
    let mut explode = |up: f32| {
        game.vm.host.base_mut(game.body).unwrap().damage = 0.;
        let [x, y, z] = middle;
        let place = format!("{x} {y} {}", z + up);
        let args = [&*kind, &place, "10", "0.2", "0", "0"];
        game.asks("GameBase", "applyRadiusDamage", &args);
        game.body().damage
    };
    // The height of the player doesn't count for the distance.
    let distance = 6. - (high[2] - low[2]);
    let expected = 0.2 * part * (10. - distance) / 10.;
    let damage = explode(6.);
    assert!((damage - expected).abs() < 1e-3, "{damage} {expected}");
    assert!(explode(3.) > damage);
    assert_eq!(explode(13.), 0.);
}

#[test]
#[ignore = "requires the first game"]
fn lines_end_at_the_ground() {
    let game = Match::begin();
    let world = &game.vm.host;
    let land = world.all(&["SimTerrain"]).next().unwrap();
    let mut count = 0;
    for x in -10..10 {
        for y in -10..10 {
            let at = [x as f32 * 37.3, y as f32 * 41.9];
            let from = [at[0], at[1], 1000.];
            let hit = ray::cast(world, from, [at[0] + 0.01, at[1], -1000.], 0).unwrap();
            // Something else can stand there.
            if hit.object == land {
                count += 1;
                assert!(hit.normal[2] > 0.);
                // From right above and from right below the surface.
                let height = 1000. - hit.part * 2000.;
                let [above, below] = [0.1, -0.1].map(|up| [at[0], at[1], height + up]);
                assert!(ray::cast(world, from, above, 0).is_none());
                assert!(ray::cast(world, from, below, 0).is_some());
            }
        }
    }
    assert!(count > 300, "{count}");
}

#[test]
#[ignore = "requires the first game"]
fn areas_know_who_is_inside() {
    let mut game = Match::begin();
    let [x, y, z] = game.body().position;
    game.vm.eval_text(&format!(
        "TriggerData TestArea {{ className = \"Trigger\"; rate = 0.5; }};
        function TestArea::onEnter(%this, %who) {{ $Test::entered = %who; }}
        function TestArea::onContact(%this, %who) {{ $Test::stayed++; }}
        function TestArea::onLeave(%this, %who) {{ $Test::left = %who; }}
        instant Trigger \"Area\" {{
            dataBlock = \"TestArea\";
            boundingBox = \"-2 -2 -2 2 2 2\";
            position = \"{x} {y} {z}\";
        }};"
    ));
    let body = game.body.to_string();
    game.wait(2.1);
    assert_eq!(&*game.vm.global("Test::entered"), body);
    assert_eq!(&*game.vm.global("Test::stayed"), "4");
    assert_eq!(&*game.vm.global("Test::left"), "");
    game.put([x, y, z + 50.]);
    game.wait(0.5);
    assert_eq!(&*game.vm.global("Test::left"), body);
}

#[test]
#[ignore = "requires the first game"]
fn true_counts_in_every_condition() {
    let mut vm = begin("Raindance");
    let cases = [
        ("1 && \"True\"", "1"),
        ("\"True\" && 1", "1"),
        ("\"False\" || \"true\"", "1"),
        ("\"True\" && \"False\"", "0"),
        ("\"\" || 0", "0"),
        ("!\"True\"", "0"),
    ];
    for (condition, expected) in cases {
        let answer = vm.eval_text(&format!("return {condition};"));
        assert_eq!(&*answer.to_string(), expected, "{condition}");
    }
}

/// Another player, who stands in front of the first one.
struct Duel {
    game: Match,
    other: u32,
    /// Their client.
    client: u32,
}
impl Duel {
    fn begin(away: f32) -> Self {
        let mut game = Match::begin();
        let client = client::join(&mut game.vm, client::Person::default());
        game.wait(1.);
        client::watcher_fires(&mut game.vm, client, false);
        let world = &game.vm.host;
        let other = world.server.client_by_id(client).unwrap().owned.unwrap();
        assert_ne!(world.base(other).unwrap().team, game.body().team);
        let [x, y, z] = world.place(game.body).point([0., away, 0.]);
        let (high, low) = ([x, y, z + 20.], [x, y, z - 20.]);
        let ground = ray::cast(world, high, low, game.body).unwrap();
        let base = game.vm.host.base_mut(other).unwrap();
        base.position = [x, y, z + 20.5 - 40. * ground.part];
        base.velocity = [0.; 3];
        let mut new = Duel {
            game,
            other,
            client,
        };
        new.game.wait(2.);
        // Look at the middle of the other player, below the head.
        let [low, high] = new.game.vm.host.bounds(other);
        let target: Vector = std::array::from_fn(|i| (low[i] + high[i]) * 0.5);
        let [eyes, _] = ray::view(&new.game.vm.host, new.game.body, None);
        let [x, y, z]: Vector = std::array::from_fn(|i| target[i] - eyes[i]);
        let base = new.game.vm.host.base_mut(new.game.body).unwrap();
        base.rotation[2] = (-x).atan2(y);
        base.body.as_mut().unwrap().player.turned = [(-x).atan2(y), z.atan2(x.hypot(y))];
        // Remember what the scripts are told about damage.
        new.game.vm.set_global("Test::of", other.to_string());
        new.game.vm.eval_text(
            "function Player::onDamage(%this,%type,%value,%pos,%vec,%mom,%vert,%quad,%by) {
                 if (%this != $Test::of) return;
                 $Test::hits++; $Test::type = %type; $Test::value = %value; $Test::by = %by;
             }",
        );
        new
    }
    /// Hold a weapon, with this many shots.
    fn hold(&mut self, weapon: &str, ammo: &str, count: &str) {
        let game = &mut self.game;
        let client = game.client.to_string();
        if !ammo.is_empty() {
            game.asks("Player", "setItemCount", &[&client, ammo, count]);
        }
        game.asks("Player", "setItemCount", &[&client, weapon, "1"]);
        game.asks("Player", "mountItem", &[&client, weapon, "0"]);
        game.wait(1.5);
        game.vm.set_global("Test::hits", "0");
        let base = game.vm.host.base_mut(game.body).unwrap();
        base.energy = 60.;
    }
    fn fire(&mut self, seconds: f64) {
        for fire in [true, false] {
            let wish = player::Move {
                fire,
                ..Default::default()
            };
            client::steer(&mut self.game.vm, self.game.client, wish);
            self.game.wait(if fire { seconds } else { 0.1 });
        }
    }
    fn state(&mut self) -> String {
        let client = self.game.client.to_string();
        self.game.asks("Player", "getItemState", &[&client, "0"])
    }
    fn data(&self, name: &str, field: &str) -> f32 {
        let world = &self.game.vm.host;
        world.number(world.find_data(name).unwrap(), field)
    }
}

#[test]
#[ignore = "requires the first game"]
fn weapons_do_the_damage_of_their_data() {
    let mut duel = Duel::begin(8.);
    let all = [
        ("Blaster", "", "BlasterBolt"),
        ("Chaingun", "BulletAmmo", "ChaingunBullet"),
        ("PlasmaGun", "PlasmaAmmo", "PlasmaBolt"),
        ("DiscLauncher", "DiscAmmo", "DiscShell"),
    ];
    for (weapon, ammo, shot) in all {
        duel.hold(weapon, ammo, "5");
        assert_eq!(
            duel.state(),
            if weapon == "Chaingun" {
                "Idle"
            } else {
                "Ready"
            }
        );
        duel.fire(if weapon == "Chaingun" { 0.6 } else { 0.1 });
        if ammo.is_empty() {
            let used = 60. - duel.game.body().energy;
            assert!((4. ..=6.).contains(&used), "{weapon} {used}");
        }
        duel.game.wait(1.);
        let number = |name: &str| duel.game.number(&format!("Test::{name}"));
        assert_eq!(number("type"), duel.data(shot, "damageType"), "{weapon}");
        assert_eq!(number("by"), duel.game.client as f32, "{weapon}");
        let most = duel.data(shot, "damageValue");
        let value = number("value");
        if duel.data(shot, "damageClass") == 0. {
            assert_eq!(value, most, "{weapon}");
        } else {
            // One metre away is as close as explosions count.
            let radius = duel.data(shot, "explosionRadius");
            assert!(
                (value - most * (radius - 1.) / radius).abs() < 1e-3,
                "{weapon} {value}"
            );
        }
        assert_eq!(number("hits"), 1., "{weapon}");
        if !ammo.is_empty() {
            assert_eq!(duel.game.count(ammo), "4", "{weapon}");
        }
    }
    // The rifle takes what energy there is, and does damage for it.
    for energy in [60., 30.] {
        duel.hold("LaserRifle", "", "");
        duel.game.vm.host.base_mut(duel.game.body).unwrap().energy = energy;
        duel.fire(0.1);
        let value = duel.game.number("Test::value");
        let expected = energy * (energy / 60.) * duel.data("sniperLaser", "damageConversion");
        assert!((value - expected).abs() < 0.02, "{value} {expected}");
        assert!(duel.game.body().energy < 5.);
    }
}

#[test]
#[ignore = "requires the first game"]
fn weapons_fire_as_fast_as_their_data() {
    let mut duel = Duel::begin(8.);
    duel.hold("Chaingun", "BulletAmmo", "100");
    duel.fire(4.5);
    // Half a second to spin up, then one each 0.2 seconds, in whole ticks.
    let shots = 100. - duel.game.count("BulletAmmo").parse::<f32>().unwrap();
    assert!((17. ..=20.).contains(&shots), "{shots}");
    assert_eq!(duel.state(), "SpinDown");
    duel.game.wait(3.1);
    assert_eq!(duel.state(), "Idle");
    duel.hold("DiscLauncher", "DiscAmmo", "3");
    // 1.25 to fire, 0.25 to reload and 0.25 until it spins.
    for (seconds, left) in [(1.6, "2"), (0.2, "1"), (1.6, "1"), (0.2, "0"), (3., "0")] {
        let wish = player::Move {
            fire: true,
            ..Default::default()
        };
        client::steer(&mut duel.game.vm, duel.game.client, wish);
        duel.game.wait(seconds);
        assert_eq!(duel.game.count("DiscAmmo"), left, "after {seconds} more");
    }
    assert_eq!(duel.state(), "NoAmmo");
    // Another weapon waits until this one has fired.
    client::steer(&mut duel.game.vm, duel.game.client, player::Move::default());
    let client = duel.game.client.to_string();
    duel.hold("Blaster", "", "");
    duel.fire(0.1);
    assert_eq!(duel.state(), "Fire");
    let mut ask = |function: &str, args: &[&str]| {
        let args: Vec<_> = std::iter::once(&*client)
            .chain(args.iter().copied())
            .collect();
        duel.game.asks("Player", function, &args)
    };
    ask("mountItem", &["Chaingun", "0"]);
    assert_eq!(ask("getNextMountedItem", &["0"]), "Chaingun");
    assert_eq!(ask("getMountedItem", &["0"]), "Blaster");
    duel.game.wait(0.5);
    let item = duel.game.asks("Player", "getMountedItem", &[&client, "0"]);
    assert_eq!(item, "Chaingun");
}

#[test]
#[ignore = "requires the first game"]
fn grenades_fly_far_and_explode() {
    let mut duel = Duel::begin(8.);
    let start = add(duel.game.body().position, [0., 0., 60.]);
    for name in ["GrenadeShell", "MortarShell"] {
        let world = &duel.game.vm.host;
        let data = world.find_data(name).unwrap();
        let range = world.number(data, "maxLevelFlightDist");
        let fire = |duel: &mut Duel, position: Vector, up: f32| {
            let at = crate::matrix::Transform {
                position,
                rotation: crate::matrix::from_euler([up, 0., 0.]),
            };
            let by = duel.game.body;
            shots::fire(&mut duel.game.vm, data, by, at, [0., 1.]).unwrap()
        };
        // Up at 45 degrees it comes back to the same height after that far.
        let id = fire(&mut duel, start, std::f32::consts::FRAC_PI_4);
        let far = loop {
            duel.game.wait(player::TICK.into());
            let now = duel.game.vm.host.base(id).unwrap().position;
            if now[2] < start[2] {
                break now[1] - start[1];
            }
        };
        assert!((far - range).abs() < 2., "{name} {far} {range}");
        duel.game.vm.host.remove_shot(id);
        // Down beside the other player it explodes at once, as it is armed.
        let [x, y, z] = duel.game.vm.host.base(duel.other).unwrap().position;
        duel.game.vm.set_global("Test::hits", "0");
        let id = fire(&mut duel, [x + 3., y, z + 5.], std::f32::consts::FRAC_PI_2);
        duel.game.wait(9.);
        assert!(duel.game.vm.host.base(id).is_none(), "{name}");
        let kind = duel.data(name, "damageType");
        assert!(duel.game.number("Test::hits") >= 1., "{name}");
        assert_eq!(duel.game.number("Test::type"), kind);
        let (value, most) = (
            duel.game.number("Test::value"),
            duel.data(name, "damageValue"),
        );
        assert!(value > 0. && value < most, "{name} {value}");
    }
}

#[test]
#[ignore = "requires the first game"]
fn beams_drain_and_repair() {
    let mut duel = Duel::begin(4.);
    let client = duel.game.client.to_string();
    duel.game.asks("Item", "setVelocity", &[&client, "0 0 0"]);
    duel.game.vm.host.base_mut(duel.other).unwrap().energy = 60.;
    duel.hold("EnergyRifle", "", "");
    duel.fire(0.5);
    assert_eq!(
        duel.game.number("Test::type"),
        duel.data("lightningCharge", "damageType")
    );
    let expected = duel.data("lightningCharge", "damagePerSec") * player::TICK;
    let value = duel.game.number("Test::value");
    assert!((value - expected).abs() < 1e-5, "{value} {expected}");
    // It drains much more than the player gets back.
    let energy = duel.game.vm.host.base(duel.other).unwrap().energy;
    assert!((30. ..45.).contains(&energy), "{energy}");
    duel.game.wait(1.);
    let beams = duel.game.vm.host.all(&["Lightning"]).count();
    assert_eq!(beams, 0);

    let damage = |duel: &Duel| duel.game.vm.host.base(duel.other).unwrap().damage;
    duel.game.vm.host.base_mut(duel.other).unwrap().damage = 0.3;
    duel.hold("RepairGun", "", "");
    duel.fire(1.);
    let once = damage(&duel);
    assert!(once < 0.29 && once > 0., "{once}");
    // Without the beam nothing is repaired any more.
    duel.game.wait(0.5);
    let twice = damage(&duel);
    duel.game.wait(0.5);
    assert_eq!(damage(&duel), twice);
    assert!(duel.game.was_told("Repair Stopped"));
    assert_eq!(
        duel.client,
        duel.game.vm.host.base(duel.other).unwrap().owner
    );
}

#[test]
#[ignore = "requires the first game"]
fn mines_and_hand_grenades_explode() {
    let mut duel = Duel::begin(8.);
    let client = duel.game.client.to_string();
    for (item, class) in [("Grenade", "Handgrenade"), ("MineAmmo", "AntipersonelMine")] {
        duel.game.vm.set_global("Test::hits", "0");
        duel.game
            .asks("Player", "setItemCount", &[&client, item, "2"]);
        let world = &duel.game.vm.host;
        let is_wanted = |id| &*world.name(id) == item;
        let number = world.all_data("ItemData").position(is_wanted).unwrap();
        let args = [number.to_string().into(), "0".into()];
        client::remote(&mut duel.game.vm, duel.game.client, "ThrowItem", &args);
        assert_eq!(duel.game.count(item), "1", "{item}");
        let mine = duel.game.vm.host.all(&["Mine"]).last().unwrap();
        let data = duel.game.vm.host.data(mine).unwrap();
        assert!(duel.game.vm.host.name(data).eq_ignore_ascii_case(class));
        // It lies in front of the other player, who then walks into it.
        let place = duel.game.vm.host.base(duel.other).unwrap().position;
        duel.game.wait(1.);
        if let Some(base) = duel.game.vm.host.base_mut(mine) {
            base.position = add(place, [1.5, 0., 0.1]);
            base.velocity = [0.; 3];
        }
        duel.game.wait(5.);
        assert!(
            duel.game.vm.host.base(mine).is_none(),
            "{item} is still there"
        );
        assert!(duel.game.number("Test::hits") >= 1., "{item}");
        assert_eq!(
            duel.game.number("Test::type"),
            duel.data(class, "damageType")
        );
        assert_eq!(duel.game.number("Test::by"), duel.game.client as f32);
    }
}
