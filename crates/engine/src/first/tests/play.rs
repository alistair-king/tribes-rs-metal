//! Players and things in a mission, by the scripts of the game.

use super::*;
use crate::matrix::{self, add, Vector};

/// A player in light armor on Raindance, where the match has just begun.
struct Match {
    vm: Vm<world::World>,
    client: u32,
    body: u32,
}
impl Match {
    /// Where the scripts let the player start.
    fn on(mission: &str) -> Self {
        let mut vm = begin(mission);
        let client = client::join(&mut vm, client::Person::default());
        server::advance(&mut vm, 21.);
        client::watcher_fires(&mut vm, client, false);
        let body = vm.host.server.client_by_id(client).unwrap().owned.unwrap();
        Self { vm, client, body }
    }
    fn begin() -> Self {
        let mut new = Self::on("Raindance");
        let (vm, body) = (&new.vm, new.body);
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
    /// Walk into a station.
    fn enter(&mut self, station: u32) {
        let place = self.vm.host.place(station);
        let turned = self.vm.host.base(station).unwrap().rotation;
        self.put(place.point([0., -3., 0.5]));
        self.vm.host.base_mut(self.body).unwrap().rotation = turned;
        self.steer(player::Move {
            way: [0., 1.],
            ..Default::default()
        });
        self.wait(1.);
        self.steer(player::Move::default());
        self.wait(2.);
    }
    fn steer(&mut self, wish: player::Move) {
        client::steer(&mut self.vm, self.client, wish);
    }
    fn buy(&mut self, item: &str) {
        let world = &self.vm.host;
        let is_wanted = |id| &*world.name(id) == item;
        let number = world.all_data("ItemData").position(is_wanted);
        let number = number.unwrap().to_string().into();
        client::remote(&mut self.vm, self.client, "BuyItem", &[number]);
    }
    fn was_told(&self, text: &str) -> bool {
        let client = self.vm.host.server.client_by_id(self.client).unwrap();
        client
            .messages
            .iter()
            .any(|(_, _, line)| line.contains(text))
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
    let is_active = |game: &Match| game.vm.host.base(station).unwrap().is_active;
    assert!(!is_active(&game));
    game.enter(station);
    assert!(is_active(&game));
    assert!(game.was_told("Station Access On"));
    // Light armor carries three weapons, and the player has as many.
    let buy = |game: &mut Match| {
        game.buy("PlasmaGun");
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
    /// Turn to the left.
    fn turn(&mut self, by: f32) {
        let base = self.game.vm.host.base_mut(self.game.body).unwrap();
        base.rotation[2] += by;
        base.body.as_mut().unwrap().player.turned[0] += by;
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
        // It shoots straight on from the right hand, half a metre beside the
        // eyes, and not at what they see.
        let beside = if weapon == "Chaingun" { 0.06 } else { 0. };
        duel.turn(beside);
        duel.fire(if weapon == "Chaingun" { 0.6 } else { 0.1 });
        duel.turn(-beside);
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

/// The missions with lifts and doors.
const MOVING: [&str; 13] = [
    "StrungOut",
    "Broadside",
    "TempleOfDoom",
    "Blastside",
    "Mudslide",
    "AntHill",
    "Citadels",
    "FreeForAll",
    "Fallen",
    "Siege",
    "scarabrae",
    "HammerDown",
    "Rollercoaster",
];
/// Puts the player on a lift, or lets them walk into a door from one of its
/// sides. Returns how many of its waypoints it passed.
fn use_it(game: &mut Match, lift: u32, side: Option<f32>) -> f32 {
    let team = game.vm.host.base(lift).unwrap().team;
    let [low, high] = game.vm.host.bounds(lift);
    let middle: Vector = std::array::from_fn(|i| (low[i] + high[i]) * 0.5);
    let mut start = [middle[0], middle[1], high[2] + 0.2];
    let mut wish = player::Move::default();
    if let Some(side) = side {
        // Doors are thin along one axis of their own.
        let data = game.vm.host.data(lift).unwrap();
        let look = space::look_of(&mut game.vm, data);
        let size: Vector = std::array::from_fn(|i| look.bounds[1][i] - look.bounds[0][i]);
        let axis = usize::from(size[1] < size[0]);
        let mut way = [0.; 3];
        way[axis] = side;
        let way = crate::matrix::apply(game.vm.host.place(lift).rotation, way);
        start = add([middle[0], middle[1], low[2] + 0.3], way.map(|n| n * 2.));
        let left = way[0].atan2(-way[1]);
        let base = game.vm.host.base_mut(game.body).unwrap();
        base.rotation = [0., 0., left];
        wish.way = [0., 1.];
    }
    if !game.vm.host.text(lift, "triggerOpen").is_empty() {
        // An area next to it opens it.
        let world = &game.vm.host;
        let around = world.members(world.group(lift));
        let area = around.iter().find(|id| world.is_a(**id, "Trigger"));
        start = world.place(*area.unwrap()).position;
        wish = player::Move::default();
    }
    let base = game.vm.host.base_mut(game.body).unwrap();
    if team >= 0 {
        base.team = team;
    }
    game.put(start);
    client::steer(&mut game.vm, game.client, wish);
    let id = lift.to_string();
    let first: f32 = game
        .asks("Moveable", "getPosition", &[&id])
        .parse()
        .unwrap();
    let height = game.vm.host.place(lift).position[2];
    let mut most = 0f32;
    for _ in 0..120 {
        game.wait(0.1);
        let now: f32 = game
            .asks("Moveable", "getPosition", &[&id])
            .parse()
            .unwrap();
        most = most.max((now - first).abs());
        let lifted = game.vm.host.place(lift).position[2] - height;
        let climbed = game.body().position[2] - start[2];
        // Whoever stands on a lift goes up with it.
        if side.is_none() && now > first {
            assert!((lifted - climbed).abs() < 0.6, "{lifted} {climbed}");
        }
    }
    client::steer(&mut game.vm, game.client, player::Move::default());
    most
}
#[test]
#[ignore = "requires the first game"]
fn lifts_and_doors_move() {
    let play = |mission: &str| {
        let mut game = Match::on(mission);
        // The player shall survive all of this.
        game.vm
            .eval_text("function Player::onDamage() {} function Player::onKilled() {}");
        for lift in game.vm.host.all(&["Moveable"]).collect::<Vec<_>>() {
            let name = game.vm.host.name(game.vm.host.data(lift).unwrap());
            if game.vm.host.base(lift).unwrap().route.is_none() {
                // A single one has no path.
                assert_eq!((mission, &*name), ("Fallen", "elevator4x4"));
                continue;
            }
            let sides: &[_] = if name.starts_with("Door") {
                &[Some(1.), Some(-1.)]
            } else {
                &[None]
            };
            let moved = sides.iter().map(|side| use_it(&mut game, lift, *side));
            let most = moved.fold(0., f32::max);
            // The longest lifts take more than these twelve seconds.
            assert!(most > 0.95, "{mission} {name} moved only {most}");
        }
    };
    std::thread::scope(|scope| {
        for mission in MOVING {
            scope.spawn(move || play(mission));
        }
    });
}

/// A place in the open that a turret can shoot at, about this far away.
fn before(game: &mut Match, turret: u32, far: f32) -> Vector {
    let world = &game.vm.host;
    let from = sensors::middle(world, turret);
    let place = (0..512).find_map(|i| {
        let (sin, cos) = (i as f32 * 0.1).sin_cos();
        let far = far * (1. - (i / 128) as f32 * 0.2);
        let [x, y] = [from[0] + cos * far, from[1] + sin * far];
        // Outside, or else under a roof.
        let z = if i % 128 < 64 { 1000. } else { from[2] };
        let hit = ray::cast(world, [x, y, z], [x, y, z - 2000.], game.body)?;
        let place = [x, y, z + 0.2 - hit.part * 2000.];
        let middle = add(place, [0., 0., 1.2]);
        let own = world.place(turret).inverse().point(middle);
        let [_, up] = sensors::angles(own);
        let is_open = hit.normal[2] > 0.95
            && (-0.6..0.9).contains(&up)
            && vehicles::fits(&game.vm, game.body, place)
            && sensors::is_free(world, from, middle, [turret, game.body]);
        is_open.then_some(place)
    });
    place.expect("an open place")
}
impl Match {
    /// The damage after some seconds in front of a turret, and how often it
    /// has fired or how long.
    fn stands_before(&mut self, turret: u32, far: f32, speed: f32) -> (f32, u32) {
        let place = before(self, turret, far);
        self.put(place);
        let energy = |game: &Match| game.vm.host.base(turret).unwrap().energy;
        let (mut times, mut last) = (0, energy(self));
        for _ in 0..300 {
            // Rockets only follow whoever used the jet.
            let time = self.vm.host.server.time;
            self.vm.host.base_mut(self.body).unwrap().gear.jetted = time;
            // Some only notice who moves.
            if speed > 0. {
                self.put(place);
                self.vm.host.base_mut(self.body).unwrap().velocity[0] = speed;
            }
            self.wait(0.032);
            let now = energy(self);
            times += u32::from(now < last);
            last = now;
            if self.body().gear.is_dead() {
                break;
            }
        }
        (self.body().damage, times)
    }
}
#[test]
#[ignore = "requires the first game"]
fn turrets_shoot_at_the_other_team() {
    for (mission, name, far, speed, shots) in [
        ("Raindance", "PlasmaTurret", 60., 0., 3..13),
        ("Stonehenge", "ELFTurret", 20., 0., 100..301),
        ("Raindance", "RocketTurret", 100., 0., 1..4),
        ("Stonehenge", "IndoorTurret", 12., 2.5, 5..25),
        ("Stonehenge", "IndoorTurret", 12., 0., 0..1),
    ] {
        let mut game = Match::on(mission);
        let team = game.body().team;
        let [own, other] = [team, 1 - team].map(|team| game.find("Turret", name, team));
        assert_eq!(game.stands_before(own, far, speed), (0., 0), "own {name}");
        // Without power it can't do anything.
        game.asks("GameBase", "setActive", &[&other.to_string(), "False"]);
        assert_eq!(
            game.stands_before(other, far, speed),
            (0., 0),
            "dark {name}"
        );
        game.asks("GameBase", "setActive", &[&other.to_string(), "True"]);
        let (damage, fired) = game.stands_before(other, far, speed);
        assert!(shots.contains(&fired), "{name}: {fired}");
        assert_eq!(damage > 0.3, fired > 0, "{name}: {damage}");
    }
}

#[test]
#[ignore = "requires the first game"]
fn players_buy_and_fly_vehicles() {
    let mut game = Match::begin();
    let station = game.find("StaticShape", "VehicleStation", game.body().team);
    game.enter(station);
    // Every kind of vehicle costs energy of the team.
    for team in 0..2 {
        game.vm.set_global(&format!("TeamEnergy{team}"), "100000");
    }
    game.buy("ScoutVehicle");
    game.wait(3.5);
    let scout = game.vm.host.all(&["Flier"]).next().expect("a vehicle");
    let base = |game: &Match| {
        let base = game.vm.host.base(scout).unwrap();
        (base.position, base.velocity, base.rotation)
    };
    // Whoever touches it sits down in it.
    let place = game.vm.host.place(scout).point([0., 0., 1.5]);
    let start = base(&game).0;
    game.put(place);
    game.wait(0.5);
    assert!(game.body().gear.is_mounted());
    assert_eq!(game.vm.host.base(scout).unwrap().control, game.client);
    assert_eq!(base(&game).0, start);

    let up = player::Move {
        jet: true,
        ..Default::default()
    };
    let ahead = player::Move {
        way: [0., 1.],
        ..Default::default()
    };
    game.steer(up);
    game.wait(2.);
    // As fast as `maxVertical`, less the `lift` that it loses in each tick.
    assert_eq!(base(&game).1, [0., 0., 9.25]);
    game.steer(ahead);
    game.wait(0.992);
    // It gains `accel` in each tick.
    assert!((base(&game).1[1] - 31. * 0.4).abs() < 0.01);
    // It leans to the side and turns that way.
    let turn = player::Move {
        turn: [0.05, 0.],
        fire: true,
        ..ahead
    };
    game.steer(turn);
    game.wait(0.992);
    let (_, _, [_, bank, yaw]) = base(&game);
    assert!(bank < -0.1 && yaw > 0.1, "{bank} {yaw}");
    let away = collision::minus(game.body().position, base(&game).0);
    assert!(collision::dot(away, away) < 1., "sits in it");
    let rockets = game.vm.host.all(&["Rocket"]).count();
    assert_eq!(rockets, 1, "one in two seconds");

    // Jumping leads out of it.
    game.steer(player::Move {
        jump: true,
        ..Default::default()
    });
    game.wait(0.064);
    game.steer(player::Move::default());
    game.wait(0.5);
    assert!(!game.body().gear.is_mounted());
    let client = game.client.to_string();
    let steered = game.asks("Client", "getControlObject", &[&client]);
    assert_eq!(steered, game.body.to_string());
    let (was, _, _) = base(&game);
    game.wait(8.);
    let (now, speed, _) = base(&game);
    assert!(speed[1].abs() < 0.1 && now[2] < was[2], "it comes down");
    let solids = game.vm.host.solids.as_ref().unwrap();
    let (ground, _) = solids.ground([now[0], now[1]]).unwrap();
    assert_eq!(now[2], ground + 2.);
}

#[test]
#[ignore = "requires the first game"]
fn vehicles_carry_passengers_and_crash() {
    let mut game = Match::begin();
    let place = add(game.body().position, [0., 0., 60.]);
    let team = game.body().team.to_string();
    let args = ["", "flier", "LAPC", "true"];
    let name = game.vm.call("newObject", &args.map(Into::into)).to_string();
    let id = game.vm.host.object(&name).unwrap();
    assert_eq!(&*game.vm.call("getObjectType", &[(&*name).into()]), "Flier");
    game.asks("GameBase", "setTeam", &[&name, &team]);
    game.asks("GameBase", "setPosition", &[&name, &matrix::print(&place)]);
    // Only light armor can fly it, so others are passengers.
    let body = game.body.to_string();
    game.asks("Player", "setArmor", &[&body, "marmor"]);
    let ride = |game: &Match| game.body().gear.mount;
    game.wait(0.1);
    let on = game.vm.host.place(id).point([-2., 0., 1.]);
    game.put(on);
    game.wait(0.1);
    assert_eq!(ride(&game), Some((id, 2)));
    game.steer(player::Move {
        jump: true,
        ..Default::default()
    });
    game.wait(0.064);
    assert_eq!(ride(&game), None);
    assert!(game.body().velocity[2] > 5., "jumps off");
    game.steer(player::Move::default());

    // Straight down at full speed.
    let client = game.client.to_string();
    game.asks("Client", "setControlObject", &[&client, &name]);
    game.steer(player::Move {
        way: [0., 1.],
        turn: [0., -0.1],
        ..Default::default()
    });
    let damage = |game: &Match| game.vm.host.base(id).map(|base| base.damage);
    let hits = (0..120).any(|_| {
        game.wait(0.25);
        damage(&game) != Some(0.)
    });
    assert!(hits, "comes down");
    // At most `groundDamageScale` of the damage it can take.
    let after = damage(&game).unwrap();
    assert!((0.01..0.75).contains(&after), "{after}");
    // Nothing stays of a destroyed one, and the pilot can walk again.
    game.asks("GameBase", "setDamageLevel", &[&name, "9"]);
    assert_eq!(damage(&game), None);
    let steered = game.asks("Client", "getControlObject", &[&client]);
    assert_eq!(steered, body);
}
#[test]
fn angles_of_a_rotation_come_back() {
    for angles in [[0.3, -0.2, 1.4], [-1.2, 0.5, -2.9], [0., 0., 3.]] {
        let back = vehicles::euler(matrix::from_euler(angles));
        let is_close = (0..3).all(|i| (back[i] - angles[i]).abs() < 1e-5);
        assert!(is_close, "{angles:?} {back:?}");
    }
}

impl Match {
    /// Make a bot of a team at a place.
    fn bot(&mut self, name: &str, team: i32, place: Vector) -> u32 {
        let place = matrix::print(&place);
        let made = self.asks("AI", "spawn", &[name, "larmor", &place, "0 0 0", name]);
        assert_eq!(made, "True");
        let client = self.asks("AI", "getId", &[name]);
        self.asks("GameBase", "setTeam", &[&client, &team.to_string()]);
        self.asks("AI", "getObject", &[name]).parse().unwrap()
    }
    /// Give a bot its weapons, as the scripts do for guards.
    fn arm(&mut self, name: &str, iq: &str) {
        self.asks("AI", "setWeapons", &[name]);
        self.asks("AI", "setVar", &[name, "iq", iq]);
    }
    /// A place on the ground, so far from the player.
    fn beside(&self, x: f32, y: f32) -> Vector {
        let world = &self.vm.host;
        let [x, y, z] = matrix::add(self.body().position, [x, y, 0.]);
        let hit = ray::cast(world, [x, y, z + 40.], [x, y, z - 40.], self.body).unwrap();
        [x, y, z + 40.5 - 80. * hit.part]
    }
}
#[test]
#[ignore = "requires the first game"]
fn bots_go_where_they_are_told() {
    let mut game = Match::begin();
    let start = game.beside(5., 0.);
    let bot = game.bot("Guard", game.body().team, start);
    // Another one with that name can't be there.
    let again = game.asks("AI", "spawn", &["guard", "larmor", "0 0 0"]);
    assert_eq!(again, "False");
    assert_eq!(
        game.asks("Player", "isAiControlled", &[&bot.to_string()]),
        "True"
    );
    let own = game.body.to_string();
    assert_eq!(game.asks("Player", "isAiControlled", &[&own]), "False");
    let ways = [[5., 12.], [14., 12.], [14., 0.]].map(|[x, y]| game.beside(x, y));
    game.asks("AI", "setVar", &["Gu*", "iq", "80"]);
    game.asks("AI", "setVar", &["*", "pathType", "2"]);
    for (i, way) in ways.iter().enumerate() {
        let number = ((i + 1) * 100).to_string();
        game.asks(
            "AI",
            "directiveWaypoint",
            &["Guard", &matrix::print(way), &number],
        );
    }
    // There and back, and then again.
    let mut seen = Vec::new();
    for _ in 0..600 {
        game.wait(0.1);
        let at = game.vm.host.place(bot).position;
        let near = |way: &Vector| (way[0] - at[0]).hypot(way[1] - at[1]) < 1.3;
        if let Some(i) = ways.iter().position(near) {
            if seen.last() != Some(&i) {
                seen.push(i);
            }
        }
    }
    assert!(seen.starts_with(&[0, 1, 2, 1, 0, 1]), "{seen:?}");
    // Once is enough.
    game.asks("AI", "setVar", &["Guard", "pathType", "1"]);
    game.wait(30.);
    let at = game.vm.host.place(bot).position;
    assert!(
        (at[0] - ways[2][0]).hypot(at[1] - ways[2][1]) < 2.,
        "{at:?}"
    );
}
#[test]
#[ignore = "requires the first game"]
fn bots_fight_the_other_team() {
    // How much damage a bot does in some time.
    let harm = |iq: &str, is_enemy: bool| {
        let mut game = Match::begin();
        let own = game.body().team;
        // Where both see each other.
        let own_place = game.body().position;
        let is_free = |at: Vector, up: f32| {
            let [from, to] = [own_place, at].map(|at| matrix::add(at, [0., 0., up]));
            ray::cast(&game.vm.host, from, to, game.body).is_none()
        };
        let start = (0..16)
            .map(|i| (i as f32 * std::f32::consts::TAU / 16.).sin_cos())
            .map(|(x, y)| game.beside(x * 25., y * 25.))
            .find(|at| [0.3, 1., 2.].iter().all(|up| is_free(*at, *up)))
            .unwrap();
        game.bot("Guard", if is_enemy { 1 - own } else { own }, start);
        game.arm("Guard", iq);
        game.vm.set_global("Test::of", game.body.to_string());
        game.vm.eval_text(
            "function Player::onDamage(%this,%type,%value,%pos,%vec,%mom,%vert,%quad,%by) {
                 if (%this == $Test::of) { $Test::sum += %value; $Test::by = %by; }
             }",
        );
        // Without wounds, so that nobody dies.
        let mut was_target = false;
        for _ in 0..250 {
            game.wait(0.1);
            game.vm.host.base_mut(game.body).unwrap().damage = 0.;
            let target = game.asks("AI", "getTarget", &["Guard"]);
            was_target |= target == game.client.to_string();
        }
        let guard = game.asks("AI", "getId", &["Guard"]);
        let sum = game.vm.global("Test::sum").parse().unwrap_or(0.);
        if sum > 0. {
            assert_eq!(&*game.vm.global("Test::by"), &*guard);
        }
        assert_eq!(was_target, is_enemy);
        sum
    };
    let (dumb, clever, own): (f32, f32, f32) =
        (harm("10", true), harm("95", true), harm("95", false));
    println!("damage: {dumb} by a dumb bot, {clever} by a clever one");
    assert_eq!(own, 0.);
    assert!(clever > 0.2 && clever > dumb * 1.5, "{dumb} {clever}");
}
#[test]
#[ignore = "requires the first game"]
fn a_dead_bot_can_come_back() {
    let mut game = Match::begin();
    let start = game.beside(5., 0.);
    let bot = game.bot("Guard", 1 - game.body().team, start);
    let client = game.asks("AI", "getId", &["Guard"]);
    game.vm
        .eval_text("function AI::onDroneKilled(%name) { $Test::died = %name; }");
    let clients = game.vm.host.server.clients.len();
    base::hurt(&mut game.vm, bot, 1, 10., start, [[0.; 3]; 2], 0);
    game.wait(0.1);
    assert!(game.vm.host.base(bot).unwrap().gear.is_dead());
    assert_eq!(&*game.vm.global("Test::died"), "Guard");
    // The name is free, while the body still lies there.
    let new = game.bot("Guard", 0, start);
    assert_ne!(game.asks("AI", "getId", &["Guard"]), client);
    game.wait(60.);
    assert!(game.vm.host.base(bot).is_none(), "the body is gone");
    assert!(game.vm.host.base(new).is_some());
    assert_eq!(game.vm.host.server.clients.len(), clients);
    game.asks("AI", "delete", &["*"]);
    assert_eq!(game.vm.host.server.clients.len(), clients - 1);
}
#[test]
#[ignore = "requires the first game"]
fn a_whole_match_of_capture_the_flag() {
    let mut game = Match::begin();
    let team = game.body().team;
    let [home, away] = [team, 1 - team].map(|team| {
        let flag = game.find("Item", "Flag", team);
        game.vm.host.place(flag).position
    });
    // Both sides have guards at their flags, and players on foot.
    for (side, place) in [(team, home), (1 - team, away)] {
        for i in 0..3 {
            let name = format!("Guard{side}{i}");
            let place = matrix::add(place, [4. + i as f32 * 3., 4., 1.]);
            game.bot(&name, side, place);
            game.arm(&name, "70");
            let way = matrix::print(&matrix::add(place, [0., 8., 0.]));
            game.asks("AI", "directiveWaypoint", &[&name, &way, "100"]);
        }
    }
    let limit = game.number("teamScoreLimit");
    let mission = game.vm.global("missionName");
    let mut deaths = 0;
    let mut score = 0.;
    for _ in 0..400 {
        if game.vm.global("missionName") != mission {
            break;
        }
        score = f32::max(score, game.number(&format!("teamScore{team}")));
        let body = game.vm.host.server.client_by_id(game.client).unwrap().owned;
        let alive = body.filter(|id| {
            let base = game.vm.host.base(*id);
            base.is_some_and(|base| !base.gear.is_dead())
        });
        let Some(body) = alive else {
            deaths += 1;
            game.wait(4.);
            client::watcher_fires(&mut game.vm, game.client, false);
            game.wait(1.);
            continue;
        };
        game.body = body;
        let client = game.client.to_string();
        let carried = game.asks("Player", "getMountedItem", &[&client, "2"]);
        game.put(if carried == "Flag" { home } else { away });
        game.wait(1.);
    }
    println!("{score} of {limit} points, died {deaths} times");
    assert_ne!(game.vm.global("missionName"), mission, "{score} of {limit}");
    game.wait(30.);
    // On the next map everyone is there again, but not the bots.
    client::watcher_fires(&mut game.vm, game.client, false);
    let client = game.vm.host.server.client_by_id(game.client).unwrap();
    assert!(client.owned.is_some());
    assert_eq!(game.vm.host.server.clients.len(), 1);
    let missing: Vec<_> = game.vm.missing.keys().collect();
    assert!(missing.is_empty(), "{missing:?}");
}
