//! The thrown charge is separate from a loose pack. Its script owns the
//! arming sequence, remote command delay, inventory removal and blast.
use super::{Combat, World, UP, V};
use crate::targets::DamageableItem;
use crate::{
    script::{
        events::{Action, Events},
        runtime::{as_vector, Fields, Native, Val},
    },
    settings::{pack_use::Command, satchel::Scripts, shield, Blast},
};
use std::collections::BTreeMap;
use Val::*;
const PLAYER: u32 = 2;
const CLIENT: u32 = 1;
const PACK: u32 = 3;
const ITEM: u32 = 4;
pub(crate) const DATA: u32 = 5;
const IMAGE: u32 = 6;
const ARMOUR: u32 = 7;

#[derive(Default)]
pub(crate) struct Charge {
    fields: Fields,
    host: Host,
    pending: Vec<super::Hit>,
    resting: bool,
    immersed: Option<crate::LiquidType>,
    age: u64,
}
// Enclose the randomly rotated DTS box in the world axes used by radius searches.
fn world_bounds(point: V, yaw: f32, offset: V, half: V) -> (V, V) {
    let (s, c) = yaw.sin_cos();
    (
        point
            + V(
                c * offset.0 - s * offset.1,
                s * offset.0 + c * offset.1,
                offset.2,
            ),
        V(
            c.abs() * half.0 + s.abs() * half.1,
            s.abs() * half.0 + c.abs() * half.1,
            half.2,
        ),
    )
}

#[test]
fn rotated_item_bounds_preserve_height_and_rotate_offset() {
    let (p, h) = world_bounds(
        UP,
        std::f32::consts::FRAC_PI_2,
        V(1., 2., 3.),
        V(2., 1., 0.5),
    );
    assert!((p - V(-2., 1., 4.)).length() < 1e-5);
    assert!((h - V(1., 2., 0.5)).length() < 1e-5);
}
impl Charge {
    pub fn armed(&self) -> Option<bool> {
        (!self.host.destroy && self.fields.get(PLAYER, "thrownchargeid") == Some(&Object(ITEM)))
            .then(|| self.fields.get(ITEM, "armed").is_some_and(Val::truth))
    }
    pub fn pose(&self) -> Option<(V, f32, u64)> {
        (!self.host.destroy).then_some((self.host.p, self.host.yaw, self.age))
    }
}
#[derive(Default)]
struct Host {
    events: Events,
    p: V,
    v: V,
    yaw: f32,
    seed: u32,
    aim: V,
    half: V,
    center: V,
    velocity: V,
    created: bool,
    removed: bool,
    replacement: Option<crate::settings::Pack>,
    deleted: bool,
    registered: bool,
    throw_sound: bool,
    deploy: bool,
    activate: bool,
    activated: bool,
    unarmed: Option<String>,
    armed_icon: bool,
    clear: bool,
    destroy: bool,
    blast: Option<(Blast, f32)>,
    messages: Vec<Vec<Val>>,
}
struct Runner<'a>(&'a mut Host, &'a Scripts);
impl Native for Runner<'_> {
    fn field(&self, obj: &Val, key: &str) -> Result<Val, String> {
        match (obj, key) {
            // damageObject reads %object.blowingUp with no %object local.
            (Empty, "blowingup") => Ok(Empty),
            _ => Err(format!("unknown satchel field {obj:?}.{key}")),
        }
    }
    fn lookup(&self, name: &str) -> Result<Val, String> {
        match name {
            "satchelcharge" => Ok(Object(PACK)),
            "satchelchargethrown" => Ok(Object(DATA)),
            "itemthrowsound" | "satchelchargeactivatesound" | "destroyed" | "armor" => {
                Ok(Text(name.into()))
            }
            _ => Err(format!("unknown satchel symbol {name}")),
        }
    }
    fn create(&mut self, class: Val, fields: BTreeMap<&str, Val>) -> Result<Val, String> {
        if self.0.created
            || !class.text()?.eq_ignore_ascii_case("Item")
            || fields.get("datablock") != Some(&Object(DATA))
        {
            return Err("invalid satchel item".into());
        }
        let rot = fields.get("rotation").ok_or("missing rotation")?.text()?;
        self.0.yaw = rot
            .split_whitespace()
            .nth(3)
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|n| n.is_finite())
            .ok_or("invalid satchel rotation")?
            .to_radians();
        self.0.created = true;
        Ok(Object(ITEM))
    }
    fn call_method(
        &mut self,
        id: u32,
        name: &str,
        args: &[Val],
        fields: &mut Fields,
    ) -> Result<Val, String> {
        let cfg = self.1;
        match (id, name, args) {
            (PLAYER, "throwobject", [Object(ITEM)]) => {
                cfg.throw
                    .run(self, fields, &[Object(PLAYER), Object(ITEM)])?;
                Ok(Empty)
            }
            (PLAYER, "decinventory", [Object(PACK), Num(1.)]) if !self.0.removed => {
                self.0.removed = true;
                cfg.inventory
                    .run(self, fields, &[Object(PACK), Object(PLAYER), Num(0.)])?;
                Ok(Num(1.))
            }
            _ => self.call(Some(id), name, args),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        let h = &mut self.0;
        match (id, name, args) {
            (None, "getrandom", []) => {
                h.seed = h.seed.wrapping_mul(1664525).wrapping_add(1013904223);
                return Ok(Num(h.seed as f32 / u32::MAX as f32));
            }
            (None, "missioncleanup.add", [Object(ITEM)]) => h.registered = true,
            (Some(PLAYER), "getclassname", []) => return Ok(Text("Player".into())),
            (Some(PLAYER), "getmountedimage", [_]) => return Ok(Num(0.)),
            (Some(PLAYER), "getmountslot", [Object(IMAGE)]) => return Ok(Num(-1.)),
            (Some(PLAYER), "getdatablock", []) => return Ok(Object(ARMOUR)),
            (Some(ITEM), "delete", []) => h.deleted = true,
            (Some(PLAYER), "mountimage", [Object(IMAGE), _]) => {}
            (Some(PACK), "getname", []) => {
                return Ok(Text(
                    crate::settings::pack::ITEMS
                        [h.replacement.unwrap_or(crate::settings::Pack::Satchel) as usize]
                        .into(),
                ))
            }
            (Some(CLIENT), "setbackpackhuditem", [Text(item), Num(1.)]) => {
                h.unarmed = Some(item.clone())
            }
            (Some(PLAYER), "getstate", []) => return Ok(Text("Move".into())),
            (Some(PLAYER), "geteyevector", []) => return Ok(Vector(h.aim)),
            (Some(PLAYER), "getvelocity", []) => return Ok(Vector(h.velocity)),
            (Some(PLAYER), "getworldbox", []) => {
                let V(x, y, z) = h.center - h.half;
                let V(a, b, c) = h.center + h.half;
                return Ok(Text(format!("{x} {y} {z} {a} {b} {c}")));
            }
            (Some(ITEM), "getdatablock", []) => return Ok(Object(DATA)),
            (Some(DATA), "getname", []) => return Ok(Text("SatchelChargeThrown".into())),
            (Some(ITEM), "settransform", [p]) => h.p = as_vector(p)?,
            (Some(ITEM), "applyimpulse", [p, v]) if as_vector(p)? == h.p => {
                h.v = as_vector(v)? * (1. / self.1.mass)
            }
            (Some(ITEM), "setcollisiontimeout", [Object(PLAYER)])
            | (None, "aithrowobject", [Object(ITEM)]) => {}
            (Some(ITEM), "gettransform" | "getposition", []) => return Ok(Vector(h.p)),
            (None, "clientgroup.getcount", []) => return Ok(Num(1.)),
            (None, "clientgroup.getobject", [Num(0.)]) => return Ok(Object(CLIENT)),
            (Some(CLIENT), "play3d", [Text(s), _]) if s.eq_ignore_ascii_case("ItemThrowSound") => {
                h.throw_sound = true
            }
            (None, "messageclient", [Object(CLIENT), ..]) => h.messages.push(args.to_vec()),
            (None, "schedule", [Num(ms), Object(ITEM), Text(s), Object(ITEM)])
                if s.eq_ignore_ascii_case("initArmSatchelCharge") =>
            {
                return h.events.schedule(*ms, Action::SatchelActivate)
            }
            (None, "schedule", [Num(ms), Num(0.), Text(s), Object(ITEM)])
                if s.eq_ignore_ascii_case("armSatchelCharge") =>
            {
                return h.events.schedule(*ms, Action::SatchelArm)
            }
            (Some(ITEM), "playaudio", [Num(1.), Text(s)])
                if s.eq_ignore_ascii_case("SatchelChargeActivateSound") =>
            {
                h.activated = true
            }
            (Some(ITEM), "playthread", [Num(0.), Text(s)]) if s.eq_ignore_ascii_case("deploy") => {
                h.deploy = true
            }
            (Some(ITEM), "playthread", [Num(1.), Text(s)])
                if s.eq_ignore_ascii_case("activate") =>
            {
                h.activate = true
            }
            (None, "commandtoclient", [Object(CLIENT), Text(cmd)])
                if cmd.eq_ignore_ascii_case("setSatchelArmed") =>
            {
                h.armed_icon = true
            }
            (None, "isobject", [v]) => return Ok(Num(matches!(v, Object(_)) as u8 as f32)),
            (Some(ITEM), "getdamagestate", []) => {
                return Ok(Text(if h.destroy { "destroyed" } else { "enabled" }.into()))
            }
            (Some(ITEM), "setdamagestate", [Text(s)]) if s.eq_ignore_ascii_case("destroyed") => {
                h.destroy = true
            }
            (Some(ITEM), "blowup", []) if h.destroy => {}
            (Some(CLIENT), "clearbackpackicon", []) => h.clear = true,
            (
                None,
                "radiusexplosion",
                [Object(ITEM), Vector(p), Num(radius), Num(damage), Num(kick), Object(PLAYER), Num(kind)],
            ) if *p == h.p => {
                h.blast = Some((
                    Blast {
                        radius: *radius,
                        damage: *damage,
                        kick: *kick,
                    },
                    *kind,
                ))
            }
            (Some(ITEM), "schedule", [Num(ms), Text(s)]) if s.eq_ignore_ascii_case("delete") => {
                return h.events.schedule(*ms, Action::Delete)
            }
            _ => {
                return Err(format!(
                    "unsupported satchel operation {id:?} {name} {args:?}"
                ))
            }
        }
        Ok(Empty)
    }
}

impl Combat {
    pub(super) fn replace_charge(&mut self, pack: crate::settings::Pack) -> Result<(), String> {
        let Some(c) = self.charge.as_mut() else {
            return Ok(());
        };
        if c.host.destroy {
            return Ok(());
        }
        let cfg = self
            .settings
            .satchel
            .as_ref()
            .ok_or("missing pack callbacks")?;
        let mut h = Host {
            replacement: Some(pack),
            ..Default::default()
        };
        let mut f = c.fields.clone();
        f.put(ARMOUR, "className", Text("Armor".into()));
        cfg.inventory.run(
            &mut Runner(&mut h, cfg),
            &mut f,
            &[Object(PACK), Object(PLAYER), Num(1.)],
        )?;
        if h.deleted {
            self.charge = None
        }
        Ok(())
    }
    pub(crate) fn charge_command(
        &mut self,
        cmd: Command,
        feet: V,
        aim: V,
        velocity: V,
    ) -> Result<bool, String> {
        let cfg = self
            .settings
            .satchel
            .as_ref()
            .ok_or("missing satchel callbacks")?;
        match cmd {
            Command::Throw => {
                let mut c = Charge::default();
                let h = &mut c.host;
                h.aim = aim;
                h.velocity = velocity;
                h.seed = self.seed;
                h.half = self.player_size() * 0.5;
                h.center = feet + UP * h.half.2;
                let f = &mut c.fields;
                f.put(PLAYER, "client", Object(CLIENT));
                f.put(PACK, "image", Object(IMAGE));
                f.put(DATA, "isInvincible", Num(cfg.invincible as u8 as f32));
                f.put(DATA, "maxDamage", Num(cfg.max_damage));
                f.put(DATA, "armDelay", Num(cfg.delay));
                f.put(DATA, "noTimeout", Num(cfg.no_timeout as u8 as f32));
                f.put(ITEM, "kaboom", Empty);
                cfg.use_item
                    .run(&mut Runner(h, cfg), f, &[Object(PACK), Object(PLAYER)])?;
                if !(h.created
                    && h.registered
                    && h.removed
                    && f.get(PLAYER, "thrownchargeid") == Some(&Object(ITEM)))
                {
                    return Err("incomplete satchel throw".into());
                }
                let eq = self.settings.equipment.as_ref().ok_or("missing pack HUD")?;
                let notice = eq.client_notice(&h.messages)?;
                self.pack_icon = eq
                    .icons
                    .select_name(h.unarmed.as_deref(), &mut self.visibility)?;
                h.messages.clear();
                self.pack_notice = notice;
                self.seed = h.seed;
                self.worn_pack = None;
                let sound = h.throw_sound;
                self.charge = Some(c);
                Ok(sound)
            }
            Command::Detonate { ms, cue } => {
                let c = self.charge.as_mut().ok_or("missing satchel")?;
                if c.host.events.next() != Some(Action::SatchelDetonate) {
                    c.host.events.schedule(ms as f32, Action::SatchelDetonate)?;
                    if cue {
                        self.grenades.mine_report =
                            Some((feet + UP * self.eye_height(), cfg.voices[1]));
                    }
                }
                Ok(false)
            }
        }
    }
    pub(super) fn item_boxes(&self) -> impl Iterator<Item = (DamageableItem, V, V)> + '_ {
        let satchel = self.charge.as_ref().and_then(|charge| {
            let (point, yaw, _) = charge.pose()?;
            let (offset, half) = self.settings.satchel.as_ref()?.bounds;
            let (center, half) = world_bounds(point, yaw, offset, half);
            Some((DamageableItem::Satchel, center, half))
        });
        self.mine_boxes()
            .map(|(i, p, h)| (DamageableItem::Mine(i), p, h))
            .chain(satchel)
            .chain(self.beacon_boxes())
    }

    pub(super) fn hit_item(&mut self, item: DamageableItem, hit: super::Hit) {
        match item {
            DamageableItem::Beacon(i) => self.hit_beacon(i, hit),
            DamageableItem::Mine(i) => self.grenades.hit_mine(i, hit),
            DamageableItem::Satchel => {
                if let Some(c) = &mut self.charge {
                    if !c.host.destroy {
                        c.pending.push(hit);
                    }
                }
            }
        }
    }

    pub(super) fn resolve_item_hits(&mut self, world: &World, eye: V, velocity: &mut V) {
        self.resolve_mine_hits(world, eye, velocity);
        if !self.charge.as_ref().is_some_and(|c| !c.pending.is_empty()) {
            return;
        }
        let mut c = self.charge.take().unwrap();
        if let Err(e) = self.damage_charge(&mut c, world, eye, velocity) {
            self.callback_error = true;
            eprintln!("Satchel damage failed {e}");
        }
        self.charge = Some(c);
        // The charge was absent from its own blast snapshot. Resolve any
        // newly hit mines after the destroyed item has left the search set.
        self.resolve_mine_hits(world, eye, velocity);
    }

    fn damage_charge(
        &mut self,
        c: &mut Charge,
        world: &World,
        eye: V,
        velocity: &mut V,
    ) -> Result<(), String> {
        let cfg = self
            .settings
            .satchel
            .clone()
            .ok_or("missing satchel scripts")?;
        for hit in std::mem::take(&mut c.pending) {
            let kind = self.settings.damage.armour.kinds[hit.slot];
            cfg.damage.run(
                &mut Runner(&mut c.host, &cfg),
                &mut c.fields,
                &[
                    Object(DATA),
                    Object(ITEM),
                    Object(hit.owner.map_or(PLAYER, |i| 50 + i as u32)),
                    Vector(hit.point),
                    Num(hit.amount),
                    Num(kind),
                ],
            )?;
            if c.host.destroy {
                return self.destroy_charge(c, &cfg, world, eye, velocity);
            }
        }
        Ok(())
    }

    fn destroy_charge(
        &mut self,
        c: &mut Charge,
        cfg: &Scripts,
        world: &World,
        eye: V,
        velocity: &mut V,
    ) -> Result<(), String> {
        let h = &mut c.host;
        let f = &mut c.fields;
        // Retire outstanding arm and remote requests before onDestroyed
        // installs the deletion timer.
        h.events = Events::default();
        cfg.destroyed.run(
            &mut Runner(h, cfg),
            f,
            &[Object(DATA), Object(ITEM), Text("Enabled".into())],
        )?;
        let eq = self.settings.equipment.as_ref().ok_or("missing pack HUD")?;
        self.pack_notice = eq.client_notice(&h.messages)?;
        if h.clear {
            self.pack_icon = eq.icons.select(None, &mut self.visibility)?;
        }
        let (blast, kind) = h.blast.take().ok_or("missing satchel blast")?;
        let slot_kind = [shield::SATCHEL, shield::EXPLOSION]
            .into_iter()
            .find(|&i| self.settings.damage.armour.kinds[i] == kind)
            .ok_or("unexpected satchel damage type")?;
        let p = h.p;
        let wet = self.water.submerged(p);
        self.grenades.mine_report = Some((p, cfg.voices[2 + usize::from(wet)]));
        let slot = self.status.effects[32..]
            .iter_mut()
            .max_by(|a, b| a[3].total_cmp(&b[3]))
            .unwrap();
        *slot = [
            p.0,
            p.1,
            p.2,
            -0.56,
            0.56,
            0.,
            0.,
            super::Weapon::Disc as u32 as f32,
        ];
        self.item_blast(world, eye, velocity, p, blast, slot_kind)?;

        Ok(())
    }

    pub(super) fn step_charge(
        &mut self,
        world: &World,
        velocity: &mut V,
        eye: V,
        dt: f32,
        elapsed: u32,
    ) -> Result<(), String> {
        let Some(mut c) = self.charge.take() else {
            return Ok(());
        };
        let cfg = self
            .settings
            .satchel
            .clone()
            .ok_or("missing satchel rules")?;
        let h = &mut c.host;
        if !c.resting && !h.destroy {
            h.v.2 -= self.settings.tuning.gravity * dt;
            let delta = h.v * dt;
            if let Some(hit) = self.sweep(world, h.p, delta, None, None) {
                h.v = super::hand::item_bounce(h.v, hit.normal, cfg.friction, cfg.bounce);
                h.p = hit.point + hit.normal * 0.005;
                c.resting = hit.normal.2 > 0.6 && h.v.length() < 0.4;
            } else {
                h.p = h.p + delta
            }
        }
        if !h.destroy {
            let coverage = self.water.item_coverage(h.p, h.yaw, cfg.bounds);
            let current = (coverage > 0.).then_some(self.water.kind);
            if let Some(kind) = current.filter(|_| current != c.immersed) {
                cfg.enter_liquid.run(
                    &mut Runner(h, &cfg),
                    &mut c.fields,
                    &[
                        Object(DATA),
                        Object(ITEM),
                        Num(coverage),
                        Num(kind as u8 as f32),
                    ],
                )?;
                if h.deleted {
                    return Ok(());
                }
                if h.destroy {
                    self.destroy_charge(&mut c, &cfg, world, eye, velocity)?;
                    self.charge = Some(c);
                    return Ok(());
                }
            }
            c.immersed = current;
        }
        if h.deploy && h.activate {
            c.age += elapsed as u64;
        }
        let actions = h.events.advance(elapsed).collect::<Vec<_>>();
        for action in actions {
            let f = &mut c.fields;
            let eq = self
                .settings
                .equipment
                .as_ref()
                .ok_or("missing equipment")?;
            match action {
                Action::SatchelActivate => {
                    cfg.activate.run(&mut Runner(h, &cfg), f, &[Object(ITEM)])?;
                    if h.activated {
                        self.grenades.mine_report = Some((h.p, cfg.voices[0]));
                    }
                }
                Action::SatchelArm => {
                    cfg.arm.run(&mut Runner(h, &cfg), f, &[Object(ITEM)])?;
                    if h.armed_icon && f.get(PLAYER, "thrownchargeid") == Some(&Object(ITEM)) {
                        self.pack_icon = eq.icons.dispatch("setSatchelArmed", &[])?;
                    }
                }
                Action::SatchelDetonate => {
                    if f.get(PLAYER, "thrownchargeid") != Some(&Object(ITEM)) {
                        continue;
                    }
                    cfg.detonate
                        .run(&mut Runner(h, &cfg), f, &[Object(PLAYER)])?;
                    if h.destroy {
                        self.destroy_charge(&mut c, &cfg, world, eye, velocity)?;
                        break;
                    }
                }
                Action::Delete => return Ok(()),
                _ => return Err("unexpected satchel event".into()),
            }
        }
        self.charge = Some(c);
        Ok(())
    }
}

#[test]
#[ignore = "local installer"]
fn satchel_throw() {
    let (_, s) = crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    check_liquids(&s, false);
    check_charge(s, 650, 100, 8);
}
#[cfg(test)]
pub(crate) fn check_charge(
    s: crate::settings::Settings,
    arm_ticks: usize,
    detonate_ticks: usize,
    rounds: usize,
) {
    use crate::settings::Pack;
    let mut c = Combat::new(Default::default(), s);
    c.queued_loadout = c
        .settings
        .loadouts
        .iter()
        .position(|l| l.name == "INFILTRATOR")
        .unwrap();
    c.queued_repair = false;
    c.resupply();
    assert_eq!(c.worn_pack, Some(Pack::Satchel));
    assert_eq!(
        crate::PLAYER_PATHS[c.pack_icon as usize],
        "textures/gui/hud_new_packsatchel.png"
    );
    let key = |c: &mut Combat| {
        let (_, cmd) = c
            .settings
            .pack_use
            .as_ref()
            .unwrap()
            .input_with_charge(
                true,
                c.worn_pack,
                false,
                false,
                false,
                c.charge.as_ref().and_then(|c| c.armed()),
            )
            .unwrap();
        if let Some(cmd) = cmd {
            c.charge_command(cmd, V::default(), UP * -1., V::default())
                .unwrap();
        }
    };
    let mut w = World::empty();
    w.insert(V(-100., -100., 0.), V(100., -100., 0.), V(0., 100., 0.));
    let step = |c: &mut Combat, n| {
        for _ in 0..n {
            c.step_charge(&w, &mut V::default(), UP * 30., 0.008, 8)
                .unwrap();
        }
    };
    key(&mut c);
    assert!(c.worn_pack.is_none());
    assert_eq!(
        crate::PLAYER_PATHS[c.pack_icon as usize],
        "textures/gui/hud_satchel_unarmed.png"
    );
    assert!(c.visibility.visible("backpackframe"));
    key(&mut c);
    step(&mut c, arm_ticks - 1);
    assert_eq!(c.charge.as_ref().unwrap().armed(), Some(false));
    step(&mut c, 1);
    assert_eq!(c.charge.as_ref().unwrap().armed(), Some(true));
    key(&mut c);
    assert_eq!(
        crate::PLAYER_PATHS[c.pack_icon as usize],
        "textures/gui/hud_satchel_armed.png"
    );
    assert!(c.charge.as_ref().unwrap().age > 0);
    assert!(c
        .range
        .place(&w, &c.settings.damage, V(3., 0., 10.), UP * -1., 0));
    step(&mut c, detonate_ticks - 1);
    assert_eq!(c.charge.as_ref().unwrap().armed(), Some(true));
    step(&mut c, 1);
    assert_eq!(c.charge.as_ref().unwrap().armed(), None);
    assert_eq!(c.pack_icon, 0);
    assert_eq!(c.range.live_boxes().count(), 0);
    assert!(c.pack_notice.line.contains("detonated"));
    step(&mut c, 125);
    assert!(c.charge.is_none());
    c.resupply();
    key(&mut c);
    assert!(c.charge.is_some());
    c.resupply();
    assert!(c.charge.is_none());
    key(&mut c);
    assert!(c.charge.is_some());
    step(&mut c, 200);
    let far = UP * 30.;
    let (_, center, _) = c.item_boxes().next().unwrap();
    let shoot = |c: &mut Combat| {
        c.shots[0] = Some(super::Shot {
            reflected: false,
            owner: None,
            weapon: super::Weapon::Chain,
            position: center - V(0., 2., 0.),
            velocity: V(0., 425., 0.),
            life: 1.,
        });
        c.tick(0.008, &w, far, &mut V::default(), UP);
        assert!(!c.callback_error);
        assert!(c.shots[0].is_none());
    };
    c.range.reset();
    assert!(c
        .range
        .place(&w, &c.settings.damage, V(12., 0., 10.), UP * -1., 0));
    for _ in 1..rounds {
        shoot(&mut c);
    }
    assert_eq!(c.charge.as_ref().unwrap().armed(), Some(false));
    shoot(&mut c);
    assert!(c.item_boxes().next().is_none());
    assert!(c.pack_notice.line.contains("destroyed"));
    // The same nearby light target died from remote detonation above.
    let reduced = c.range.damage_level(&c.settings.damage, 0).unwrap();
    assert!(reduced > 0.);
    assert_eq!(
        c.charge
            .as_ref()
            .unwrap()
            .fields
            .get(PLAYER, "thrownchargeid"),
        Some(&Num(0.))
    );
    assert_eq!(c.range.damage_level(&c.settings.damage, 1), Some(0.));
    assert_eq!(c.pack_icon, 0);
    step(&mut c, 125);
    assert!(c.charge.is_none());
    c.resupply();
    key(&mut c);
    c.range.reset();
    // Two overlapping explosions during the remote countdown must only
    // destroy the charge once. Its old command must not fire afterwards.
    step(&mut c, arm_ticks);
    key(&mut c);
    let (_, point, _) = c.item_boxes().next().unwrap();
    for _ in 0..2 {
        c.mine_blast(
            &w,
            far,
            &mut V::default(),
            point + UP,
            Blast {
                radius: 2.,
                damage: 2.,
                kick: 0.,
            },
        )
        .unwrap();
    }
    c.resolve_item_hits(&w, far, &mut V::default());
    assert!(!c.callback_error);
    assert!(c.item_boxes().next().is_none());
    assert!(c.pack_notice.line.contains("destroyed"));
    let damage = c.range.damage_level(&c.settings.damage, 0);
    assert!((damage.unwrap() - reduced).abs() < 0.001);
    step(&mut c, detonate_ticks);
    assert_eq!(c.range.damage_level(&c.settings.damage, 0), damage);
    assert!(c.pack_notice.line.contains("destroyed"));
    step(&mut c, 125 - detonate_ticks);
    assert!(c.charge.is_none());
    c.resupply();
    key(&mut c);
    c.damage(2.);
    assert!(c.charge.is_none());
}

#[cfg(test)]
pub(crate) fn check_liquids(settings: &crate::settings::Settings, edited: bool) {
    use crate::LiquidType::*;
    let mut w = World::empty();
    w.insert(V(-100., -100., 0.), V(100., -100., 0.), V(0., 100., 0.));
    for kind in [
        Water,
        OceanWater,
        RiverWater,
        StagnantWater,
        Lava,
        HotLava,
        CrustyLava,
        QuickSand,
    ] {
        let water = super::Water {
            kind,
            x: -5.,
            y: -5.,
            width: 10.,
            height: 10.,
            z: 0.4,
            bottom: Some(-1.),
            ..Default::default()
        };
        let mut c = Combat::new(water, settings.clone());
        c.queued_loadout = c
            .settings
            .loadouts
            .iter()
            .position(|l| l.name == "INFILTRATOR")
            .unwrap();
        c.queued_repair = false;
        c.resupply();
        c.charge_command(Command::Throw, UP * 2., UP * (-1.), V::default())
            .unwrap();
        let step = |c: &mut Combat, n| {
            for _ in 0..n {
                c.step_charge(&w, &mut V::default(), UP * 30., 0.008, 8)
                    .unwrap();
            }
        };
        step(&mut c, 1);
        assert_eq!(c.charge.as_ref().unwrap().immersed, None);
        step(&mut c, 60);
        if edited && matches!(kind, RiverWater | Lava) {
            // The altered parent deletes in rivers. The altered override
            // falls through to the original parent deletion in ordinary lava.
            assert!(c.charge.is_none(), "{kind:?}");
            continue;
        }
        let charge = c.charge.as_ref().unwrap();
        match kind {
            Lava | HotLava | CrustyLava => {
                assert!(charge.host.destroy);
                assert!(c.pack_notice.line.contains("detonated"));
                assert_eq!(c.pack_icon, 0);
                step(&mut c, 125);
                assert!(c.charge.is_none());
            }
            QuickSand => {
                assert_eq!(charge.fields.get(PLAYER, "thrownchargeid"), Some(&Num(0.)));
                assert!(charge.pose().is_some());
                step(&mut c, 650);
                assert_eq!(c.charge.as_ref().unwrap().armed(), None);
            }
            _ => {
                assert_eq!(charge.immersed, Some(kind));
                if edited && kind == OceanWater {
                    // The first partial overlap must not be overwritten on
                    // later submerged ticks. Leaving permits another entry.
                    let Some(Num(first)) = charge.fields.get(ITEM, "entrycoverage") else {
                        panic!("parent callback missed entry")
                    };
                    assert!(*first > 0. && *first < 0.5);
                    c.water.z = -2.;
                    step(&mut c, 1);
                    c.water.z = 2.;
                    step(&mut c, 1);
                    assert_eq!(
                        c.charge.as_ref().unwrap().fields.get(ITEM, "entrycoverage"),
                        Some(&Num(1.))
                    );
                }
                assert_eq!(c.charge.as_ref().unwrap().armed(), Some(false));
                step(&mut c, 650);
                assert_eq!(c.charge.as_ref().unwrap().armed(), Some(true));
                c.charge_command(
                    Command::Detonate { ms: 8, cue: false },
                    UP * 30.,
                    UP,
                    V::default(),
                )
                .unwrap();
                step(&mut c, 1);
                assert!(c.charge.as_ref().unwrap().host.destroy);
                assert_eq!(
                    c.grenades.mine_report.unwrap().1,
                    settings.satchel.as_ref().unwrap().voices[3]
                );
            }
        }
    }
}
