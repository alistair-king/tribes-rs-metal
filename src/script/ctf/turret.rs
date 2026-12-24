//! Mission turret bases and their script-selected barrel images.
use super::*;
use crate::{script::Value, Shape};

#[derive(Clone)]
pub(super) struct Mount {
    gun: Option<Gun>,
    pub(super) deployed: bool,
    aim_basis: Option<[V; 3]>,
    pub(super) capacity: f32,
    recharge: f32,
    pub block: String,
    pub barrel: String,
    pub(super) base: Shape,
    activate_ms: u32,
    delay_ms: u32,
    think_ms: u32,
    poll: u32,
    extension: u32,
    idle: u32,
    pub(super) pose: Vec<[f32; 8]>,
    forward: V,
    yaw: f32,
    theta: f32,
    min: f32,
    max: f32,
    turn: f32,
    elevate: f32,
    pub data: u32,
    pub image: u32,
    pub team: u32,
    pub destroyed: bool,
    pub enabled: bool,
    pub powered: bool,
    pub muzzle: V,
    pub valid: Vec<u32>,
    pub target: Option<u32>,
    sensor: Option<crate::settings::pack::Sensor>,
}
impl Mount {
    fn aim_angles(&self, delta: V) -> (f32, f32) {
        let V(x, y, z) = delta;
        let [i, j, k, w] = self.base.rotation;
        let [x, y, z] = crate::shape::rotate([-i, -j, -k, w], [x, y, z]);
        let local = V(x, y, z);
        let V(x, y, z) = self.aim_basis.map_or(local, |[a, b, c]| {
            V(local.dot(a), local.dot(b), local.dot(c))
        });
        let yaw = x.atan2(y).to_degrees();
        let theta = x.hypot(y).atan2(z).to_degrees().clamp(self.min, self.max);
        (yaw, theta)
    }
    fn track(&mut self, delta: V, ms: u32) {
        let (yaw, theta) = self.aim_angles(delta);
        let secs = ms as f32 / 1000.;
        let step = self.turn * secs;
        self.yaw += ((yaw - self.yaw + 180.).rem_euclid(360.) - 180.).clamp(-step, step);
        let step = self.elevate * secs;
        self.theta += (theta - self.theta).clamp(-step, step);
    }
    pub fn read(block: &str, body: &[&str]) -> Result<Self, String> {
        let vector = |key| crate::interior::vector(field(body, key)?).map_err(|e| e.to_string());
        let base = Shape {
            file: String::new(),
            position: vector("position")?,
            scale: vector("scale")?,
            rotation: crate::shape::mission_rotation(field(body, "rotation")?)
                .map_err(|e| e.to_string())?,
        };
        Ok(Self::new(
            block,
            base,
            field(body, "initialBarrel").unwrap_or(""),
        ))
    }
    fn new(block: &str, base: Shape, barrel: &str) -> Self {
        Self {
            gun: None,
            deployed: false,
            aim_basis: None,
            capacity: 0.,
            recharge: 0.,
            activate_ms: 0,
            delay_ms: 0,
            think_ms: 0,
            poll: 0,
            extension: 0,
            idle: 0,
            pose: vec![],
            forward: V::default(),
            yaw: 0.,
            theta: 90.,
            min: 0.,
            max: 0.,
            turn: 0.,
            elevate: 0.,
            data: 0,
            image: 0,
            team: 0,
            destroyed: false,
            enabled: true,
            powered: false,
            muzzle: V::default(),
            valid: vec![],
            target: None,
            sensor: None,
            block: block.to_string(),
            barrel: barrel.into(),
            base,
        }
    }
}
fn text(defs: &Definitions, block: &str, key: &str) -> Result<String, String> {
    match defs.survey.field(block, key)? {
        Value::Symbol(s) | Value::Text(s) | Value::Unresolved(s) => Ok(s.trim_matches('\'').into()),
        _ => Err(format!("invalid {block}.{key}")),
    }
}
pub(super) fn init(defs: &Definitions, h: &mut Host, f: &mut Fields) -> Result<(), String> {
    for id in h.turrets.keys().copied().collect::<Vec<_>>() {
        let block = h.turrets[&id].block.clone();
        let data = h.alloc();
        for key in ["targetTypeTag", "targetNameTag"] {
            f.put(data, key, Text(text(defs, &block, key)?));
        }
        for key in ["deployAmbientThread", "alwaysAmbient"] {
            f.put(data, key, Empty);
        }
        if defs.survey.optional_field(&block, "barrel")?.is_some() {
            f.put(data, "barrel", Text(text(defs, &block, "barrel")?));
        }
        Program::datablock(defs, data, &block, "onAdd")?.run(h, f, &[Object(data), Object(id)])?;
        let image = h.alloc();
        let mount = h.turrets.get_mut(&id).unwrap();
        mount.team = f.get(id, "team").ok_or("missing turret team")?.number()? as u32;
        mount.data = data;
        mount.image = image;
        mount.sensor = Some(crate::settings::pack::Sensor::read(
            defs,
            &text(defs, &block, "sensorData")?,
        )?);
        let Value::Number(radius) = defs.survey.field(&mount.barrel, "attackRadius")? else {
            return Err("missing turret radius".into());
        };
        f.put(image, "attackRadius", Num(*radius as f32));
        let ms = |key| match defs.survey.field(&mount.barrel, key)? {
            Value::Number(n) if n.fract() == 0. && *n >= 1. && *n <= u32::MAX as f64 => {
                Ok(*n as u32)
            }
            _ => Err(format!("invalid {}.{key}", mount.barrel)),
        };
        mount.activate_ms = ms("activationMS")?;
        mount.delay_ms = ms("deactivateDelayMS")?;
        mount.think_ms = ms("thinkTimeMS")?;
        let number = |block: &str, key| match defs.survey.field(block, key)? {
            Value::Number(n) if n.is_finite() => Ok(*n as f32),
            _ => Err(format!("invalid {block}.{key}")),
        };
        mount.capacity = number(&mount.block, "maxEnergy")?;
        mount.recharge = number(&mount.block, "rechargeRate")?;
        mount.min = number(&mount.block, "thetaMin")?;
        mount.max = number(&mount.block, "thetaMax")?;
        mount.turn = number(&mount.barrel, "degPerSecPhi")?;
        mount.elevate = number(&mount.barrel, "degPerSecTheta")?;
        if !(0. ..=180.).contains(&mount.min)
            || !(mount.min..=180.).contains(&mount.max)
            || mount.turn <= 0.
            || mount.elevate <= 0.
        {
            return Err("invalid turret travel".into());
        }
    }
    Ok(())
}
#[derive(Clone)]
pub(super) struct Model {
    pub(super) collision: Arc<[[V; 3]]>,
    id: u32,
    parts: Vec<(Shape, Arc<crate::shape::deploy::rig::Rig>)>,
    tip: Shape,
    pivot: V,
    start: Option<usize>,
}
impl Model {
    pub fn bind(
        &mut self,
        inv: &crate::Inventory,
        mesh: &mut crate::Mesh,
        mut next: usize,
    ) -> std::io::Result<usize> {
        self.start = Some(next);
        for (shape, rig) in &self.parts {
            let start = mesh.vertices.len();
            next = inv.append_fixture(mesh, shape, next, |mesh| rig.bind(mesh, start, next))?;
        }
        Ok(next)
    }
    pub(super) fn damage_joints(&self, h: &Host) -> Option<(u32, std::ops::Range<usize>)> {
        let first = self.start?;
        Some((self.id, first..first + h.turrets[&self.id].pose.len()))
    }
    pub fn sample(&self, h: &Host, out: &mut [[f32; 8]; 120], count: usize) -> usize {
        let Some(start) = self.start else {
            return count;
        };
        let keys = &h.turrets[&self.id].pose;
        let end = start + keys.len();
        out[start..end].copy_from_slice(keys);
        if h.turrets[&self.id].destroyed {
            for key in &mut out[start..end] {
                key[7] = 2.;
            }
        }
        end
    }
    #[cfg(test)]
    pub fn check_aim(&self, host: &Host) {
        let mut t = host.turrets[&self.id].clone();
        let rest = t.muzzle;
        t.extension = t.activate_ms;
        for (yaw, theta) in [
            (0., 90.),
            (90., 90.),
            (-38., 135.),
            (179., t.min),
            (270., t.max),
        ] {
            t.yaw = yaw;
            t.theta = theta;
            self.update(&mut t).unwrap();
            let (s, c) = yaw.to_radians().sin_cos();
            let (r, z) = theta.to_radians().sin_cos();
            let [x, y, z] = crate::shape::rotate(t.base.rotation, [s * r, c * r, z]);
            assert!(
                (t.forward - V(x, y, z)).length() < 0.006,
                "{} {yaw} {theta} {:?}",
                t.barrel,
                t.forward
            );
        }
        assert!((t.muzzle - rest).length() > 0.01);
        t.yaw = 359.;
        t.theta = 90.;
        let [x, y, z] = crate::shape::rotate(t.base.rotation, [20., 0., -20.]);
        t.track(V(x, y, z), 10);
        assert!((t.yaw - 359. - t.turn * 0.01).abs() < 0.001);
        assert!((t.theta - 90. - t.elevate * 0.01).abs() < 0.001);
        t.track(V(x, y, z), 1000);
        self.update(&mut t).unwrap();
        assert!(t.forward.dot(V(x, y, z)) / V(x, y, z).length() > 0.9999);
        t.track(V(0., 0., -10.), 1000);
        assert!(t.theta >= t.min && t.theta <= t.max);
    }
    fn update(&self, t: &mut Mount) -> Result<(), String> {
        let phases = [
            t.extension as f32 / t.activate_ms as f32,
            t.yaw.rem_euclid(360.) / 360.,
            t.theta / 180.,
        ];
        t.pose.clear();
        let mut socket = None;
        for (_, rig) in &self.parts {
            socket = Some(
                rig.sample(phases, socket, &mut t.pose)
                    .map_err(|e| e.to_string())?,
            );
        }
        let [a, b, c, d, x, y, z, _] = socket.ok_or("missing turret base")?;
        let delta = Shape {
            rotation: [a, b, c, d],
            position: [x, y, z],
            scale: [1.; 3],
            file: String::new(),
        };
        let tip = delta.mounted(&self.tip).map_err(|e| e.to_string())?;
        let tip = if t.deployed {
            t.base.mounted(&tip).map_err(|e| e.to_string())?
        } else {
            tip
        };
        let [x, y, z] = tip.position;
        t.muzzle = V(x, y, z);
        let [x, y, z] = crate::shape::rotate(tip.rotation, [0., 1., 0.]);
        t.forward = V(x, y, z);
        Ok(())
    }
}
pub(super) fn models(
    h: &mut Host,
    defs: &Definitions,
    inv: &crate::Inventory,
) -> Result<Vec<Model>, String> {
    let mut out = vec![];
    for (&id, mount) in &mut h.turrets {
        let base = Shape {
            file: text(defs, &mount.block, "shapeFile")?.to_ascii_lowercase(),
            ..mount.base.clone()
        };
        let image = text(defs, &mount.barrel, "shapeFile")?.to_ascii_lowercase();
        // Sentry barrels are part of the base mesh. Their image is a node-only DTS.
        let mut gun = None;
        let tip = if image != "turret_muzzlepoint.dts" {
            let (barrel, tip) = inv
                .weapon_mount(&base.file, 0, [0.; 3], &image)
                .map_err(|e| format!("{image} mount: {e}"))?;
            gun = Some(base.mounted(&barrel).map_err(|e| e.to_string())?);
            tip
        } else {
            inv.shape_node(&base.file, "Mount0")
                .map_err(|e| e.to_string())?
        };
        let collision = inv
            .fixture_collision(&base)
            .map_err(|e| format!("{} collision: {e}", base.file))?
            .into();
        let tip = base.mounted(&tip).map_err(|e| e.to_string())?;
        let mut parts = vec![];
        for (i, shape) in std::iter::once(base).chain(gun).enumerate() {
            let rig = inv
                .turret_rig(&shape, i == 0, mount.deployed)
                .map_err(|e| format!("{}: {e}", shape.file))?;
            parts.push((shape, Arc::new(rig)));
        }
        let [x, y, z] = parts[0].1.pivot().map_err(|e| e.to_string())?;
        let model = Model {
            collision,
            pivot: V(x, y, z),
            id,
            parts,
            tip,
            start: None,
        };
        if mount.deployed {
            model.calibrate(mount)?;
        }
        model.update(mount)?;
        out.push(model);
    }
    Ok(out)
}

#[derive(Clone)]
struct Gun {
    beam: Option<Beam>,
    energy: f32,
    cursor: crate::image_state::Cursor,
    candidate: Option<u32>,
    lock: f32,
}

#[derive(Clone)]
struct Beam {
    id: u32,
    team: u8,
    projector: crate::settings::elf::Projector,
    target: Option<u32>,
    modifier: f32,
    delete_last: bool,
}
impl Mount {
    pub(super) fn reset_beam(&mut self) {
        if self.gun.as_ref().is_some_and(|g| g.beam.is_some()) {
            self.gun = None;
        }
    }
}
use crate::settings::elf::{Contact as BeamEvent, Power, Rules as BeamRules};
impl Beam {
    fn contact(
        &mut self,
        c: &mut crate::combat::Combat,
        rules: &BeamRules,
        who: u32,
        center: V,
        event: BeamEvent,
    ) -> Result<(), String> {
        let peer = (who != PLAYER).then(|| (who - BODY) as usize);
        let team = c.range.team(peer);
        let mut local = Power::new(
            c.settings.tuning.armour.capacity,
            c.recharge.rate + self.modifier,
        );
        local.level = c.energy;
        let (power, pos, dead) = if let Some(i) = peer {
            c.range.power(i)
        } else {
            (&mut local, center, c.status.health <= 0.)
        };
        let result = self
            .projector
            .contact(rules, power, pos, dead, team, event)?;
        if peer.is_none() {
            self.modifier = local.rate - c.recharge.rate;
        }
        if result.shield {
            if let Some(i) = peer {
                c.range.shield_flash(i)
            } else {
                c.shield_flash = 1.;
            }
        }
        if let Some(mut hit) = result.hit {
            hit.slot = crate::settings::shield::TURRET_ELF;
            hit.owner = Some(crate::combat::Hit::turret_owner(self.team));
            c.turret_elf_hit(self.id, peer, hit);
        }
        Ok(())
    }
    fn release(
        &mut self,
        c: &mut crate::combat::Combat,
        rules: &BeamRules,
        center: V,
    ) -> Result<(), String> {
        if let Some(old) = self.target.take() {
            self.contact(c, rules, old, center, BeamEvent::Release)?;
        }
        Ok(())
    }
}
// For straight shots solve |delta + velocity*t| = speed*t. Express
// the positive closing speed along the line of sight to avoid a
// singularity when target and projectile speeds coincide.
fn intercept(delta: V, velocity: V, speed: f32, life: f32) -> Option<f32> {
    let distance = delta.length();
    if distance == 0. || speed <= 0. {
        return None;
    }
    let axis = delta * distance.recip();
    let lateral = velocity.planar(axis);
    let square = speed * speed - lateral.dot(lateral);
    if square < 0. {
        return None;
    }
    let closing = square.sqrt() - velocity.dot(axis);
    if closing <= 0. {
        return None;
    }
    let time = distance / closing;
    (time <= life).then_some(time)
}

fn linear_speed(
    c: &crate::combat::Combat,
    spec: &crate::settings::turret::Barrel,
    at: V,
) -> Option<f32> {
    if spec.elf.is_some() || spec.flight.is_some() {
        None
    } else if c.water.submerged(at) {
        Some(spec.bolt.wet)
    } else {
        Some(spec.bolt.dry)
    }
}

#[test]
fn linear_intercept() {
    let d = V(0., 40., 0.);
    let lateral = V(30., 0., 0.);
    assert_eq!(intercept(d, lateral, 50., 1.), Some(1.));
    assert_eq!(intercept(d, lateral, 50., 0.99), None);
    assert_eq!(intercept(d, V(0., -50., 0.), 50., 1.), Some(0.4));
    assert_eq!(intercept(d, V(0., 50., 0.), 50., 10.), None);
    assert_eq!(intercept(d, lateral, 20., 10.), None);
    assert_eq!(intercept(d, lateral, -1., 10.), None);
}

pub(super) fn fire_turrets(
    h: &mut Host,
    c: &mut crate::combat::Combat,
    world: &crate::collision::World,
    dt: f32,
) -> Result<[bool; 2], String> {
    let mut locked = [false; 2];
    c.turret_beams.clear();
    c.elf_modifier = 0.;
    let player = (!h.dead).then_some((h.center, c.player_size() * 0.5));
    for (&id, t) in &mut h.turrets {
        let Some(spec) = c
            .settings
            .turret_images
            .iter()
            .find(|b| b.graph.name.eq_ignore_ascii_case(&t.barrel))
            .cloned()
        else {
            continue;
        };
        let gun = t.gun.get_or_insert_with(|| Gun {
            beam: None,
            energy: t.capacity,
            candidate: None,
            lock: 0.,
            cursor: spec.graph.start(false),
        });
        let hull = c.fixtures.iter().position(|body| body.id == id);
        if let Some(i) = hull {
            gun.energy = c.fixtures[i].state.energy;
        }
        let operational = t.powered && t.enabled;
        if operational {
            gun.energy =
                (gun.energy + dt * t.recharge / crate::movement::ENERGY_INTERVAL).min(t.capacity);
        }
        let mut down = operational
            && t.extension == t.activate_ms
            && t.target.is_some_and(|who| {
                // Fire only when the animated muzzle line reaches the selected body.
                let (center, velocity) = if who == PLAYER {
                    (h.center, h.velocity)
                } else if let Some(p) = who.checked_sub(BODY).and_then(|i| h.actors.get(i as usize))
                {
                    (p.state.center, p.state.velocity)
                } else {
                    return false;
                };
                let delta = center - t.muzzle;
                if spec.elf.as_ref().is_some_and(|r| delta.length() > r.range) {
                    return false;
                }
                if let Some(seek) = &spec.seek {
                    let heat = c
                        .tracking
                        .target_heat((who != PLAYER).then(|| (who - BODY) as usize));
                    if delta.length() < seek.near
                        || heat < seek.min_heat
                        || delta.length() > seek.radius
                        || t.forward.dot(delta) < seek.cosine * delta.length()
                    {
                        return false;
                    }
                }
                if let Some(speed) = linear_speed(c, &spec, t.muzzle) {
                    let Some(time) = intercept(delta, velocity, speed, spec.bolt.life) else {
                        return false;
                    };
                    if velocity != V::default() {
                        // Sweep in the moving target's frame, then check cover
                        // in world space up to the first point of contact.
                        let (peer, half) = if who == PLAYER {
                            let Some((_, half)) = player else {
                                return false;
                            };
                            (None, half)
                        } else {
                            let i = (who - BODY) as usize;
                            let Some((_, _, half)) = c.range.live_boxes().find(|b| b.0 == i) else {
                                return false;
                            };
                            (Some(i), half)
                        };
                        let shot = t.forward * (speed * time);
                        let Some((fraction, _)) = crate::targets::intersect(
                            center,
                            half,
                            t.muzzle,
                            shot - velocity * time,
                        ) else {
                            return false;
                        };
                        return c
                            .sweep(
                                world,
                                t.muzzle,
                                shot * fraction,
                                peer,
                                player.filter(|_| peer.is_some()),
                            )
                            .is_none();
                    }
                }
                let ray = t.forward * delta.length();
                c.sweep(world, t.muzzle, ray, None, player)
                    .is_some_and(|hit| {
                        if who == PLAYER {
                            hit.player
                        } else {
                            hit.target == Some((who - BODY) as usize)
                        }
                    })
            });
        if let Some(seek) = &spec.seek {
            let candidate = t.target.filter(|_| down);
            if gun.candidate != candidate {
                gun.lock = 0.;
                gun.candidate = candidate;
            }
            if down {
                gun.lock += dt;
            }
            down &= gun.lock >= seek.seconds;
            locked[0] |= down && candidate == Some(PLAYER);
            locked[1] |= down && candidate == Some(BODY);
        }
        let ammo = spec.fire.values().all(|fire| fire.available(0, gun.energy));
        spec.graph
            .advance_scripted(&mut gun.cursor, dt, ammo, operational, down, |slot| {
                if let Some(rules) = spec.elf.as_ref().filter(|r| r.end.slot == slot) {
                    if let Some(mut beam) = gun.beam.take() {
                        beam.release(c, rules, h.center)?;
                        beam.projector.end(rules, beam.delete_last)?;
                    }
                }
                if let Some(fire) = spec.fire.get(&slot).filter(|_| operational) {
                    let mut context = crate::fire::FireContext::default();
                    if spec.flight.is_some() {
                        use crate::fire::{Lock, Target};
                        context.lock = t.target.map(|who| {
                            Lock::Object(if who == PLAYER {
                                Target::Local
                            } else {
                                Target::Armour((who - BODY) as usize)
                            })
                        });
                    }
                    if let Some(shot) = fire.invoke_with(
                        crate::fire::Input {
                            origin: t.muzzle,
                            aim: t.forward,
                            ammo: 0,
                            seed: id,
                            time_ms: h.timers.now_ms() as u32,
                            previous: false,
                            cloaked: false,
                            energy: gun.energy,
                        },
                        &mut context,
                    )? {
                        gun.energy = shot.energy;
                        if let Some(rules) = &spec.elf {
                            let mut projector = crate::settings::elf::Projector::default();
                            projector.start(rules, t.team as u8);
                            gun.beam = Some(Beam {
                                id,
                                team: t.team as u8,
                                projector,
                                target: None,
                                modifier: 0.,
                                delete_last: fire.delete_last(),
                            });
                        } else if spec.flight.is_some() {
                            c.turret_missile(id, t.team as u8, shot, context.guidance, &spec);
                        } else {
                            c.turret_bolt(id, t.team as u8, shot.origin, shot.direction, &spec);
                        }
                    }
                }
                Ok((operational, down))
            })?;
        if let (Some(beam), Some(rules)) = (&mut gun.beam, &spec.elf) {
            let target = t.target.filter(|_| down);
            if target != beam.target {
                beam.release(c, rules, h.center)?;
            }
            if let Some(who) = target {
                let event = if beam.target.is_none() {
                    BeamEvent::Acquire
                } else {
                    BeamEvent::Elapsed((dt * 1000.).round() as u32)
                };
                beam.target = target;
                beam.contact(c, rules, who, h.center, event)?;
                if beam.projector.active {
                    let V(x, y, z) = if who == PLAYER {
                        c.elf_modifier += beam.modifier;
                        h.center
                    } else {
                        h.actors[(who - BODY) as usize].state.center
                    };
                    let V(a, b, d) = t.muzzle;
                    c.turret_beams.push((
                        [x, y, z, 1., a, b, d, 3.],
                        [beam.projector.sound(), beam.projector.hit_sound()],
                    ));
                }
            }
        }
        if let Some(i) = hull {
            c.fixtures[i].state.energy = gun.energy;
        }
        let voice = std::mem::take(&mut gun.cursor.pending_sound);
        if voice != 0 && !c.settings.sounds[voice as usize - 1].looping {
            c.turret_sound(id, voice, t.muzzle);
        }
    }
    Ok(locked)
}

pub(super) fn power(h: &mut Host, stations: &crate::station::Stations) {
    for t in h.turrets.values_mut() {
        t.powered = t.deployed || stations.turret_power(t.base.position).unwrap_or(false);
        if !t.powered {
            t.target = None;
        }
    }
}
pub(super) fn select(
    h: &mut Host,
    f: &mut Fields,
    program: &Program,
    world: &crate::collision::World,
    c: &crate::combat::Combat,
    ms: u32,
    models: &[Model],
) -> Result<(), String> {
    let mut due = vec![];
    for model in models {
        let id = model.id;
        let t = h.turrets.get_mut(&id).unwrap();
        let hull = c.fixtures.iter().find(|body| body.id == id);
        t.enabled = hull.is_none_or(|body| body.enabled());
        t.destroyed = hull.is_some_and(|body| !body.intact());
        if !t.enabled {
            t.target = None;
        }
        let previous = (t.extension, t.yaw, t.theta);
        if t.target.is_some() {
            t.idle = 0;
            t.extension = t.extension.saturating_add(ms).min(t.activate_ms);
        } else {
            let wait = if t.powered && t.enabled {
                t.delay_ms.saturating_sub(t.idle)
            } else {
                0
            };
            t.idle = t.idle.saturating_add(ms);
            t.extension = t.extension.saturating_sub(ms.saturating_sub(wait));
        }
        let at = match t.target {
            Some(PLAYER) => Some((h.center, h.velocity)),
            Some(body) if body >= BODY => h
                .actors
                .get((body - BODY) as usize)
                .map(|p| (p.state.center, p.state.velocity)),
            _ => None,
        };
        if t.extension == t.activate_ms {
            if let Some((at, velocity)) = at {
                let time = c
                    .settings
                    .turret_images
                    .iter()
                    .find(|b| b.graph.name.eq_ignore_ascii_case(&t.barrel))
                    .and_then(|spec| {
                        let speed = linear_speed(c, spec, t.muzzle)?;
                        intercept(at - t.muzzle, velocity, speed, spec.bolt.life)
                    })
                    .unwrap_or_default();
                t.track(
                    at + velocity * time - model.pivot,
                    ms.saturating_sub(t.activate_ms - previous.0),
                );
            }
        } else if t.extension < previous.0 {
            let ratio = t.extension as f32 / previous.0 as f32;
            t.yaw = ((t.yaw + 180.).rem_euclid(360.) - 180.) * ratio;
            t.theta = 90. + (t.theta - 90.) * ratio;
        }
        if previous != (t.extension, t.yaw, t.theta) {
            model.update(t)?;
        }
        t.poll = t.poll.saturating_add(ms);
        if t.enabled && t.poll >= t.think_ms {
            t.poll %= t.think_ms;
            due.push(id);
        }
    }
    for id in due {
        let t = h.turrets.get_mut(&id).unwrap();
        let data = t.data;
        t.valid.clear();
        let sensor = t.sensor.as_ref().ok_or("missing turret sensor")?;
        let mut observe = |who, center: V, speed: f32, cloak, jam| {
            let delta = center - t.muzzle;
            if sensor.detects(delta.length(), speed, cloak, jam)
                && world.cast(t.muzzle, delta).is_none()
            {
                t.valid.push(who);
            }
        };
        if !h.dead {
            observe(
                PLAYER,
                h.center,
                h.velocity.length(),
                c.concealed(),
                c.jamming,
            );
        }
        for (i, p) in h.actors.iter().enumerate() {
            if p.state.death.is_none() {
                observe(
                    BODY + i as u32,
                    p.state.center,
                    p.state.velocity.length(),
                    false,
                    false,
                );
            }
        }
        if t.target.is_some_and(|body| !t.valid.contains(&body)) {
            t.target = None;
        }
        program.run(h, f, &[Object(data), Object(id)])?;
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn check(map: &str, h: &Host, f: &Fields) {
    // Independent counts from the eleven mission files, in barrel order below.
    let expected = match map {
        "archipelago" => [2, 0, 0, 0, 0],
        "dangerouscrossing_nef" | "minotaur" => [0, 2, 4, 0, 0],
        "raindance_nef" => [0, 4, 0, 2, 0],
        "titan" => [0, 0, 0, 0, 4],
        "tombstone" => [0, 2, 4, 2, 0],
        "riverdance" => [0, 4, 0, 0, 0],
        "katabatic" => [2, 2, 2, 0, 0],
        "dusttodust" => [0, 0, 2, 0, 0],
        "beggarsrun" => [0, 2, 2, 0, 0],
        "sanctuary" => [0, 2, 0, 0, 0],
        _ => panic!("unknown turret layout {map}"),
    };
    assert_eq!(h.turrets.len(), expected.iter().sum::<usize>(), "{map}");
    let barrels = [
        "AABarrelLarge",
        "PlasmaBarrelLarge",
        "SentryTurretBarrel",
        "MissileBarrelLarge",
        "ELFBarrelLarge",
    ];
    assert_eq!(
        barrels.map(|name| h
            .turrets
            .values()
            .filter(|t| t.barrel.eq_ignore_ascii_case(name))
            .count()),
        expected,
        "{map}"
    );
    for &id in h.turrets.keys() {
        assert_eq!(f.get(id, "target"), Some(&Num(id as f32)), "{map}");
        assert!(matches!(f.get(id, "team"), Some(Num(1. | 2.))));
    }
}

/// Load unplaced turrets once in model space. Their data/image fields are
/// shared, but each deployment gets a fresh object, gun and animation state.
pub(super) fn templates(
    h: &mut Host,
    f: &mut Fields,
    defs: &Definitions,
    inv: &crate::Inventory,
) -> Result<Vec<(Mount, Model)>, String> {
    let mission = std::mem::take(&mut h.turrets);
    for block in crate::combat::turrets::DEPLOYED {
        let id = h.alloc();
        let mut t = Mount::new(
            block,
            Shape {
                file: String::new(),
                position: [0.; 3],
                scale: [1.; 3],
                rotation: [0., 0., 0., 1.],
            },
            "",
        );
        t.deployed = true;
        f.put(id, "needsNoPower", Num(1.));
        f.put(id, "team", Num(0.));
        f.put(id, "nameTag", Text(String::new()));
        h.turrets.insert(id, t);
    }
    init(defs, h, f)?;
    let list = models(h, defs, inv)?
        .into_iter()
        .map(|m| (h.turrets[&m.id].clone(), m))
        .collect();
    h.turrets = mission;
    Ok(list)
}
impl Model {
    fn calibrate(&self, t: &mut Mount) -> Result<(), String> {
        // The wall and ceiling DTS aim tracks have different local axes.
        // Sample the actual muzzle at the three cardinal poses in model space.
        let mut probe = t.clone();
        probe.extension = probe.activate_ms;
        let mut direction = |yaw, theta| {
            probe.yaw = yaw;
            probe.theta = theta;
            self.update(&mut probe)?;
            Ok::<_, String>(probe.forward)
        };
        t.aim_basis = Some([
            direction(90., 90.)?,
            direction(0., 90.)?,
            direction(0., 0.)?,
        ]);
        Ok(())
    }
    pub(super) fn recorded_pose(
        &self,
        mut t: Mount,
        q: [f32; 4],
        direction: V,
    ) -> Result<Vec<[f32; 8]>, String> {
        t.base.rotation = q;
        t.extension = t.activate_ms;
        (t.yaw, t.theta) = t.aim_angles(direction);
        self.update(&mut t)?;
        Ok(t.pose)
    }
    pub(super) fn place(
        &mut self,
        id: u32,
        t: &mut Mount,
        d: &crate::combat::turrets::Deployed,
    ) -> Result<(), String> {
        self.id = id;
        t.powered = true;
        t.team = d.team.into();
        let V(x, y, z) = d.point;
        t.base.position = [x, y, z];
        t.base.rotation = d.rotation();
        let V(a, b, c) = self.pivot;
        let [i, j, k] = crate::shape::rotate(t.base.rotation, [a, b, c]);
        self.pivot = d.point + V(i, j, k);
        self.update(t)
    }
    pub(super) fn id(&self) -> u32 {
        self.id
    }
}
