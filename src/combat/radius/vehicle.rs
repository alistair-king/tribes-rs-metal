//! Run the vehicle callback and its nested radius search against the same
//! immutable scene. Commit damage and scheduled object operations together.
use super::*;
use std::collections::BTreeMap;
use Val::*;
// Distinct from the local blast target IDs and the mounted device handles.
const STATION_TRIGGER: u32 = 0x9000;

#[derive(Debug)]
pub(crate) struct Scripts {
    destroy: Program,
    avoid: Program,
    data: Fields,
    name: String,
}

impl Scripts {
    pub fn read(defs: &Definitions, name: &str, values: [f32; 3]) -> Result<Self, String> {
        let mut data = Fields::default();
        for (key, value) in ["numMountPoints", "explosionRadius", "explosionDamage"]
            .into_iter()
            .zip(values)
        {
            data.put(SOURCE_DATA, key, Num(value));
        }
        Ok(Self {
            destroy: Program::datablock_with_deferred(
                defs,
                SOURCE_DATA,
                name,
                "onDestroyed",
                &[".damageobject", ".onlosepowerdisabled"],
            )?,
            avoid: Program::datablock(defs, SOURCE_DATA, name, "onAvoidCollisions")?,
            name: name.to_owned(),
            data,
        })
    }
}

#[derive(Debug, Default)]
pub(crate) struct Ejection {
    pub forced: bool,
    pub impulse: V,
    pub damage: Option<(V, f32, usize)>,
}
#[derive(Default, Debug)]
pub(crate) struct Removal {
    pub ejection: Option<Ejection>,
    pub deletes: BTreeMap<u32, u32>,
    pub avoid: Option<u32>,
    pub offset: V,
    pub frozen: bool,
    pub detached: Vec<u32>,
    pub disabled: Vec<u32>,
}
impl Removal {
    pub fn deleted(&self, object: Option<u32>) -> bool {
        self.deletes.get(&object.unwrap_or(SOURCE)) == Some(&0)
    }
    pub fn advance(&mut self, elapsed: u32, scripts: &Scripts, origin: V) -> Result<(), String> {
        if let Some(delay) = self.avoid.take() {
            if delay > elapsed {
                self.avoid = Some(delay - elapsed)
            } else if self.deletes.get(&SOURCE).is_none_or(|ms| delay < *ms) {
                let mut host = Move(origin);
                scripts.avoid.run(
                    &mut host,
                    &mut Fields::default(),
                    &[Object(SOURCE_DATA), Object(SOURCE)],
                )?;
                self.offset = host.0 - origin;
            }
        }
        for t in self.deletes.values_mut() {
            *t = t.saturating_sub(elapsed);
        }
        Ok(())
    }
}

struct Move(V);
impl Native for Move {
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (Some(SOURCE), "gettransform", []) => {
                let V(x, y, z) = self.0;
                Ok(Text(format!("{x} {y} {z} 0 0 1 0")))
            }
            (Some(SOURCE), "settransform", [Text(t)]) => {
                self.0 = as_vector(&Text(
                    t.split_whitespace().take(3).collect::<Vec<_>>().join(" "),
                ))?;
                Ok(Empty)
            }
            _ => Err(format!("unexpected vehicle transform call {name}")),
        }
    }
}

struct Destruction<'a, 'w> {
    scene: &'a mut Scene<'w>,
    name: &'a str,
    mounted: Vec<u32>,
    schedule: Removal,
    pilot: Option<(u32, u32)>,
    seed: u32,
    kinds: &'a [f32],
}
impl Destruction<'_, '_> {
    fn is_pilot(&self, id: u32) -> bool {
        self.pilot.is_some_and(|(_, p)| p == id)
    }
}
impl Native for Destruction<'_, '_> {
    fn lookup(&self, name: &str) -> Result<Val, String> {
        if name == "delete" {
            return Ok(Text(name.into()));
        }
        self.scene.lookup(name)
    }
    fn field(&self, obj: &Val, key: &str) -> Result<Val, String> {
        match (obj, key) {
            (
                Object(SOURCE),
                "lastdamagedby" | "turretobject" | "station" | "turret" | "shield" | "beacon",
            ) => Ok(Empty),
            _ => self.scene.field(obj, key),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        match (id, name, args) {
            (Some(SOURCE_DATA), "getname", []) => return Ok(Text(self.name.into())),
            (Some(SOURCE), "getmountnodeobject", [Num(node)]) => {
                return Ok(self
                    .pilot
                    .filter(|(slot, _)| *slot as f32 == *node && self.schedule.ejection.is_none())
                    .map_or(Num(0.), |(_, id)| Object(id)));
            }
            (Some(id), "ismounted", []) if self.is_pilot(id) => {
                return Ok(Num(u8::from(self.schedule.ejection.is_none()) as f32))
            }
            (Some(id), "getobjectmount", []) if self.is_pilot(id) => return Ok(Object(SOURCE)),
            (Some(ARMOR), "dodismount", [Object(id), forced]) if self.is_pilot(*id) => {
                self.schedule.ejection = Some(Ejection {
                    forced: forced.truth(),
                    ..Default::default()
                });
            }
            (None, "getrandom", []) => {
                return Ok(crate::script::runtime::random_unit(&mut self.seed));
            }
            (Some(id), "gettransform", []) if self.is_pilot(id) => {
                return Ok(Vector(self.scene.body(id)?.center))
            }
            (Some(id), "getclassname", []) if self.is_pilot(id) => {
                return Ok(Text("Player".into()))
            }
            (None, "echo", [_]) => {}
            (Some(id), "applyimpulse", [_, v]) if self.is_pilot(id) => {
                self.schedule
                    .ejection
                    .as_mut()
                    .ok_or("impulse before dismount")?
                    .impulse = as_vector(v)?;
            }
            (Some(id), "damage", [Num(0.), Vector(p), Num(amount), Num(kind)])
                if self.is_pilot(id) =>
            {
                let slot = self
                    .kinds
                    .iter()
                    .position(|k| k == kind)
                    .ok_or("unknown ejection damage type")?;
                self.schedule
                    .ejection
                    .as_mut()
                    .ok_or("damage before dismount")?
                    .damage = Some((*p, *amount, slot));
            }
            (Some(SOURCE), "setfrozenstate", [flag]) => self.schedule.frozen = flag.truth(),
            (Some(SOURCE_DATA), "schedule", [Num(ms), Text(method), Object(SOURCE)])
                if method.eq_ignore_ascii_case("onAvoidCollisions") =>
            {
                self.schedule.avoid = Some(*ms as u32)
            }
            (Some(obj), "schedule", [Num(ms), Text(method)])
                if method.eq_ignore_ascii_case("delete") =>
            {
                self.schedule.deletes.insert(obj, *ms as u32);
            }
            (Some(SOURCE), "unmountobject", [Object(child)]) => self.schedule.detached.push(*child),
            (Some(child), "getdatablock", []) if self.mounted.contains(&child) => {
                return Ok(Object(child))
            }
            (Some(data), "onlosepowerdisabled", [Object(child)]) if data == *child => {
                self.schedule.disabled.push(*child)
            }
            (None, "isobject", [obj]) => return Ok(Num(u8::from(matches!(obj, Object(_))) as f32)),
            (
                Some(data),
                "damageobject",
                [Object(obj), Empty, Vector(p), Num(amount), Num(kind), momentum],
            ) if *p == self.scene.origin
                && *kind == self.scene.kind
                && amount.is_finite()
                && *amount >= 0.
                && data == self.scene.body(*obj)?.target.data() =>
            {
                self.scene.effects.push(Effect::Damage(
                    self.scene.body(*obj)?.target,
                    *amount,
                    as_vector(momentum)?,
                ));
            }
            _ => return self.scene.call(id, name, args),
        }
        Ok(Empty)
    }
}

impl Combat {
    pub(crate) fn take_ejection(&mut self, index: usize) -> Option<Ejection> {
        self.tracking
            .vehicles
            .get_mut(index)?
            .removal
            .as_mut()?
            .ejection
            .take()
    }
    pub(crate) fn crash_damage(&mut self, (point, amount, slot): (V, f32, usize)) {
        self.armour_hit(
            crate::combat::Hit {
                slot,
                point,
                amount,
                owner: None,
                momentum: V::default(),
            },
            None,
        );
    }
    pub(crate) fn destroyed_vehicle(
        &mut self,
        index: usize,
        world: &World,
        eye: V,
        velocity: &mut V,
    ) -> Result<Removal, String> {
        let body = &self.tracking.vehicles[index];
        let scripts = &self.settings.vehicles[&body.model].destruction;
        let point = body.origin;
        let kind = self.settings.damage.armour.kinds[crate::settings::shield::EXPLOSION];
        let mut scene = Scene::new(world, 0, point, kind);
        self.populate(&mut scene, eye, false);
        scene
            .bodies
            .retain(|b| !matches!(b.target,Target::Vehicle(i,_) if i==index));
        let mut fields = scripts.data.clone();
        for name in ["station", "turret", "beacon", "shield"] {
            if let Some(v) = self
                .tracking
                .vehicle_fields
                .get(body.instance.object(), name)
            {
                fields.put(SOURCE, name, v.clone());
                if let ("station", Object(station)) = (name, v) {
                    fields.put(*station, "trigger", Object(STATION_TRIGGER));
                }
            }
        }
        let pilot = if let Some((_, node)) = self.pilot_seat.filter(|(i, _)| *i == index) {
            let player = scene
                .bodies
                .iter()
                .position(|b| b.target == Target::Player)
                .ok_or("missing pilot in scene")?;
            Some((node, FIRST + player as u32))
        } else {
            None
        };
        let mut host = Destruction {
            pilot,
            seed: self.seed,
            kinds: &self.settings.damage.armour.kinds,
            scene: &mut scene,
            name: &scripts.name,
            mounted: body
                .equipment
                .iter()
                .flat_map(|e| e.objects.iter().map(|(id, _)| *id))
                .collect(),
            schedule: Removal::default(),
        };
        scripts.destroy.run_with_budget(
            &mut host,
            &mut fields,
            &[Object(SOURCE_DATA), Object(SOURCE), body.previous.value()],
            40960,
        )?;
        self.seed = host.seed;
        let schedule = host.schedule;
        if let Some(e) = self.tracking.vehicles[index].equipment.as_mut() {
            e.shutdown(
                self.settings
                    .mission
                    .as_ref()
                    .ok_or("missing power scripts")?,
                &schedule.disabled,
            )?;
            e.remove(&schedule);
        }
        self.apply_explosion(scene.effects, None, point, velocity);
        Ok(schedule)
    }
}

#[test]
fn deleting_a_vehicle_cancels_later_movement() {
    let scripts = Scripts {
        destroy: Program::test("(%data,%obj){}"),
        avoid: Program::test(r#"(%data,%obj){%obj.setTransform("1 2 3");}"#),
        data: Fields::default(),
        name: String::new(),
    };
    let mut r = Removal {
        avoid: Some(10),
        deletes: BTreeMap::from([(SOURCE, 5)]),
        ..Default::default()
    };
    r.advance(12, &scripts, V::default()).unwrap();
    assert_eq!(r.offset, V::default());
    assert!(r.deleted(None));
    assert!(r.avoid.is_none());
}
