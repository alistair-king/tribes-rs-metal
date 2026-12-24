//! Offline walk-on service for fixed and deployed inventory stations.
pub(crate) mod callback;
mod grid;
/// MissionGroup calls made by the game before constructing the simulation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PowerStartup {
    Clear,
    Init(f32),
}
mod power;
mod service;
pub(crate) mod trigger;
use crate::{
    collision::{UP, V},
    script::Definitions,
    Inventory, Terrain,
};

#[derive(Debug, Clone)]
pub(crate) struct Config {
    pub field: Option<crate::settings::field::Field>,
    pub file: String,
    pub sound: String,
    pub effect: Option<crate::settings::StationFx>,
    scripts: service::Scripts,
    power: power::Power,
    grid: std::sync::Arc<grid::Scripts>,
    trigger: trigger::Trigger,
    ready: f32,
    mobile_ready: f32,
}

impl Config {
    // Eight possible generator bits give 256 outage masks per station.
    pub(crate) fn indicator(
        &self,
        groups: &[crate::interior::power::SupplyGroup],
    ) -> Result<[u32; 8], String> {
        self.power.indicator(groups)
    }

    pub fn read(
        defs: &Definitions,
        inv: &Inventory,
        file: &str,
        repair: bool,
        mobile_repair: bool,
    ) -> Result<Self, String> {
        let file = file.to_ascii_lowercase();
        let shape = inv
            .asset(&format!("shapes/{file}"))
            .map_err(|e| e.to_string())?;
        let ready =
            crate::shape::station_duration(shape, b"Activate").map_err(|e| e.to_string())?;
        let Some(crate::script::Value::Text(mobile)) = defs
            .survey
            .optional_field("MobileInvStation", "shapeFile")?
        else {
            return Err("missing mobile station".into());
        };
        let mobile_ready = crate::shape::station_duration(
            inv.asset(&format!("shapes/{}", mobile.to_ascii_lowercase()))
                .map_err(|e| e.to_string())?,
            b"Activate",
        )
        .map_err(|e| e.to_string())?;
        let trigger = trigger::Trigger::fixed(defs)?;
        let field = crate::settings::field::Field::read(defs, inv)?;
        let scripts = service::Scripts::read(defs, repair, field.repair, mobile_repair)?;
        let fx = scripts
            .effect_name(false)?
            .ok_or("missing station effect")?;
        let effect = crate::settings::StationFx::read(defs, &fx)?;
        callback::Entry::load(defs, "StationInventory", ready)?;
        let sound = callback::sound(defs, "StationInventory")?;
        let sound =
            crate::settings::StateSound::read(defs, &sound, 0, crate::combat::Weapon::Disc)?.path;
        Ok(Self {
            field: Some(field),
            file,
            sound,
            effect: Some(effect),
            scripts,
            power: power::Power::read(defs)?,
            grid: grid::Scripts::read(defs)?,
            trigger,
            ready,
            mobile_ready,
        })
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum Service {
    Free,
    Enter { origin: V, lift: f32 },
    EnterField(V),
    Hold,
}

struct Pad {
    center: V,
    rotation: [f32; 4],
    right: V,
}
pub(crate) struct Placed {
    pub team: u8,
    pub center: V,
    pub forward: V,
    pub age_ms: u64,
    pub trigger: Option<trigger::Trigger>,
}
#[derive(Clone, Copy, PartialEq)]
enum Contact {
    Base(usize, bool),
    Field(usize),
    Mobile(usize, bool),
}
#[derive(Default)]
pub(crate) struct Stations {
    track: Option<crate::shape::station::Track>,
    render: Vec<[f32; 8]>,
    pads: Vec<Pad>,
    grid: grid::Grid,
    pub placed: Vec<Placed>,
    pub outage: u8,
    pub visit: Visit,
}
/// Mutable state belonging to one visitor. Pads and their power grid
/// stay in the shared world across visits and respawns.
#[derive(Default)]
pub(crate) struct Visit {
    current: Option<usize>,
    denied: Option<Contact>,
    pub notice: Option<crate::settings::equipment::Notice>,
    pub field_index: Option<usize>,
    mobile: Option<(usize, bool)>,
    pub elapsed: f32,
    events: crate::script::events::Events,
    locked: bool,
    session: service::Session,
    remount: Option<crate::combat::Weapon>,
    powered: bool,
    lift: f32,
    pub status: u32,
    pub activated: bool,
}
#[derive(Default)]
pub(crate) struct BotVisit {
    pad: Option<usize>,
    elapsed: f32,
    repair: Option<f32>,
}
impl BotVisit {
    pub(crate) fn occupied(&self) -> bool {
        self.pad.is_some()
    }
}
impl Visit {
    pub fn occupied(&self) -> bool {
        self.current.is_some() || self.field_index.is_some() || self.mobile.is_some()
    }
    pub fn unmounted(&self) -> bool {
        self.session.running && self.session.mounted.is_none()
    }
}
impl Stations {
    pub fn new(t: &Terrain, mesh: &crate::Mesh, config: Option<&Config>) -> Self {
        let pads = t
            .stations
            .iter()
            .map(|s| {
                let [x, y, z] = s.position;
                let [a, b, c] = crate::shape::rotate(s.rotation, [1., 0., 0.]);
                Pad {
                    center: V(x, y, z),
                    rotation: s.rotation,
                    right: V(a, b, c),
                }
            })
            .collect();
        Self {
            track: mesh.station_track.clone(),
            grid: config
                .map(|c| {
                    let mut grid = grid::Grid::new(&t.station_groups, &c.grid);
                    if let Some(live) = &t.ctf {
                        grid.startup = live.power_startup().to_vec();
                    }
                    grid
                })
                .unwrap_or_default(),
            pads,
            ..Default::default()
        }
    }
    pub(crate) fn exchange_visitor(&mut self, other: &mut Visit) {
        std::mem::swap(&mut self.visit, other);
    }
    pub fn field_playback(&self, index: usize) -> Option<f32> {
        if self.visit.field_index != Some(index) {
            return None;
        }
        self.visit
            .session
            .sweep
            .map(|start| self.visit.elapsed - start)
    }
    pub(crate) fn ai_pad(&self, config: &Config, origin: [f32; 3]) -> Option<(V, bool, bool)> {
        let [x, y, z] = origin;
        let (index, pad) = self
            .pads
            .iter()
            .enumerate()
            .find(|(_, p)| p.center == V(x, y, z))?;
        let V(a, b, c) = config.trigger.center();
        let [a, b, c] = crate::shape::rotate(pad.rotation, [a, b, c]);
        Some((
            pad.center + V(a, b, c),
            self.grid.powered(index),
            self.grid.disabled(index),
        ))
    }
    pub fn alarms(&self) -> &[u32] {
        self.grid.alarms()
    }
    pub fn lights(&self) -> &[u32] {
        self.grid.lights()
    }
    pub fn occupied(&self) -> bool {
        self.visit.occupied()
    }
    pub fn clear_placed(&mut self) {
        self.placed.clear();
        if matches!(self.visit.denied, Some(Contact::Field(_))) {
            self.visit.denied = None;
        }
        if self.visit.field_index.is_some() {
            self.clear();
        }
    }
    pub fn clear(&mut self) {
        self.visit.denied = None;
        self.visit.notice = None;
        self.visit.mobile = None;
        self.visit.field_index = None;
        self.visit.current = None;
        self.visit.status = 0;
        self.visit.activated = false;
        self.visit.events = Default::default();
        self.visit.locked = false;
        self.visit.session = Default::default();
    }
    fn finish(&mut self, scripts: &service::Scripts, combat: &crate::combat::Combat) {
        let old = std::mem::take(&mut self.visit.session);
        if old.running {
            match scripts.leave(combat, old) {
                Ok(selection) => self.visit.remount = selection,
                Err(e) => eprintln!("Station exit failed: {e}"),
            }
        }
    }
    pub fn tick(&mut self, pos: V, vel: V, combat: &mut crate::combat::Combat, dt: f32) -> Service {
        self.tick_with_visitor(pos, vel, combat, dt, None)
    }
    pub(crate) fn tick_with_visitor(
        &mut self,
        pos: V,
        vel: V,
        combat: &mut crate::combat::Combat,
        dt: f32,
        other: Option<&Visit>,
    ) -> Service {
        let result = self.service_tick(pos, vel, combat, dt, other);
        if let Some(weapon) = self
            .visit
            .remount
            .take()
            .filter(|w| combat.unarmed || *w != combat.status.weapon)
        {
            combat.select(weapon);
        }
        result
    }
    pub fn unmounted(&self) -> bool {
        self.visit.unmounted()
    }
    pub(crate) fn charge_fixtures(&mut self, combat: &mut crate::combat::Combat, dt: f32) {
        self.grid.charge_fixtures(combat, dt);
    }
    pub(crate) fn sensor_profile(&self, position: [f32; 3]) -> Option<&str> {
        self.grid.sensor_profile(position)
    }
    pub(crate) fn station_sound(&self, position: [f32; 3]) -> Option<&str> {
        let [x, y, z] = position;
        let i = self.pads.iter().position(|p| p.center == V(x, y, z))?;
        self.grid.station_sound(i)
    }
    pub(crate) fn sensor_sound(&self, position: [f32; 3]) -> Option<&str> {
        self.grid.sensor_sound(position)
    }
    pub(crate) fn sensor_ambient(&self, position: [f32; 3]) -> bool {
        self.grid.sensor_ambient(position)
    }
    pub(crate) fn turret_power(&self, position: [f32; 3]) -> Option<bool> {
        self.grid.turret_power(position)
    }
    pub fn sync_power(&mut self, combat: &crate::combat::Combat) -> Result<(), String> {
        let Some(c) = combat.settings.station.as_ref() else {
            return Ok(());
        };
        let disabled = self.outage
            | combat
                .generators
                .status(combat.settings.generator.as_ref())
                .0 as u8;
        let visitor = self
            .visit
            .current
            .filter(|_| self.visit.session.running)
            .map(|index| (index, &self.visit.session, combat));
        if let Some(released) =
            self.grid
                .sync_devices(&c.grid, disabled, visitor, &combat.fixtures)?
        {
            self.visit.remount = released.mounted;
            self.clear();
        }
        Ok(())
    }
    pub(crate) fn pad_contact(&self, pos: V, c: &Config, radius: f32) -> Option<usize> {
        self.pads.iter().position(|pad| {
            let p = pos - pad.center;
            c.trigger
                .overlaps(V(p.dot(pad.right), p.dot(UP.cross(pad.right)), p.2), radius)
        })
    }
    pub(crate) fn service_bot(
        &self,
        slot: usize,
        visit: &mut BotVisit,
        combat: &mut crate::combat::Combat,
        dt: f32,
    ) -> Result<(), String> {
        let Some(c) = combat.settings.station.as_ref() else {
            return Ok(());
        };
        let actor = combat.range.roster().nth(slot);
        let contact = actor
            .filter(|a| a.death.is_none())
            .and_then(|a| self.pad_contact(a.center - UP * a.half.2, c, a.half.0.min(a.half.1)))
            .filter(|&i| self.visit.current != Some(i) && self.grid.pad(i).1);
        if contact.is_none() || visit.pad != contact {
            *visit = BotVisit {
                pad: contact,
                ..Default::default()
            };
        }
        if let (Some(actor), Some(_)) = (actor, contact) {
            visit.elapsed += dt;
            if visit.elapsed >= c.ready {
                if visit.repair.is_none() {
                    visit.repair = Some(c.scripts.bot_repair(combat, slot, actor.armour)?);
                }
                if let Some(rate) = visit.repair {
                    combat.range.repair(
                        &combat.settings.damage,
                        slot,
                        rate * dt / crate::movement::ENERGY_INTERVAL,
                    );
                }
            }
        }
        Ok(())
    }
    pub(crate) fn service_tick(
        &mut self,
        pos: V,
        vel: V,
        combat: &mut crate::combat::Combat,
        dt: f32,
        other: Option<&Visit>,
    ) -> Service {
        let radius = combat.settings.damage.profiles[combat.player_profile]
            .size
            .0
            * 0.5;
        self.service_with_radius(pos, vel, combat, dt, other, radius)
    }
    pub(crate) fn service_with_radius(
        &mut self,
        pos: V,
        vel: V,
        combat: &mut crate::combat::Combat,
        dt: f32,
        other: Option<&Visit>,
        radius: f32,
    ) -> Service {
        combat.station_cloaked = false;
        let Some(c) = combat.settings.station.as_ref() else {
            return Service::Free;
        };
        if let Err(e) = self.sync_power(combat) {
            eprintln!("Station power failed: {e}");
            self.finish(&c.scripts, combat);
            self.clear();
            self.visit.status = 1;
            return Service::Free;
        }
        let base = self.pad_contact(pos, c, 0.);
        let (origin, ready, changed, powered, feed, contact) = if let Some(index) = base {
            let pad = &self.pads[index];
            let (feed, powered) = self.grid.pad(index);
            let changed = self.visit.current != base || self.visit.powered != powered;
            self.visit.powered = powered;
            self.visit.field_index = None;
            self.visit.mobile = None;
            self.visit.current = base;
            (
                pad.center,
                c.ready,
                changed,
                powered,
                feed,
                Contact::Base(index, powered),
            )
        } else if let Some((i, origin, ready)) = combat.mobile_station(pos, radius) {
            let changed = self.visit.mobile != Some((i, ready));
            self.visit.current = None;
            self.visit.field_index = None;
            self.visit.mobile = Some((i, ready));
            (
                origin,
                c.mobile_ready,
                changed,
                true,
                power::Feed {
                    count: 0.,
                    own: true,
                },
                Contact::Mobile(i, ready),
            )
        } else {
            self.visit.mobile = None;
            self.visit.current = None;
            self.visit.status = 0;
            let Some(f) = &c.field else {
                self.visit.denied = None;
                self.finish(&c.scripts, combat);
                return Service::Free;
            };
            // Approximate trigger overlap with the player's horizontal box.

            let index = self.placed.iter().position(|pad| {
                pad.trigger
                    .as_ref()
                    .is_some_and(|t| t.overlaps(pos, radius))
            });
            let changed = self.visit.field_index != index;
            self.visit.field_index = index;
            let Some(i) = index else {
                self.visit.denied = None;
                self.finish(&c.scripts, combat);
                return Service::Free;
            };
            (
                self.placed[i].center,
                f.ready,
                changed,
                true,
                power::Feed {
                    count: 0.,
                    own: self.placed[i].trigger.as_ref().unwrap().self_power,
                },
                Contact::Field(i),
            )
        };
        let reserved = other.is_some_and(|v| {
            v.session.running
                && match contact {
                    Contact::Base(i, _) => v.current == Some(i),
                    Contact::Field(i) => v.field_index == Some(i),
                    Contact::Mobile(i, _) => v.mobile.is_some_and(|(j, _)| i == j),
                }
        });
        if reserved {
            self.finish(&c.scripts, combat);
            self.clear();
            return Service::Free;
        }
        let service = if changed {
            self.finish(&c.scripts, combat);
            // A refusal is one trigger event. Silent failures (e.g. speed)
            // still need to retry as the player slows down.
            if self.visit.denied == Some(contact) {
                self.visit.current = None;
                self.visit.field_index = None;
                self.visit.mobile = None;
                self.visit.status = u32::from(!powered);
                return Service::Free;
            }
            self.visit.denied = None;
            let mut access = service::Access::offline(self.visit.field_index.is_some());
            access.team = self
                .visit
                .field_index
                .map_or_else(|| combat.range.team(None), |i| self.placed[i].team);
            access.mobile = self.visit.mobile.map(|(index, _)| index);
            if let Contact::Base(index, _) = contact {
                if let Some(t) = combat.fixtures.iter().find(|f| f.station() == Some(index)) {
                    access.disabled = !t.enabled();
                    if combat.range.objectives() {
                        access.team = t.team as u8;
                    }
                }
            }
            let entry = match c.scripts.start(combat, access, feed, pos, vel, origin) {
                Ok(entry) => entry,
                Err(error) => {
                    eprintln!("Station entry failed: {error}");
                    self.clear();
                    self.visit.status = u32::from(!powered);
                    return Service::Free;
                }
            };
            let Some((session, action)) = entry.service else {
                self.clear();
                self.visit.status = u32::from(!powered);
                if entry.notice != Default::default() {
                    self.visit.notice = Some(entry.notice);
                    self.visit.denied = Some(contact);
                }
                return Service::Free;
            };
            if entry.notice != Default::default() {
                self.visit.notice = Some(entry.notice);
            }
            self.visit.session = session;
            self.visit.events = action.events;
            self.visit.locked = true;
            self.visit.elapsed = 0.;
            if let Some((index, _)) = self.visit.mobile {
                if let Some(profile) = &self.visit.session.sound {
                    combat.tracking.mobile_sound(index, origin, profile.clone());
                }
            } else {
                self.visit.activated = self.visit.session.sound.is_some();
            }
            let V(x, y, z) = action.position;
            self.visit.lift = z - origin.2;
            if self.visit.field_index.is_some() || self.visit.mobile.is_some() {
                Service::EnterField(action.position)
            } else {
                Service::Enter {
                    origin: V(x, y, origin.2),
                    lift: self.visit.lift,
                }
            }
        } else if self.visit.locked {
            Service::Hold
        } else {
            Service::Free
        };
        for action in self.visit.events.advance((dt * 1000.).round() as u32) {
            if let crate::script::events::Action::Move(locked) = action {
                self.visit.locked = locked;
            }
        }
        let before = self.visit.elapsed;
        self.visit.elapsed += dt;
        self.visit.status = 2;
        if !self.visit.session.running {
            self.visit.status = 1;
            return service;
        }
        if self.visit.elapsed >= ready {
            if before < ready {
                let scripts = c.scripts.clone();
                self.visit.session =
                    match scripts.activate(combat, std::mem::take(&mut self.visit.session)) {
                        Ok(session) => session,
                        Err(e) => {
                            eprintln!("Station activation failed: {e}");
                            self.visit.status = 1;
                            return service;
                        }
                    };
            } else {
                self.visit.session.advance(
                    (dt * 1000.).round() as u32,
                    self.visit.elapsed,
                    &c.scripts,
                );
            }
            combat.station_cloaked = self.visit.session.concealed;
            let repair = self.visit.session.repair;
            let hp = &mut combat.status.health;
            let max = combat.settings.tuning.armour.health;
            *hp = (*hp + repair * dt / crate::movement::ENERGY_INTERVAL).min(max);
            self.visit.status = if *hp < max && repair > 0. { 3 } else { 4 };
        }
        service
    }
}

// One offline player can operate one station at a time. The first vector
// identifies its world origin and one-based instance. Each arm contributes
// a bind-relative quaternion and displacement in the mission's axes.
pub type Pose = [[f32; 4]; 5];
impl Stations {
    pub fn frame(&mut self, config: Option<&Config>) -> (Pose, &[[f32; 8]]) {
        use crate::shape::rotate;
        self.render.clear();
        let mut pose = Pose::default();
        let (Some(index), Some(track), Some(c)) = (self.visit.current, &self.track, config) else {
            return (pose, &self.render);
        };
        let Some(fx) = &c.effect else {
            return (pose, &self.render);
        };
        let Some(start) = self.visit.session.sweep else {
            return (pose, &self.render);
        };
        let t = self.visit.elapsed - start;
        let end = self.visit.session.effect.map_or(track.duration, |effect| {
            track.duration.max(effect - start + fx.delay + fx.life)
        });
        if t < 0. || t >= end {
            return (pose, &self.render);
        }
        let pad = &self.pads[index];
        let V(x, y, z) = pad.center;
        pose[0] = [x, y, z, (index + 1) as f32];
        let world = |p| {
            let [a, b, c] = rotate(pad.rotation, p);
            [x + a, y + b, z + c]
        };
        for side in 0..2 {
            let [a, b, c, w, i, j, k, alpha] = track.sample(t, side);
            let [a, b, c] = rotate(pad.rotation, [a, b, c]);
            let [i, j, k] = rotate(pad.rotation, [i, j, k]);
            pose[1 + side * 2] = [a, b, c, w];
            pose[2 + side * 2] = [i, j, k, alpha];
        }
        let glow = pose[4][3];
        if glow > 0. {
            for &[a, b, c, layer, u, v, group] in &track.overlay {
                let [x, y, z] = world([a, b, c]);
                self.render.push([
                    x,
                    y,
                    z,
                    layer,
                    u,
                    v,
                    glow * if group == 4. { 1. } else { 0.45 },
                    0.,
                ]);
            }
        }
        let Some(effect) = self.visit.session.effect else {
            return (pose, &self.render);
        };
        let age = self.visit.elapsed - effect - fx.delay;
        if age <= 0. || age >= fx.life {
            return (pose, &self.render);
        }
        let fade = ((fx.life - age) / (fx.life - fx.fade)).min(1.);
        // Re-sample the authored joint history, so the trail length and
        // curvature do not depend on frame rate. Stop at the scripted arc.
        for side in 0..2 {
            let mut previous: Option<(f32, f32, [[f32; 8]; 2])> = None;
            let mut swept = 0.;
            for j in 0..=fx.segments {
                let back = j as f32 / fx.segments as f32 * fx.trail.min(age);
                let [a, b, qz, w, tx, ty, tz, _] = track.sample(t - back, side);
                let [px, py, pz] = rotate([a, b, qz, w], track.fx[side]);
                let mut angle = (py + ty).atan2(px + tx);
                let mut u = back / fx.trail;
                let mut stop = false;
                if let Some((old, old_u, _)) = previous {
                    let delta: f32 = angle - old;
                    let diff = delta.sin().atan2(delta.cos());
                    if swept + diff.abs() > fx.angle {
                        let fraction = (fx.angle - swept) / diff.abs();
                        angle = old + diff * fraction;
                        u = old_u + (u - old_u) * fraction;
                        stop = true;
                    }
                    swept += diff.abs();
                }
                let (sin, cos) = angle.sin_cos();
                let edge = [0., 1.].map(|v| {
                    let [x, y, z] = world([
                        cos * fx.radius[side],
                        sin * fx.radius[side],
                        (pz + tz - 0.5 * fx.height).max(self.visit.lift) + v * fx.height,
                    ]);
                    [x, y, z, track.light_layer, u, v, 0.21 * fade * (1. - u), 0.]
                });
                if let Some((_, _, [lo, hi])) = previous {
                    self.render.extend([lo, edge[0], hi, hi, edge[0], edge[1]]);
                }
                previous = Some((angle, u, edge));
                if stop {
                    break;
                }
            }
        }
        (pose, &self.render)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::Combat;

    #[test]
    fn entry_speed_power_loss_and_repair_are_independent() {
        let mut settings = crate::settings::baseline();
        settings.station = Some(Config {
            field: None,
            effect: None,
            scripts: service::Scripts::fixture(),
            power: power::Power::fixture(),
            grid: grid::fixture(),
            file: String::new(),
            sound: String::new(),
            trigger: trigger::Trigger::fixture(),
            ready: 0.03,
            mobile_ready: 0.03,
        });
        let mut combat = Combat::new(Default::default(), settings);
        combat.status.health = 0.4;
        let mut pads = Stations {
            pads: vec![Pad {
                center: V::default(),
                rotation: [0., 0., 0., 1.],
                right: V(1., 0., 0.),
            }],
            grid: grid::Grid::new(
                &crate::interior::power::Layout {
                    groups: vec![(
                        0,
                        crate::interior::power::SupplyGroup {
                            sources: 3,
                            permanent: false,
                        },
                    )],
                    stations: vec![0],
                    interiors: vec![],
                    field_sources: vec![],
                    turrets: vec![],
                    sensors: vec![],
                },
                &combat.settings.station.as_ref().unwrap().grid,
            ),
            ..Default::default()
        };
        let mut p = V(0.5, 0., 0.);
        let mut v = V(22., 0., 0.);
        assert_eq!(pads.tick(p, v, &mut combat, 0.008), Service::Free);
        v.0 = 5.;
        pads.outage = 1;
        assert_eq!(
            pads.tick(p, v, &mut combat, 0.008),
            Service::Enter {
                origin: V::default(),
                lift: 0.8
            }
        );
        assert_eq!(pads.tick(p, v, &mut combat, 0.008), Service::Hold);
        pads.outage = 3;
        assert_eq!(pads.tick(p, v, &mut combat, 0.008), Service::Free);
        assert_eq!(pads.visit.status, 1);
        assert_eq!(combat.status.health, 0.4);
        pads.outage = 0;
        for _ in 0..201 {
            pads.tick(p, v, &mut combat, 0.008);
        }
        assert_eq!(combat.status.health, combat.settings.tuning.armour.health);
        assert_eq!(pads.tick(p, v, &mut combat, 0.008), Service::Free);
        p.0 = 1.;
        assert_eq!(pads.tick(p, v, &mut combat, 0.008), Service::Free);
        assert_eq!(pads.visit.status, 0);
    }
}
