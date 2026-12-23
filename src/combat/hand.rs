//! Route local grenade input through the client, server and armour scripts.
use super::{Combat, World, UP, V};
use crate::script::{
    runtime::{Native, Program, Val},
    Definitions,
};
const PLAYER: u32 = 2;
const CLIENT: u32 = 5;
const ARMOUR: u32 = 6;
const ITEM_BASE: u32 = 100;
const COUNTER: &str = "$mvTriggerCount4";
#[derive(Debug)]
pub(crate) struct Scripts {
    pub(super) concussion: Program,
    pub(super) kit_key: Program,
    pub(super) kit_use: Program,
    key: Program,
    mine_key: Program,
    pub(super) beacon_key: Program,
    pub(super) beacon_use: Program,
    pub(super) beacon_destroyed: Program,
    start: Program,
    end: Program,
    trigger: Program,
}
impl Scripts {
    pub fn read(defs: &Definitions) -> Result<Self, String> {
        Ok(Self {
            concussion: super::concussion::link(defs)?,
            kit_key: Program::load(defs, "useRepairKit")?,
            kit_use: Program::load(defs, "RepairKit::onUse")?,
            key: Program::load(defs, "throwGrenade")?,
            beacon_key: Program::load(defs, "placeBeacon")?,
            beacon_use: Program::load(defs, "Beacon::onUse")?,
            beacon_destroyed: Program::load(defs, "DeployedBeacon::onDestroyed")?,
            mine_key: Program::load(defs, "placeMine")?,
            start: Program::load(defs, "serverCmdStartThrowCount")?,
            end: Program::load(defs, "serverCmdEndThrowCount")?,
            trigger: Program::scene(defs, "Armor::onTrigger", &[], &[(PLAYER, "Player")])?,
        })
    }
}
// ItemData::onCollision can attempt to pick up the thrown datablock.
// It has no inventory slot of its own, unlike the throwable in the kit.
struct Collision<'a> {
    name: &'a str,
    actor: bool,
}
impl Native for Collision<'_> {
    fn method_table(&self, id: u32) -> u32 {
        if self.actor && id > ITEM_BASE {
            PLAYER
        } else {
            id
        }
    }
    fn lookup(&self, key: &str) -> Result<Val, String> {
        match key {
            "armor" => Ok(Val::Text("Armor".into())),
            "$testcheats" => Ok(Val::Num(0.)),
            _ => Err(format!("unknown collision variable {key}")),
        }
    }
    fn field(&self, id: &Val, key: &str) -> Result<Val, String> {
        match (id, key) {
            (Val::Object(ARMOUR), "classname") => Ok(Val::Text("Armor".into())),
            (Val::Object(ITEM_BASE), "classname") => Ok(Val::Empty),
            (_, k) if k == format!("max[{}]", self.name) || k == format!("inv[{}]", self.name) => {
                Ok(Val::Empty)
            }
            _ => Err(format!("unknown collision field {id:?}.{key}")),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        match (id, name, args) {
            (Some(3), "getdatablock", []) => Ok(Object(7)),
            (Some(7), "getname", []) => Ok(Text(self.name.into())),
            (Some(_), "getdatablock", []) => {
                Ok(Object(if self.actor { ARMOUR } else { ITEM_BASE }))
            }
            (Some(_), "getstate", []) if self.actor => Ok(Text("Move".into())),
            (Some(_), "ismounted", []) if self.actor => Ok(Num(0.)),
            _ => Err(format!("unknown item collision {id:?}.{name} {args:?}")),
        }
    }
}
struct Input {
    now: u32,
    cmd: Option<String>,
    names: Vec<String>,
    selected: Option<String>,
}
impl Native for Input {
    fn named_receiver(&self, name: &str) -> Option<u32> {
        self.names
            .iter()
            .position(|n| n.eq_ignore_ascii_case(name))
            .map(|i| ITEM_BASE + i as u32)
    }
    fn lookup(&self, k: &str) -> Result<Val, String> {
        match k {
            "mine" | "grenade" | "beacon" => Ok(Val::Text(k.into())),
            k if k.starts_with("$invgrenade[") || k.starts_with("$nametoinv[") => Ok(Val::Empty),
            _ => Err(format!("unbound grenade variable {k}")),
        }
    }
    fn field(&self, object: &Val, key: &str) -> Result<Val, String> {
        if *object == Val::Object(PLAYER)
            && (key.starts_with("inv[") || key == "grentimer" || key == "minetimer")
        {
            Ok(Val::Empty)
        } else {
            Err(format!("unbound hand field {object:?}.{key}"))
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        match (id, name, args) {
            (None, "commandtoserver", [Text(cmd)]) => self.cmd = Some(cmd.to_lowercase()),
            (None, "getsimtime", []) => return Ok(Num(self.now as f32)),
            (Some(PLAYER), "getobjectmount", []) => return Ok(Num(0.)),
            (Some(i), "getname", []) if i >= ITEM_BASE => {
                return Ok(Text(
                    self.names
                        .get((i - ITEM_BASE) as usize)
                        .ok_or("invalid inventory receiver")?
                        .clone(),
                ))
            }
            (Some(i), "onuse", [Object(PLAYER)]) if i >= ITEM_BASE => {
                self.selected = Some(
                    self.names
                        .get((i - ITEM_BASE) as usize)
                        .ok_or("invalid inventory receiver")?
                        .clone(),
                )
            }
            _ => return Err(format!("unsupported hand call {id:?} {name} {args:?}")),
        }
        Ok(Empty)
    }
}
pub(crate) enum HandEvent<'a> {
    Key { mine: bool, down: bool },
    Command(&'a str),
    Trigger { mine: bool, down: bool },
}
impl Combat {
    pub fn grenade_key(&mut self, down: bool, feet: V, aim: V, velocity: V) -> Result<(), String> {
        self.hand_input(false, down, feet, aim, velocity)
    }
    pub fn hand_input(
        &mut self,
        mine: bool,
        down: bool,
        feet: V,
        aim: V,
        velocity: V,
    ) -> Result<(), String> {
        self.hand_event(HandEvent::Key { mine, down }, feet, aim, velocity)
    }
    pub(crate) fn hand_event(
        &mut self,
        event: HandEvent<'_>,
        feet: V,
        aim: V,
        velocity: V,
    ) -> Result<(), String> {
        let mine = matches!(
            event,
            HandEvent::Key { mine: true, .. } | HandEvent::Trigger { mine: true, .. }
        );
        let counter = if mine { "$mvTriggerCount5" } else { COUNTER };
        let Some(scripts) = self.settings.hand_key.as_ref() else {
            return Ok(());
        };
        if self.status.health <= 0. {
            return Ok(());
        }
        let mut fields = self.hand_key.clone();
        fields.put(PLAYER, "client", Val::Object(CLIENT));
        fields.put(PLAYER, "team", Val::Num(self.range.team(None).into()));
        let old = fields
            .global_value(counter)
            .map(Val::number)
            .transpose()?
            .unwrap_or(0.);
        fields.global(counter, Val::Num(old));
        fields.put(CLIENT, "player", Val::Object(PLAYER));
        fields.put(
            PLAYER,
            "station",
            if self.in_station {
                Val::Num(1.)
            } else {
                Val::Empty
            },
        );
        for (name, n) in &self.stock.items {
            fields.put(PLAYER, &format!("inv[{name}]"), Val::Num(*n as f32));
        }
        let mut input = Input {
            now: self.time_ms,
            cmd: None,
            names: self.stock.items.keys().cloned().collect(),
            selected: None,
        };
        match event {
            HandEvent::Key { down, .. } => {
                (if mine {
                    &scripts.mine_key
                } else {
                    &scripts.key
                })
                .run(
                    &mut input,
                    &mut fields,
                    &[Val::Num(u8::from(down) as f32)],
                )?;
            }
            HandEvent::Command(name) => input.cmd = Some(name.to_ascii_lowercase()),
            HandEvent::Trigger { down, .. } => {
                fields.global(counter, Val::Num(u8::from(down) as f32))
            }
        }
        if let Some(cmd) = input.cmd.take() {
            let program = match cmd.as_str() {
                "startthrowcount" => &scripts.start,
                "endthrowcount" => &scripts.end,
                _ => return Err(format!("unsupported throw command {cmd}")),
            };
            program.run(&mut input, &mut fields, &[Val::Object(CLIENT), Val::Empty])?;
        }
        let count = fields
            .global_value(counter)
            .ok_or("missing trigger")?
            .number()?;
        // The low bit of a Torque trigger count is its current down state.
        if count != old {
            scripts.trigger.run(
                &mut input,
                &mut fields,
                &[
                    Val::Object(ARMOUR),
                    Val::Object(PLAYER),
                    Val::Num(if mine { 5. } else { 4. }),
                    Val::Num(count % 2.),
                ],
            )?;
        }
        match input.selected.as_deref() {
            Some("flaregrenade") => self.throw_player_flare(feet, aim, velocity, &mut fields)?,
            Some(
                name @ ("mine" | "tr2grenade" | "grenade" | "concussiongrenade" | "flashgrenade"
                | "cameragrenade"),
            ) => self.throw_grenade(name, feet, aim, velocity, &mut fields)?,
            _ => {}
        }
        self.hand_key = fields;
        Ok(())
    }
}

const LIMIT: usize = 32;
#[derive(Default)]
pub(crate) struct Grenades {
    items: Vec<Thrown>,
    serial: u32,
    pub whiteout: f32,
    pub mine_report: Option<(V, u32)>,
    mine_count: f32,
    pub cameras: Vec<super::camera::Mounted>,
    pub retired: Vec<super::camera::Mounted>,
    pub destroy_report: Option<V>,
    pub attach_report: Option<V>,
    pub flash_report: Option<V>,
    pub drop_pack: bool,
    pub(super) throw_input: crate::settings::pack_transfer::ThrowInput,
    pub loose: Vec<(
        super::Weapon,
        crate::settings::pack_transfer::weapon::Launch,
    )>,
    pub waves: Vec<[f32; 4]>,
    pub clouds: [crate::trail::Smoke; 7],
}
pub(crate) fn item_bounce(v: V, normal: V, friction: f32, elasticity: f32) -> V {
    let vn = v.dot(normal);
    if vn >= 0. {
        return v;
    }
    let tangent = v.planar(normal);
    let loss = friction * (1. + elasticity) * (-vn);
    tangent * (1. - loss / tangent.length().max(1e-6)).max(0.) - normal * (elasticity * vn)
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Standard,
    Concussion,
    Flash,
    Camera,
    Mine,
}
impl Kind {
    pub(super) fn rules(self, r: &crate::settings::HandGrenade) -> &crate::settings::ThrownItem {
        match self {
            Self::Standard => &r.standard,
            Self::Concussion => &r.concussion,
            Self::Flash => &r.flash,
            Self::Mine => &r.mine,
            Self::Camera => &r.camera,
        }
    }
}
struct Thrown {
    serial: u32,
    immersed: Option<crate::LiquidType>,
    pending: std::collections::VecDeque<mine::Trigger>,
    events: crate::script::events::Events,
    deployed: Option<u64>,
    kind: Kind,
    fields: crate::script::runtime::Fields,
    p: V,
    v: V,
    remaining: u32,
    hidden: bool,
    age_ms: u32,
    resting: bool,
}
impl Grenades {
    // In-flight items and deployed devices live in the mission. Player
    // whiteout, queued disarms and input state belong to the old life.
    pub(super) fn retain_world(&mut self, previous: &mut Self) {
        self.items = std::mem::take(&mut previous.items);
        self.serial = previous.serial;
        self.mine_count = previous.mine_count;
        self.cameras = std::mem::take(&mut previous.cameras);
        self.retired = std::mem::take(&mut previous.retired);
        self.waves = std::mem::take(&mut previous.waves);
        self.clouds = std::mem::take(&mut previous.clouds);
    }

    fn explode(&mut self, cfg: &crate::settings::HandGrenade, point: V, velocity: V, wet: bool) {
        let start = if wet { 2 } else { 0 };
        // Approximate the two authored offsets on opposite sides of the flight path.
        let side = velocity.cross(UP);
        let axis = if side.length() > 0.001 {
            side * (1. / side.length())
        } else {
            V(1., 0., 0.)
        };
        let [a, b] = cfg.offsets[usize::from(wet)];
        for i in start..start + 2 {
            for p in [point, point + axis * a, point - axis * b] {
                self.clouds[i].burst(&cfg.bursts[i], p, UP);
            }
        }
        if wet {
            self.clouds[4].burst(&cfg.bursts[4], point, UP);
        }
    }
    pub fn instances(&self, water: super::Water) -> impl Iterator<Item = [f32; 8]> + '_ {
        self.items
            .iter()
            .filter(|g| !g.hidden && g.kind != Kind::Camera && g.kind != Kind::Mine)
            .map(move |g| {
                [
                    g.p.0,
                    g.p.1,
                    g.p.2,
                    u8::from(water.submerged(g.p)) as f32,
                    g.v.0,
                    g.v.1,
                    g.v.2,
                    0.,
                ]
            })
    }
    pub fn mines(&self) -> impl Iterator<Item = (V, u64)> + '_ {
        self.items
            .iter()
            .filter(|g| g.kind == Kind::Mine && !g.hidden)
            .map(|g| (g.p, g.deployed.unwrap_or(0)))
    }
    pub fn camera_flights(&self) -> impl Iterator<Item = V> + '_ {
        self.items
            .iter()
            .filter(|g| g.kind == Kind::Camera && !g.hidden)
            .map(|g| g.p)
    }
    pub(super) fn full(&self) -> bool {
        self.items.len() >= LIMIT
    }
    pub(super) fn spawn(
        &mut self,
        kind: Kind,
        p: V,
        v: V,
        remaining: u32,
    ) -> &mut crate::script::runtime::Fields {
        // IDs survive compaction of the thrown item list. Keep them exact
        // when TorqueScript treats an object handle as a single precision number.
        self.serial = (self.serial + 1) & 0x7fffff;
        self.items.push(Thrown {
            serial: self.serial,
            immersed: None,
            pending: Default::default(),
            events: Default::default(),
            deployed: None,
            fields: Default::default(),
            kind,
            p,
            v,
            remaining,
            hidden: false,
            age_ms: 0,
            resting: false,
        });
        &mut self.items.last_mut().unwrap().fields
    }
}
impl Combat {
    pub(super) fn step_grenades(
        &mut self,
        world: &World,
        eye: V,
        velocity: &mut V,
        aim: V,
        dt: f32,
        elapsed: u32,
    ) {
        for cloud in &mut self.grenades.clouds {
            cloud.age(dt);
        }
        if let Some(cfg) = &self.settings.grenade {
            // Provisional native decay interval, shared with energy updates.
            self.damage_flash = (self.damage_flash
                - cfg.damage_flash_decrement * dt / crate::movement::ENERGY_INTERVAL)
                .max(0.);
            let fade = cfg.whiteout_decrement * dt / crate::movement::ENERGY_INTERVAL;
            self.grenades.whiteout = (self.grenades.whiteout - fade).max(0.);
            for n in &mut self.range.whiteout {
                *n = (*n - fade).max(0.);
            }
            self.grenades.waves.retain_mut(|w| {
                w[3] += dt;
                w[3] < cfg.wave.life
            });
        }
        for c in &mut self.grenades.cameras {
            c.body.age += elapsed as u64;
        }
        self.grenades.retired.retain_mut(|c| {
            !c.body
                .events
                .advance(elapsed)
                .any(|a| a == crate::script::events::Action::Delete)
        });

        if self.grenades.items.is_empty() {
            return;
        }
        let Some(rules) = self.settings.grenade.clone() else {
            return;
        };
        self.grenades.throw_input = crate::settings::pack_transfer::ThrowInput {
            feet: eye - UP * self.eye_height(),
            size: self.player_size(),
            velocity: *velocity,
            aim,
            ..Default::default()
        };
        let mut mines: Vec<_> = self
            .grenades
            .items
            .iter()
            .filter(|g| g.kind == Kind::Mine && !g.hidden)
            .map(|g| g.p)
            .collect();
        let mut mine_index = 0;
        let mut advance = |combat: &mut Self, g: &mut Thrown| {
            let cfg = g.kind.rules(&rules);
            let ms = g.remaining.min(elapsed);
            g.remaining -= ms;
            if g.hidden {
                return g.remaining > 0;
            }
            let mut sticky = None;
            if !g.resting {
                let step = dt.min(ms as f32 * 0.001);
                g.v.2 -= combat.settings.tuning.gravity * step;
                let delta = g.v * step;
                // Approximate the native owner timeout as for thrown packs.
                let player = (g.age_ms >= 500 && combat.status.health > 0.).then(|| {
                    let half = combat.player_size() * 0.5;
                    (eye + UP * (half.2 - combat.eye_height()), half)
                });
                g.age_ms = g.age_ms.saturating_add(ms);
                if let Some(hit) = combat.sweep(world, g.p, delta, None, player) {
                    let other = if hit.player {
                        PLAYER
                    } else {
                        ITEM_BASE + hit.target.map_or(0, |i| i as u32 + 1)
                    };
                    if g.kind != Kind::Mine {
                        if let Err(e) = cfg.collision.run(
                            &mut Collision {
                                name: &cfg.name,
                                actor: hit.player
                                    || hit
                                        .target
                                        .is_some_and(|i| combat.range.live_ids().any(|a| a == i)),
                            },
                            &mut Default::default(),
                            &[Val::Object(7), Val::Object(3), Val::Object(other)],
                        ) {
                            combat.callback_error = true;
                            eprintln!("Hand grenade collision failed {e}");
                            return false;
                        }
                    }
                    let normal = hit.normal;
                    if g.kind == Kind::Camera
                        && !hit.player
                        && hit.target.is_none()
                        && hit.sensor.is_none()
                        && hit.camera.is_none()
                        && hit.item.is_none()
                        && hit.generator == 0
                        && world
                            .cast_masked(
                                g.p,
                                delta,
                                0,
                                crate::collision::TERRAIN | crate::collision::INTERIOR,
                            )
                            .is_some_and(|(p, _, _)| p == hit.point)
                    {
                        sticky = Some((hit.point, normal));
                    }
                    g.v = item_bounce(g.v, normal, cfg.friction, cfg.elasticity);
                    g.p = hit.point + normal * 0.005;
                    g.resting =
                        normal.2 > 0.6 && g.v.length() < 0.4 && !hit.player && hit.target.is_none();
                } else {
                    g.p = g.p + delta;
                }
            }
            match cfg.liquid.deleted_on_crossing(
                combat.water,
                g.p,
                0.,
                &mut g.immersed,
                &mut g.fields,
            ) {
                Ok(true) => {
                    if g.kind == Kind::Mine {
                        mines.remove(mine_index);
                    }
                    return false;
                }
                Ok(false) => {}
                Err(e) => {
                    combat.callback_error = true;
                    eprintln!("Thrown item liquid callback failed {e}");
                }
            }
            if g.kind == Kind::Mine {
                mine_index += 1;
                if let Some(t) = &mut g.deployed {
                    *t += u64::from(elapsed);
                }
                if g.remaining > 0 {
                    return true;
                }
                let result = combat.mine_step(
                    g,
                    mine::Trigger::Timer,
                    (&mines, mine_index - 1),
                    eye,
                    &rules,
                );
                match result {
                    Ok(Some(blast)) => {
                        if let Err(e) = combat.mine_blast(world, eye, velocity, g.p, blast) {
                            eprintln!("Mine blast failed {e}");
                            combat.callback_error = true;
                        }
                    }
                    Ok(None) => {}
                    Err(e) => {
                        eprintln!("Mine callback failed {e}");
                        combat.callback_error = true;
                        return false;
                    }
                }
                return true;
            }
            if g.kind == Kind::Camera && (sticky.is_some() || g.remaining == 0) {
                let result = combat.camera_callback(&rules, &mut g.fields, sticky, g.v);
                match result {
                    Ok((delete, ms)) => {
                        g.hidden = delete;
                        g.remaining = ms;
                        return ms > 0;
                    }
                    Err(e) => {
                        combat.callback_error = true;
                        eprintln!("Camera grenade callback failed {e}");
                        return false;
                    }
                }
            }
            if g.remaining > 0 {
                return true;
            }
            let result = if g.kind == Kind::Flash {
                combat.flash_blast(world, eye, aim, g.p, &rules)
            } else {
                combat.hand_blast(world, eye, velocity, g.p, cfg)
            };
            match result {
                Ok((destroyed, delay)) => {
                    if destroyed && g.kind == Kind::Flash {
                        combat.grenades.flash_report = Some(g.p);
                        let slot = combat.status.effects[32..]
                            .iter_mut()
                            .max_by(|a, b| a[3].total_cmp(&b[3]))
                            .unwrap();
                        // Same viewer-facing shape and provisional animation as the dry disc.
                        *slot = [
                            g.p.0,
                            g.p.1,
                            g.p.2,
                            -0.56,
                            0.56,
                            0.,
                            0.,
                            super::Weapon::Disc as u32 as f32,
                        ];
                    } else if destroyed {
                        if g.kind == Kind::Concussion {
                            for i in [5, 6] {
                                combat.grenades.clouds[i].burst(&rules.bursts[i], g.p, UP);
                            }
                            if combat.grenades.waves.len() < LIMIT {
                                combat.grenades.waves.push([g.p.0, g.p.1, g.p.2, 0.]);
                            }
                        } else {
                            combat
                                .grenades
                                .explode(&rules, g.p, g.v, combat.water.submerged(g.p));
                        }
                        // Both stock hand-grenade explosions use the dry launcher profile.
                        combat.impact_sound(super::Weapon::Grenade, false, g.p, eye);
                    }
                    g.hidden = true;
                    g.remaining = delay;
                    delay > 0
                }
                Err(e) => {
                    eprintln!("Grenade detonation failed {e}");
                    combat.callback_error = true;
                    false
                }
            }
        };
        // Only detach the item being advanced. Other mines must remain
        // searchable during a grenade or mine explosion. Hits travel with
        // their recipient, so swapping slots cannot redirect pending damage.
        let count = self.grenades.items.len();
        for i in 0..count {
            let mut g = self.grenades.items.swap_remove(i);
            if !advance(self, &mut g) {
                g.hidden = true;
                g.remaining = 0;
            }
            self.grenades.items.push(g);
            self.grenades.items.swap(i, count - 1);
        }
        self.grenades.items.retain(|g| g.remaining > 0);
        self.mine_contacts(eye);
        self.resolve_item_hits(world, eye, velocity);
    }
}

#[test]
fn item_contact_damps_the_slide_without_reversing_it() {
    let v = V(2., 0., -4.);
    assert_eq!(item_bounce(v, UP, 0., 0.5), V(2., 0., 2.));
    assert_eq!(item_bounce(v, UP, 1., 0.5), V(0., 0., 2.));
    assert_eq!(item_bounce(UP, UP, 1., 0.5), UP);
}
#[test]
#[ignore = "local game"]
fn standard_throw_and_fuse() {
    use crate::{Inventory, INSTALLER};
    let (_, s) = Inventory::load_game(std::path::Path::new(INSTALLER)).unwrap();
    let mut c = Combat::new(Default::default(), s.clone());
    c.time_ms = 1200;
    let n = c.stock.items["grenade"];
    assert!(n > 0);
    let mut w = World::empty();
    w.insert(V(-100., -100., 0.), V(100., -100., 0.), V(0., 100., 0.));
    let aim = V(0., 1., 0.);
    c.grenade_key(true, V::default(), aim, V::default())
        .unwrap();
    assert!(c.grenades.items.is_empty());
    c.time_ms += 20;
    c.grenade_key(false, V::default(), aim, V::default())
        .unwrap();
    assert_eq!(c.stock.items["grenade"], n - 1);
    assert_eq!(c.grenades.items[0].remaining, 1500);
    assert!((c.grenades.items[0].v.1 - 5. / 0.7).abs() < 0.001);
    for down in [true, false] {
        c.grenade_key(down, V::default(), aim, V::default())
            .unwrap();
    }
    assert_eq!(c.stock.items["grenade"], n - 1, "throw timeout");
    let mut fast = Combat::new(Default::default(), s.clone());
    fast.time_ms = 1200;
    fast.grenade_key(true, V::default(), aim, V::default())
        .unwrap();
    fast.time_ms += 300;
    fast.grenade_key(false, V::default(), aim, V(7., 0., 0.))
        .unwrap();
    let v = fast.grenades.items[0].v;
    assert!((v - V(2.8, 15., 4.) * (1. / 0.7)).length() < 0.001, "{v:?}");
    let mut wall = World::empty();
    wall.insert(V(-5., 2., -5.), V(5., 2., -5.), V(0., 2., 10.));
    for _ in 0..16 {
        fast.step_grenades(&wall, UP, &mut V::default(), UP, 0.008, 8);
    }
    assert!(fast.grenades.items[0].v.1 < 0.);
    assert_eq!(fast.grenades.items[0].remaining, 1500 - 128);
    c.grenades.whiteout = 1.;
    c.grenades.drop_pack = true;
    let mut respawn = Combat::new_life(c.water, s.clone(), true);
    respawn.retain_flight(&mut c);
    assert!(c.grenades.items.is_empty());
    assert_eq!(respawn.grenades.whiteout, 0.);
    assert!(!respawn.grenades.drop_pack);
    let mut c = respawn;
    assert!(c.range.place(&w, &s.damage, V(2., 5., 10.), UP * -1., 0));
    let mut vel = V::default();
    for _ in 0..187 {
        c.step_grenades(&w, UP, &mut vel, UP, 0.008, 8);
    }
    assert!(!c.grenades.items[0].hidden);
    c.step_grenades(&w, UP, &mut vel, UP, 0.008, 8);
    assert!(!c.callback_error);
    assert!(c.grenades.items[0].hidden);
    assert!(vel.length() > 0.);
    assert_ne!(c.range.damage_level(&s.damage, 0), Some(0.));
    let cfg = s.grenade.as_ref().unwrap();
    for _ in 0..62 {
        c.step_grenades(&w, UP, &mut vel, UP, 0.008, 8);
    }
    assert!(!c.grenades.clouds[0].burst_frame(&cfg.bursts[0]).is_empty());
    assert_eq!(c.grenades.items.len(), 1);
    c.step_grenades(&w, UP, &mut vel, UP, 0.008, 8);
    assert!(c.grenades.items.is_empty());
    let mut wet = Combat::new(
        super::Water {
            x: -10.,
            y: -10.,
            z: 4.,
            width: 20.,
            height: 20.,
            ..Default::default()
        },
        s.clone(),
    );
    wet.grenades.spawn(Kind::Standard, UP, V::default(), 8);
    for _ in 0..6 {
        wet.step_grenades(&w, UP, &mut vel, UP, 0.008, 8);
    }
    assert!(!wet.grenades.clouds[4]
        .burst_frame(&cfg.bursts[4])
        .is_empty());
    assert!(wet.grenades.clouds[0]
        .burst_frame(&cfg.bursts[0])
        .is_empty());
}

#[test]
#[ignore = "local game"]
fn stock_player_throw() {
    use crate::{collision::UP, Inventory, INSTALLER};
    let (_, s) = Inventory::load_game(std::path::Path::new(INSTALLER)).unwrap();
    assert_eq!(s.flare_voice, 0);
    let mut c = Combat::new(Default::default(), s);
    let press = |c: &mut Combat, down| c.grenade_key(down, V::default(), UP, V::default()).unwrap();
    // The default kit carries ordinary grenades, which must not spawn a flare.
    press(&mut c, true);
    press(&mut c, false);
    assert!(c.tracking.flares.position(0).is_none());
    c.queued_loadout = 1;
    c.resupply();
    let count = c.stock.items["flaregrenade"];
    assert!(count > 0, "{:?}", c.stock);
    c.in_station = true;
    press(&mut c, true);
    press(&mut c, false);
    assert_eq!(c.stock.items["flaregrenade"], count);
    c.in_station = false;
    let before = c.inventory_panel.rows.map(|row| row.ammo);
    c.time_ms = 1000;
    c.grenade_key(true, V::default(), UP, V::default()).unwrap();
    assert_eq!(c.stock.items["flaregrenade"], count);
    c.time_ms += 300;
    c.grenade_key(false, V::default(), UP, V::default())
        .unwrap();
    assert_eq!(c.stock.items["flaregrenade"], count - 1);
    let after = c.inventory_panel.rows.map(|row| row.ammo);
    assert_eq!(before.iter().sum::<i32>() - after.iter().sum::<i32>(), 1);
    assert_eq!(c.hand_key.get(PLAYER, "throwstart"), Some(&Val::Num(0.)));
    assert_eq!(c.hand_key.get(PLAYER, "throwstrength"), Some(&Val::Num(0.)));
    let audio = c.flare_audio(V(-2., 0., 1.), 0.);
    assert!(audio.iter().all(|v| *v > 0.), "{audio:?}");
    assert_eq!(c.flare_audio(UP, 0.)[0], 0.);
    assert_eq!(c.flare_audio(V(0., 500., 0.), 0.)[2], 0.);
    for _ in 0..count {
        press(&mut c, true);
        press(&mut c, false);
    }
    assert_eq!(c.stock.items["flaregrenade"], 0);
    assert!(c.tracking.flares.position(count as usize).is_none());
    c.resupply();
    assert_eq!(c.stock.items["flaregrenade"], count);
}
#[test]
#[ignore = "local game"]
fn concussion_throw_and_disarm() {
    use crate::{Inventory, INSTALLER};
    let (_, s) = Inventory::load_game(std::path::Path::new(INSTALLER)).unwrap();
    check_concussion(s, true);
}
#[cfg(test)]
pub(crate) fn check_concussion(s: crate::settings::Settings, loss: bool) {
    use super::Weapon;
    let mut c = Combat::new(Default::default(), s);
    c.queued_loadout = 6;
    c.resupply();
    let n = c.stock.items["concussiongrenade"];
    c.time_ms = 1200;
    for down in [true, false] {
        c.grenade_key(down, V::default(), UP, V::default()).unwrap();
        c.time_ms += 80;
    }
    assert_eq!(c.stock.items["concussiongrenade"], n - 1);
    let g = &mut c.grenades.items[0];
    assert_eq!(g.remaining, 2000);
    g.resting = true;
    g.p = UP * 1.2;
    let weapons = c.weapons.clone();
    let health = c.status.health;
    c.seed = 1;
    let mut vel = V::default();
    let w = World::empty();
    for _ in 0..250 {
        c.step_grenades(&w, UP * 1.95, &mut vel, UP, 0.008, 8);
    }
    assert!(!c.callback_error);
    assert_eq!(health, c.status.health);
    assert!(vel.length() > 0.);
    assert_eq!(c.grenades.waves.len(), 1);
    assert_eq!(c.grenades.drop_pack, loss, "{weapons:?}");
    assert_eq!(c.weapons.len() + usize::from(loss), weapons.len());
    assert_eq!(c.grenades.loose.len(), usize::from(loss));
    if loss {
        let lost = weapons.iter().copied().find(|&w| !c.carries(w)).unwrap();
        assert_eq!(c.grenades.loose[0].0, lost);
        assert!(c.grenades.loose[0].1.velocity.2 > 0.);
        c.grenades.loose.clear();
        c.select(lost);
        assert!(c.unarmed);
        assert!(c.hud_weapon.is_none());
        c.select(c.weapons[0]);
        assert!(!c.unarmed);
        assert_ne!(c.status.weapon, lost);
        c.resupply();
        assert!(c.carries(lost));
        let mut floor = World::empty();
        floor.insert(V(-100., -100., 0.), V(100., -100., 0.), V(0., 100., 0.));
        assert!(c
            .range
            .place(&floor, &c.settings.damage, V(0., 5., 10.), UP * -1., 1));
        c.toggle_return_fire();
        c.seed = 1;
        c.grenades
            .spawn(Kind::Concussion, V(0., 5., 1.), V::default(), 8);
        c.step_grenades(&floor, V(0., 30., 2.), &mut vel, UP, 0.008, 8);
        assert!(!c.callback_error);
        assert!(c.range.disarmed[0]);
        assert_eq!(c.grenades.loose.len(), 1);
        assert_eq!(c.range.frame().disarmed, 1);
        c.clear_targets();
        assert!(!c.range.disarmed[0]);
    }
    assert!(c.carries(c.status.weapon));
    // Weapons outside Armor::applyConcussion's random list take the Game-gated path.
    c.weapons = vec![Weapon::Lance, Weapon::Missile];
    c.status.weapon = Weapon::Lance;
    c.grenades.loose.clear();
    c.seed = 1;
    c.concuss(None, 0., 1., false).unwrap();
    assert_eq!(c.carries(Weapon::Lance), !loss);
    assert_eq!(c.grenades.loose.len(), usize::from(loss));
    c.weapons = vec![Weapon::Lance];
    c.mount_weapon(Weapon::Lance);
    c.grenades.loose.clear();
    c.seed = 1;
    c.concuss(None, 0., 1., false).unwrap();
    assert_eq!(c.unarmed, loss);
    assert_eq!(c.weapons.is_empty(), loss);
    assert_eq!(c.grenades.loose.len(), usize::from(loss));
    if loss {
        assert_eq!(c.hud_weapon, None);
        assert_eq!(c.state_sound(), 0);
        c.input(true);
        c.fire(&w, 0.008, UP, V::default(), UP);
        assert_eq!(c.status.events, 0);
        assert!(!c.trigger);
        c.seed = 1;
        c.concuss(None, 0., 1., false).unwrap();
        assert_eq!(c.grenades.loose.len(), 1);
        c.resupply();
        assert!(!c.unarmed && c.carries(c.status.weapon));
    }
}

#[test]
#[ignore = "local game"]
fn whiteout_throw() {
    let (_, s) = crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    check_flash(s, 1.2);
}
#[cfg(test)]
pub(crate) fn check_flash(s: crate::settings::Settings, cap: f32) {
    let mut c = Combat::new(Default::default(), s);
    c.queued_loadout = 2;
    c.resupply();
    let n = c.stock.items["flashgrenade"];
    c.time_ms = 1200;
    let aim = V(0., 1., 0.);
    for down in [true, false] {
        c.grenade_key(down, V::default(), aim, V::default())
            .unwrap();
        c.time_ms += 100;
    }
    assert_eq!(c.stock.items["flashgrenade"], n - 1);
    let eye = UP * 1.95;
    let point = eye + aim * 10.;
    let g = &mut c.grenades.items[0];
    assert_eq!(g.remaining, 2000);
    g.resting = true;
    g.p = point;
    let w = World::empty();
    let health = c.status.health;
    let mut v = V::default();
    for _ in 0..249 {
        c.step_grenades(&w, eye, &mut v, aim, 0.008, 8);
    }
    assert_eq!(c.grenades.whiteout, 0.);
    c.step_grenades(&w, eye, &mut v, aim, 0.008, 8);
    assert!(!c.callback_error);
    assert_eq!(c.status.health, health);
    assert_eq!(v, V::default());
    assert_eq!(c.grenades.whiteout, 1f32.min(cap));
    assert_eq!(c.grenades.items[0].remaining, 500);
    let cfg = c.settings.grenade.clone().unwrap();
    c.flash_blast(&w, eye, aim, point, &cfg).unwrap();
    assert_eq!(c.grenades.whiteout, cap);
    c.grenades.whiteout = 0.;
    c.flash_blast(&w, eye, aim * -1., point, &cfg).unwrap();
    assert!((c.grenades.whiteout - 0.3).abs() < 0.001);
    let mut wall = World::empty();
    wall.insert(V(-5., 5., -5.), V(5., 5., -5.), V(0., 5., 10.));
    c.grenades.whiteout = 0.;
    c.flash_blast(&wall, eye, aim, point, &cfg).unwrap();
    assert_eq!(c.grenades.whiteout, 0.);
    c.flash_blast(&w, eye, aim, eye + aim * 60., &cfg).unwrap();
    assert!((c.grenades.whiteout - 0.5).abs() < 0.001);
    c.damage_flash = 0.5;
    let before = c.grenades.whiteout;
    for _ in 0..4 {
        c.step_grenades(&w, eye, &mut v, aim, 0.008, 8);
    }
    assert!((0.5 - c.damage_flash - cfg.damage_flash_decrement).abs() < 0.00001);
    assert!((before - c.grenades.whiteout - cfg.whiteout_decrement).abs() < 0.00001);
    assert_eq!(c.grenades.flash_report, Some(point));
    assert!(c.settings.sounds[cfg.flash_voice as usize - 1]
        .path
        .ends_with("grenade_flash_explode.wav"));
    for _ in 0..550 {
        c.step_grenades(&w, eye, &mut v, aim, 0.008, 8);
    }
    assert!(c.grenades.items.is_empty());
    assert_eq!(c.grenades.whiteout, 0.);
}
#[test]
#[ignore = "local game"]
fn sticky_camera() {
    let (_, s) = crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    check_camera(s, 15, crate::movement::CtfTeam::Two);
}
#[cfg(test)]
pub(crate) fn check_camera(
    s: crate::settings::Settings,
    limit: usize,
    side: crate::movement::CtfTeam,
) {
    let mut c = Combat::new(Default::default(), s);
    c.range.side = side;
    c.queued_loadout = 5;
    c.resupply();
    c.time_ms = 1200;
    let n = c.stock.items["cameragrenade"];
    let aim = V(0., 1., 0.);
    for down in [true, false] {
        c.grenade_key(down, V::default(), aim, V::default())
            .unwrap();
        c.time_ms += 80;
    }
    assert_eq!(c.stock.items["cameragrenade"], n - 1);
    assert_eq!(c.grenades.items[0].remaining, 1000);
    let initial = c.grenades.items[0].fields.clone();
    assert_eq!(c.grenades.camera_flights().count(), 1);
    assert_eq!(c.grenades.instances(c.water).count(), 0);
    let mut wall = World::empty();
    wall.insert(V(-5., 2., -5.), V(5., 2., -5.), V(0., 2., 10.));
    for _ in 0..80 {
        c.step_grenades(&wall, UP, &mut V::default(), aim, 0.008, 8);
    }
    assert!(!c.callback_error);
    assert_eq!(c.grenades.cameras.len(), 1);
    assert_eq!(c.grenades.cameras[0].sensor_group, Some(side as u32));
    assert!(c.grenades.cameras[0]
        .barrel
        .eq_ignore_ascii_case("DeployableCameraBarrel"));
    c.camera_command(false).unwrap();
    assert_eq!(c.remote.index, Some(0));
    let (_, view) = c.camera_view(0., [0.; 2], [0.; 3], [0.1, 0.16]).unwrap();
    assert_eq!(view[5], if limit == 15 { 150. } else { 95. });
    c.camera_command(true).unwrap();
    assert_eq!(c.remote.index, None);
    assert!(c.grenades.items.is_empty());
    assert!((c.grenades.cameras[0].body.normal + aim).length() < 0.001);
    assert_eq!(
        c.grenades.attach_report.take(),
        Some(c.grenades.cameras[0].body.point)
    );
    let cfg = c.settings.grenade.clone().unwrap();
    // A later throw must start with its own counter after the first deploys.
    assert_eq!(initial.get(3, "checkcount"), Some(&Val::Num(0.)));
    assert_eq!(c.hand_key.get(3, "checkcount"), None);
    let mut moving = initial.clone();
    for i in 1..=6 {
        let result = c.camera_callback(&cfg, &mut moving, None, UP).unwrap();
        assert_eq!(result, if i < 6 { (false, 1000) } else { (true, 50) });
    }
    assert_eq!(
        c.camera_callback(&cfg, &mut initial.clone(), None, V::default())
            .unwrap(),
        (true, 50)
    );
    for i in 1..limit {
        let n = if i % 2 == 0 { UP } else { UP * -1. };
        assert_eq!(
            c.camera_callback(&cfg, &mut initial.clone(), Some((UP, n)), V::default())
                .unwrap(),
            (true, 50)
        );
        assert!((c.grenades.cameras[i].body.normal - n).length() < 0.001);
    }
    c.grenades.attach_report = None;
    assert_eq!(
        c.camera_callback(&cfg, &mut initial.clone(), Some((UP, UP)), V::default())
            .unwrap(),
        (true, 50)
    );
    assert_eq!(c.grenades.cameras.len(), limit);
    assert!(c.grenades.attach_report.is_none());
    assert!(
        c.pack_notice.line.contains("capacity"),
        "{:?}",
        c.pack_notice.line
    );

    c.camera_command(false).unwrap();
    assert_eq!(c.remote.index, Some(limit - 1));
    let center = c.grenades.cameras[0].body.center();
    let origin = center - aim * 1.5;
    let contact = c.sweep(&wall, origin, aim * 3., None, None).unwrap();
    assert_eq!(contact.camera, Some(0));
    assert!(c
        .ray_cast(&wall, origin, aim * 3., crate::collision::STATIC)
        .is_none());
    assert_eq!(
        c.ray_cast(&wall, origin, aim * 3., crate::collision::TURRET_MASK)
            .unwrap()
            .camera,
        Some(0)
    );
    c.test_blast(
        &wall,
        super::Weapon::Disc,
        center + aim * 1.5,
        crate::settings::Blast {
            damage: 2.,
            radius: 4.,
            kick: 0.,
        },
    );
    assert_eq!(c.grenades.cameras[0].body.damage_level(), 0.);
    let bullet = super::Hit {
        slot: super::Weapon::Chain as usize,
        owner: None,
        amount: 0.01,
        point: contact.point,
        momentum: aim,
    };
    c.direct_hit(&wall, &contact, bullet);
    assert!(c.grenades.cameras[0].body.damage_level() > 0.);
    assert!(c.grenades.cameras[0].body.intact());
    c.direct_hit(
        &wall,
        &contact,
        super::Hit {
            amount: 2.,
            ..bullet
        },
    );
    assert!(!c.grenades.cameras[0].body.intact());
    c.camera_explosions(UP).unwrap();
    assert_eq!(c.remote.index, Some(limit - 2));
    assert_eq!(c.grenades.retired.len(), 1);
    assert_eq!(
        c.grenades.retired[0].body.events.remaining(),
        Some(if limit == 15 { 500 } else { 75 })
    );
    assert_eq!(c.grenades.destroy_report.take(), Some(center));
    c.camera_callback(
        &cfg,
        &mut initial.clone(),
        Some((UP * 20., UP)),
        V::default(),
    )
    .unwrap();
    assert_eq!(c.grenades.cameras.len(), limit);
    c.test_blast(
        &wall,
        super::Weapon::Disc,
        UP,
        crate::settings::Blast {
            damage: 2.,
            radius: 4.,
            kick: 0.,
        },
    );
    c.camera_explosions(UP).unwrap();
    assert_eq!(c.remote.index, None);
    assert_eq!(c.grenades.cameras.len(), 1);
    assert_eq!(c.grenades.retired.len(), limit);
    c.step_grenades(&wall, UP, &mut V::default(), aim, 0.5, 500);
    assert!(c.grenades.retired.is_empty());
    c.camera_command(false).unwrap();
    assert_eq!(c.remote.index, Some(0));
}

#[test]
#[ignore = "local installer"]
fn mine_throw() {
    let (_, s) = crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    check_mine(s, false, crate::movement::CtfTeam::Two);
}
#[cfg(test)]
pub(crate) fn check_mine(s: crate::settings::Settings, slow: bool, side: crate::movement::CtfTeam) {
    let mut c = Combat::new(Default::default(), s);
    c.range.side = side;
    c.queued_loadout = 1;
    c.resupply();
    c.time_ms = 1500;
    let mut w = World::empty();
    w.insert(V(-100., -100., 0.), V(100., -100., 0.), V(0., 100., 0.));
    let throw = |c: &mut Combat, x: f32| {
        for down in [true, false] {
            c.hand_input(true, down, V(x, 0., 0.), UP * -1., V::default())
                .unwrap();
            c.time_ms += 100;
        }
    };
    let step = |c: &mut Combat, n, eye| {
        for _ in 0..n {
            c.step_grenades(&w, eye, &mut V::default(), UP, 0.008, 8);
            c.time_ms += 8;
            assert!(!c.callback_error);
        }
    };
    throw(&mut c, 0.);
    assert_eq!(c.stock.items["mine"], 2);
    let far = UP * 20.;
    step(&mut c, 260, far);
    assert_eq!(c.grenades.mine_count, 1.);
    assert!(c.grenades.items[0].resting);
    assert!(c.grenades.items[0].deployed.is_some());
    let p = c.grenades.items[0].p;
    assert!(p.2.abs() < 0.02);
    throw(&mut c, 4.);
    step(&mut c, 310, far);
    assert_eq!(c.grenades.mine_count, 1.);
    assert_eq!(c.grenades.items.len(), 1);
    assert_eq!(c.grenades.items[0].p, p);
    assert_eq!(
        c.grenades.items[0].fields.get(3, "armed").unwrap().truth(),
        !slow
    );
    // Close enough for the scripted search, outside the contact box.
    let near = p + V(2., 0., 1.);
    let health = c.status.health;
    step(&mut c, 55, near);
    if slow {
        assert_eq!(c.status.health, health);
        assert_eq!(c.grenades.mine_count, 1.);
        step(&mut c, 300, near);
    }
    assert_eq!(c.grenades.mine_count, 0.);
    assert!(c.status.health < health);
    step(&mut c, 90, far);
    assert!(c.grenades.items.is_empty());

    c.resupply();
    let shoot = |c: &mut Combat, x: f32| {
        c.shots[0] = Some(super::Shot {
            reflected: false,
            owner: None,
            weapon: super::Weapon::Chain,
            position: V(x, -2., 0.2),
            velocity: V(0., 425., 0.),
            life: 1.,
        });
        c.tick(0.008, &w, far, &mut V::default(), UP);
        assert!(!c.callback_error);
        assert!(c.shots[0].is_none());
    };
    throw(&mut c, 0.);
    step(&mut c, 250, far);
    shoot(&mut c, 0.);
    step(&mut c, 1, p + UP);
    assert_eq!(
        c.grenades.items[0]
            .fields
            .get(3, "damaged")
            .unwrap()
            .number()
            .unwrap(),
        0.
    );
    assert_eq!(c.grenades.mine_count, 1.);
    step(&mut c, 710, far);
    // A contact detonates during the same tick, even between polls.
    step(&mut c, 1, p + UP);
    assert_eq!(c.grenades.mine_count, 0.);
    assert!(c.grenades.items[0].hidden);
    step(&mut c, 90, far);
    assert!(c.grenades.items.is_empty());
    let mut c = Combat::new(Default::default(), c.settings.clone());
    c.time_ms = 1500;
    c.queued_loadout = 1;
    c.resupply();
    // Place neighbours just beyond the spacing limit. The near edge of
    // each box is still inside the blast. Only a damaged neighbour chains.
    for x in [0., 6.2, 12.4] {
        throw(&mut c, x);
        step(&mut c, 240, far);
    }
    step(&mut c, 680, far);
    assert_eq!(c.grenades.mine_count, 3.);
    for x in [12.4, 6.2, 0.] {
        for _ in 0..if slow { 1 } else { 2 } {
            shoot(&mut c, x);
        }
        assert_eq!(c.grenades.mine_count, 3.);
    }
    // A covered explosion must not finish off the first mine.
    let mut cover = World::empty();
    cover.insert(V(-4., -1., -2.), V(4., -1., -2.), V(0., -1., 5.));
    c.test_blast(
        &cover,
        super::Weapon::Disc,
        V(0., -2., 0.2),
        crate::settings::Blast {
            damage: 1.,
            radius: 4.,
            kick: 0.,
        },
    );
    c.resolve_mine_hits(&cover, far, &mut V::default());
    assert_eq!(c.grenades.mine_count, 3.);
    // Two lethal shots in one tick must not double-dispatch onDestroyed.
    c.shots[1] = Some(super::Shot {
        reflected: false,
        owner: None,
        weapon: super::Weapon::Chain,
        position: V(0., -2., 0.2),
        velocity: V(0., 425., 0.),
        life: 1.,
    });
    shoot(&mut c, 0.);
    assert!(c.shots[1].is_none());
    assert_eq!(c.grenades.mine_count, 0.);
    assert!(c.grenades.items.iter().all(|g| g.hidden));
    assert!(c.mine_boxes().next().is_none());
    step(&mut c, 90, far);
    assert!(c.grenades.items.is_empty());
}
mod mine;

#[test]
#[ignore = "local game"]
fn item_liquid_throws() {
    let (_, s) = crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    check_item_liquids(&s, false);
}

#[cfg(test)]
pub(crate) fn check_item_liquids(s: &crate::settings::Settings, edited: bool) {
    use crate::{settings::item_liquid::test_pool, LiquidType::*};
    let mut world = World::empty();
    world.insert(V(-100., -100., 0.), V(100., -100., 0.), V(0., 100., 0.));
    for (kit, name) in [
        (0, "grenade"),
        (2, "flashgrenade"),
        (6, "concussiongrenade"),
        (5, "cameragrenade"),
        (1, "mine"),
    ] {
        for kind in [
            Water,
            OceanWater,
            RiverWater,
            StagnantWater,
            QuickSand,
            Lava,
            HotLava,
            CrustyLava,
        ] {
            let mut c = Combat::new(test_pool(kind), s.clone());
            if kit != 0 {
                c.queued_loadout = kit;
                c.resupply();
            }
            c.time_ms = 1500;
            let stock = c.stock.items[name];
            for down in [true, false] {
                c.hand_input(name == "mine", down, V::default(), UP * (-1.), V::default())
                    .unwrap();
                c.time_ms += 80;
            }
            assert_eq!(c.stock.items[name], stock - 1);
            assert_eq!(c.grenades.items.len(), 1);
            let step = |c: &mut Combat| {
                c.step_grenades(&world, UP * 20., &mut V::default(), UP, 0.008, 8);
                c.time_ms += 8;
                assert!(!c.callback_error);
            };
            step(&mut c);
            let delete =
                matches!(kind, Lava | HotLava | CrustyLava) || (edited && kind == RiverWater);
            assert_eq!(c.grenades.items.is_empty(), delete, "{name} {kind:?}");
            if delete {
                for _ in 0..520 {
                    step(&mut c);
                }
                assert_eq!(c.grenades.mine_count, 0.);
                assert!(c.grenades.cameras.is_empty());
                assert!(c.grenades.flash_report.is_none());
                assert!(c.grenades.waves.is_empty());
                assert_eq!(c.stock.items[name], stock - 1);
            } else {
                assert_eq!(c.grenades.items[0].immersed, Some(kind));
            }
        }
    }
    // On the same step, the first mine enters lava and the second
    // starts its spacing search on dry ground just across the edge.
    let mut c = Combat::new(test_pool(Lava), s.clone());
    c.queued_loadout = 1;
    c.resupply();
    for x in [19., 21.] {
        c.time_ms += 1500;
        for down in [true, false] {
            c.hand_input(true, down, V(x, 0., 0.), UP * (-1.), V::default())
                .unwrap();
            c.time_ms += 80;
        }
        let g = c.grenades.items.last_mut().unwrap();
        g.p = V(x, 0., 0.01);
        g.resting = true;
        g.remaining = 8;
    }
    assert_eq!(c.grenades.items.len(), 2);
    for _ in 0..25 {
        c.step_grenades(&world, UP * 20., &mut V::default(), UP, 0.008, 8);
    }
    assert!(!c.callback_error);
    assert_eq!(c.grenades.mine_count, 1.);
    assert_eq!(c.grenades.items.len(), 1);
    let (point, _) = c.grenades.mines().next().unwrap();
    assert_eq!(point.0, 21.);
    crate::movement::Simulation::check_pack_liquid(s, edited);
}

#[test]
#[ignore = "requires the local base game installer"]
fn tr2_live_hand() {
    let (inv, mut settings) =
        crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    let mut terrain = inv.terrain("treasureisland").unwrap();
    terrain.configure_player(&inv, &mut settings).unwrap();
    let mut c = Combat::new(Default::default(), settings);
    let mut live = terrain.tr2.take().unwrap();
    live.tick(&mut c, V::default(), 0).unwrap();
    assert!(c.recharge.mounted());
    assert!((c.recharge.rate - c.settings.tuning.armour.recharge - 0.11).abs() < 1e-5);
    assert_eq!(c.stock.items["tr2grenade"], 5);
    let aim = V(0., 1., 0.);
    c.time_ms = 1500;
    c.grenade_key(true, V::default(), aim, V::default())
        .unwrap();
    c.time_ms += 300;
    c.grenade_key(false, V::default(), aim, V::default())
        .unwrap();
    assert_eq!(c.stock.items["tr2grenade"], 4);
    assert_eq!(c.grenades.items[0].remaining, 2000);
    let rules = &c.settings.grenade.as_ref().unwrap().standard;
    for id in [PLAYER, ITEM_BASE + 1] {
        rules
            .collision
            .run(
                &mut Collision {
                    name: &rules.name,
                    actor: true,
                },
                &mut Default::default(),
                &[Val::Object(7), Val::Object(3), Val::Object(id)],
            )
            .unwrap();
    }
    let mut world = World::empty();
    world.insert(V(-100., -100., 0.), V(100., -100., 0.), V(0., 100., 0.));
    for _ in 0..250 {
        c.tick(0.008, &world, UP * c.eye_height(), &mut V::default(), aim);
        assert!(!c.callback_error);
    }
    assert!(c.grenades.items.first().is_some_and(|g| g.hidden));
}
