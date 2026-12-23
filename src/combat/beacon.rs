//! Native BeaconObject methods. Placement, mode changes and team accounting
//! belong to item.cs, including the zero-inventory switch path.
use super::{sensors::Sensor, Combat, World, V};
use crate::{
    script::runtime::{as_vector, vector_text, Fields, Native, Val},
    targets::DamageableItem,
};
use std::collections::BTreeMap;
const DATA: u32 = 1;
const PLAYER: u32 = 2;
const CLIENT: u32 = 3;
const SURFACE: u32 = 4;
const BLOCKED: u32 = 5;

const FIRST: u32 = 100;
pub(super) struct Beacon {
    pub body: Sensor,
    pub marker: bool,
    pub explode: bool,
    id: u32,
    delete: Option<u32>,
}
#[derive(Default)]
pub(super) struct Network {
    pub objects: Vec<Beacon>,
    fields: Fields,
    next: u32,
}
struct Host<'a> {
    combat: &'a Combat,
    world: Option<&'a World>,
    eye: V,
    aim: V,
    selected: bool,
    count: u32,
    spawn: Option<(V, V)>,
    target: Option<u8>,
    change: Option<(u32, bool)>,
    delete: Option<u32>,
    messages: Vec<Vec<Val>>,
}
impl<'a> Host<'a> {
    fn new(combat: &'a Combat) -> Self {
        Self {
            combat,
            world: None,
            eye: V(0., 0., 0.),
            aim: V(0., 0., 0.),
            selected: false,
            count: combat
                .stock
                .items
                .get("beacon")
                .copied()
                .unwrap_or_default(),
            spawn: None,
            target: None,
            change: None,
            delete: None,
            messages: vec![],
        }
    }
    fn cast(&self, start: V, end: V, mask: u32) -> Result<Val, String> {
        let Some(h) =
            self.combat
                .ray_cast(self.world.ok_or("missing scene")?, start, end - start, mask)
        else {
            return Ok(Val::Num(0.));
        };
        let id = if let Some(DamageableItem::Beacon(i)) = h.item {
            self.combat.beacons.objects[i].id
        } else if h.generator != 0
            || h.fixture.is_some()
            || h.sensor.is_some()
            || h.camera.is_some()
        {
            BLOCKED
        } else {
            SURFACE
        };
        Ok(Val::Ray(id, h.point, h.normal))
    }
}
impl Native for Host<'_> {
    fn lookup(&self, k: &str) -> Result<Val, String> {
        use Val::*;
        if let Some(m) = crate::collision::type_mask(k) {
            return Ok(Num(m as f32));
        }
        match k {
            "beacon" => Ok(Object(DATA)),

            "beaconobject" | "deployedbeacon" | "targetbeacon" | "markerbeacon" | "enemy"
            | "friend" | "delete" => Ok(Text(k.into())),
            k if k.starts_with("$teamdeployedcount[") => Ok(Num(0.)),
            _ => Err(format!("unbound beacon name {k}")),
        }
    }
    fn create(&mut self, class: Val, fields: BTreeMap<&str, Val>) -> Result<Val, String> {
        if !class.text()?.eq_ignore_ascii_case("beaconobject")
            || !fields
                .get("datablock")
                .ok_or("missing beacon data")?
                .text()?
                .eq_ignore_ascii_case("deployedbeacon")
        {
            return Err("invalid beacon class".into());
        }
        let position = as_vector(fields.get("position").ok_or("missing position")?)?;
        let rotation = fields.get("rotation").ok_or("missing rotation")?.text()?;
        let q = rotation
            .split_whitespace()
            .map(str::parse::<f32>)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| "invalid rotation")?;
        let [x, y, z, a] = q[..] else {
            return Err("expected axis angle".into());
        };
        let n = crate::script::runtime::basis(V(x, y, z), a.to_radians())?[2];
        self.spawn = Some((position, n));
        Ok(Val::Object(FIRST + self.combat.beacons.next))
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        match (id, name, args) {
            (None, "use", [Object(DATA)]) => self.selected = true,
            (Some(PLAYER), "geteyevector", []) => return Ok(vector_text(self.aim)),
            (Some(PLAYER), "geteyetransform", []) => return Ok(vector_text(self.eye)),
            (Some(DATA), "getname", []) => return Ok(Text("beacon".into())),
            (Some(PLAYER), "decinventory", [Object(DATA), Num(n)]) => {
                self.count = self
                    .count
                    .checked_sub(*n as u32)
                    .ok_or("beacon underflow")?;
                return Ok(Num(self.count as f32));
            }
            (None, "containerraycast", [a, b, m, _]) => {
                return self.cast(as_vector(a)?, as_vector(b)?, m.number()? as u32)
            }
            (Some(i), "gettype", []) => {
                return Ok(Num(if i == SURFACE {
                    crate::collision::INTERIOR
                } else {
                    crate::collision::STATIC
                } as f32))
            }
            (Some(i), "getdatablock", []) => return Ok(Object(i)),
            (Some(i), "getname", []) => {
                return Ok(Text(
                    if i >= FIRST {
                        "deployedbeacon"
                    } else {
                        "staticshape"
                    }
                    .into(),
                ))
            }
            (Some(i), "getbeacontype", []) => {
                let b = self
                    .combat
                    .beacons
                    .objects
                    .iter()
                    .find(|b| b.id == i)
                    .ok_or("unknown beacon")?;
                return Ok(Text(if b.marker { "friend" } else { "enemy" }.into()));
            }
            (Some(i), "setbeacontype", [v]) => {
                self.change = Some((i, v.text()?.eq_ignore_ascii_case("friend")))
            }
            (Some(_), "settarget", [t]) => self.target = Some(t.number()? as u8),
            (Some(_), "playthread", [_, _]) | (None, "missioncleanup.add", [_]) => {}
            (Some(_), "schedule", [ms, method])
                if method.text()?.eq_ignore_ascii_case("delete") =>
            {
                self.delete = Some(ms.number()? as u32)
            }
            (None, "messageclient", [Object(CLIENT), ..]) => self.messages.push(args.to_vec()),
            _ => return Err(format!("unsupported beacon call {id:?}.{name} {args:?}")),
        }
        Ok(Empty)
    }
}
impl Combat {
    pub(crate) fn exchange_beacons(&mut self, other: &mut Self) {
        std::mem::swap(&mut self.beacons, &mut other.beacons)
    }

    pub(crate) fn beacon_frames(&self) -> impl Iterator<Item = crate::movement::BeaconFrame> + '_ {
        self.beacons
            .objects
            .iter()
            .filter(|b| b.body.intact())
            .map(|b| {
                let V(x, y, z) = b.body.point;
                let V(a, c, d) = b.body.normal;
                crate::movement::BeaconFrame {
                    point: [x, y, z],
                    normal: [a, c, d],
                    age: b.body.age,
                    friendly: self.range.team(None) == b.body.team,
                    marker: b.marker,
                }
            })
    }
    pub(crate) fn place_beacon(&mut self, world: &World, eye: V, aim: V) -> Result<(), String> {
        if self.status.health <= 0. || self.in_station {
            return Ok(());
        }
        let Some(s) = self.settings.hand_key.as_ref() else {
            return Ok(());
        };
        let mut h = Host::new(self);
        h.world = Some(world);
        h.eye = eye;
        h.aim = aim;
        let mut f = self.beacons.fields.clone();
        f.put(PLAYER, "client", Val::Object(CLIENT));
        f.put(PLAYER, "team", Val::Num(self.range.team(None) as f32));
        f.put(PLAYER, "inv[beacon]", Val::Num(h.count as f32));
        s.beacon_key.run(&mut h, &mut f, &[Val::Num(1.)])?;
        if !h.selected {
            return Ok(());
        }
        s.beacon_use
            .run(&mut h, &mut f, &[Val::Object(DATA), Val::Object(PLAYER)])?;
        let eq = self
            .settings
            .equipment
            .as_ref()
            .ok_or("missing inventory")?;
        let mut items = self.stock.items.clone();
        items.insert("beacon".into(), h.count);
        let panel = eq.weapons.hand.purchase(&items)?;
        let notice = eq.client_notice(&h.messages)?;
        let Host {
            spawn,
            target,
            change,
            messages,
            ..
        } = h;
        if let Some((point, normal)) = spawn {
            let mut body = Sensor::new(
                point,
                normal,
                self.settings
                    .beacon
                    .as_ref()
                    .ok_or("missing beacon hull")?
                    .1
                    .clone(),
            );
            body.team = target.ok_or("missing beacon team")?;
            self.beacons.objects.push(Beacon {
                body,
                marker: false,
                explode: false,
                id: FIRST + self.beacons.next,
                delete: None,
            });
            self.beacons.next += 1;
        }
        if let Some((id, marker)) = change {
            self.beacons
                .objects
                .iter_mut()
                .find(|b| b.id == id)
                .ok_or("missing beacon")?
                .marker = marker
        }
        self.stock.items = items;
        self.inventory_panel = panel;
        if !messages.is_empty() {
            self.pack_notice = notice
        }
        self.beacons.fields = f;
        Ok(())
    }
    pub(super) fn hit_beacon(&mut self, i: usize, hit: super::Hit) {
        let b = &mut self.beacons.objects[i];
        if !b.body.intact() {
            return;
        }
        b.body.hit(hit, self.time_ms);
        if b.body.intact() {
            return;
        }
        b.explode = true;
        let id = b.id;
        let mut f = self.beacons.fields.clone();
        let mut h = Host::new(self);
        let Some(s) = self.settings.hand_key.as_ref() else {
            return;
        };
        if let Err(e) = s.beacon_destroyed.run(
            &mut h,
            &mut f,
            &[Val::Object(DATA), Val::Object(id), Val::Empty],
        ) {
            eprintln!("Beacon destruction failed {e}");
            return;
        }
        self.beacons.objects[i].delete = h.delete;
        self.beacons.fields = f;
    }
    pub(super) fn advance_beacons(&mut self, dt: u32) {
        let network = &mut self.beacons;
        network.objects.retain_mut(|b| {
            b.body.age += u64::from(dt);
            if let Some(delay) = &mut b.delete {
                *delay = delay.saturating_sub(dt);
                if *delay == 0 {
                    network.fields.take_object(b.id);
                    return false;
                }
            }
            true
        });
    }
    pub(super) fn beacon_boxes(&self) -> impl Iterator<Item = (DamageableItem, V, V)> + '_ {
        self.beacons
            .objects
            .iter()
            .enumerate()
            .filter(|(_, b)| b.body.intact())
            .map(|(i, b)| {
                let half = b.body.hull.half;
                let extent = |v: V| {
                    let V(x, y, z) = b.body.local(v);
                    V(x.abs(), y.abs(), z.abs()).dot(half)
                };
                (
                    DamageableItem::Beacon(i),
                    b.body.center(),
                    V(
                        extent(V(1., 0., 0.)),
                        extent(V(0., 1., 0.)),
                        extent(super::UP),
                    ),
                )
            })
    }
}
#[test]
#[ignore = "local installer"]
fn stock_beacon() {
    let (inv, settings) =
        crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    let mut c = Combat::new(Default::default(), settings);
    let mut w = World::empty();
    w.insert_terrain(V(-10., -10., 0.), V(10., -10., 0.), V(0., 10., 0.));
    let eye = V(0., 0., 1.5);
    let down = V(0., 0., -1.);
    let n = c.stock.items["beacon"];
    assert!(n > 0);
    c.place_beacon(&w, eye, super::UP).unwrap();
    assert!(c.beacons.objects.is_empty());
    c.place_beacon(&w, eye, down).unwrap();
    assert_eq!(c.stock.items["beacon"], n - 1);
    assert_eq!(c.beacons.objects.len(), 1);
    assert!(!c.beacons.objects[0].marker);
    assert!((c.beacons.objects[0].body.point.2 - 0.05).abs() < 1e-4);
    c.status.weapon = super::Weapon::Missile;
    let from = V(0., -65., 1.5);
    let delta = c.beacons.objects[0].body.point - from;
    let aim = delta * (1. / delta.length());
    c.track_missiles(&w, from, aim, 0.032);
    assert!(c.tracking.searching());
    c.stock.items.insert("beacon".into(), 0);
    c.place_beacon(&w, eye, down).unwrap();
    assert!(c.beacons.objects[0].marker);
    c.track_missiles(&w, from, aim, 0.032);
    assert!(!c.tracking.searching());
    c.place_beacon(&w, eye, down).unwrap();
    assert!(!c.beacons.objects[0].marker);
    c.hit_beacon(
        0,
        super::Hit {
            owner: Some(0),
            slot: 0,
            amount: 10.,
            point: eye,
            momentum: V::default(),
        },
    );
    assert_eq!(c.beacons.objects[0].delete, Some(500));
    c.advance_beacons(500);
    assert!(c.beacons.objects.is_empty());
    // Reclaim the slot on destruction, reach the team limit with resupplies,
    // then free a target slot by switching one beacon to marker mode.
    for i in 0..11 {
        c.stock.items.insert("beacon".into(), n);
        c.place_beacon(&w, V(i as f32 * 0.65 - 3., 0., 1.5), down)
            .unwrap();
    }
    assert_eq!(c.beacons.objects.len(), 10);
    assert_eq!(c.stock.items["beacon"], n);
    c.place_beacon(&w, V(-3., 0., 1.5), down).unwrap();
    c.place_beacon(&w, V(3.5, 0., 1.5), down).unwrap();
    assert_eq!(c.beacons.objects.len(), 11);
    crate::player_assets(&inv, &c.settings).unwrap();
}
