use super::*;
mod loot;
pub(super) mod markers;
mod pulse;
use crate::script::{controls::respawn, events::Action, Faults};
mod select;
use crate::{
    combat::Combat, movement::ChaseView, settings::equipment::Notice, shape::armour::AimRig,
};
pub(crate) use pulse::Contact as PulseContact;
struct Scripts {
    icons: [markers::Style; 2],
    sensors: Vec<pulse::Pulse>,
    station_capacity: f32,
    station_hum: (String, crate::settings::StateSound),
    select_turret: Program,
    destroy_fixture: BTreeMap<u32, Program>,
    destroy_generator: Program,
    repair: crate::settings::Repair,
    repaired: Program,
    disabled: Program,
    chat: chat::Scripts,
    actors: super::actors::Rules,
    selection: select::Selection,
    respawn_command: respawn::RespawnCommand,
    start: Program,
    warning: Program,
    clock: Program,
    camp: Program,
    enter: Program,
    leave: Program,
    boundary: Program,
    liquid: Program,
    bounds: (V, V),
    contact: Program,
    begin: Program,
    show: Program,
    hide: Program,
    drop: Program,
    fade: Program,
    restore: Program,
    reset: Program,
    radius: f32,
    mass: f32,
    friction: f32,
    elasticity: f32,
}
impl Scripts {
    fn advance_drop(
        &self,
        world: &crate::collision::World,
        gravity: f32,
        dt: f32,
        position: &mut V,
        velocity: &mut V,
    ) -> bool {
        velocity.2 -= gravity * dt;
        let delta = *velocity * dt;
        if let Some((point, n, _)) = world.cast_object(*position, delta) {
            *position = point + n * 0.01;
            *velocity =
                crate::combat::hand::item_bounce(*velocity, n, self.friction, self.elasticity);
            n.2 > 0.6 && velocity.length() < 0.4
        } else {
            *position = *position + delta;
            false
        }
    }
}
#[derive(Clone)]
struct Flag {
    id: u32,
    mount: FlagMount,
    skin: String,
    position: V,
    velocity: V,
    resting: bool,
    overlap: bool,
    wet: bool,
}
#[derive(Clone)]
struct Dish {
    track: Arc<crate::shape::deploy::Track>,
    playing: bool,
    destroyed: bool,
    elapsed: u32,
}
#[derive(Clone)]
pub(crate) struct Live {
    dishes: Vec<Dish>,
    spawns: super::spawn::Spawns,
    hud: super::hud::Hud,
    score: super::score::Board,
    initial: Arc<(Host, Fields, super::hud::Hud)>,
    scripts: Arc<Scripts>,
    flags: Vec<Flag>,
    pub stands: Vec<crate::Shape>,
    turrets: Vec<turret::Model>,
    templates: Vec<(turret::Mount, turret::Model)>,
    tracks: Vec<(u32, Arc<crate::shape::deploy::Track>, u32)>,
    host: Host,
    fields: Fields,
}
impl Live {
    pub fn new(
        inv: &crate::Inventory,
        bytes: &[u8],
        terrain: &str,
        spacing: f32,
        heights: &[f32],
        generators: &[[f32; 4]],
    ) -> Result<Self, String> {
        let files = &inv.resources;
        let defs = definitions(files)?;
        let (mut host, mut fields) = setup(&defs, bytes)?;
        // Mission groups and the damage bank can enumerate generators in
        // different orders. Both use the same source position.
        for (&id, &V(x, y, z)) in &host.generators {
            let index = generators
                .iter()
                .position(|g| g[..3] == [x, y, z])
                .ok_or("missing generator in power layout")?;
            host.generator_states.insert(
                id,
                (
                    1u8.checked_shl(index as u32)
                        .ok_or("generator mask overflow")?,
                    Default::default(),
                ),
            );
        }
        let spawns = super::spawn::Spawns::read(
            &defs,
            files,
            bytes,
            std::mem::take(&mut host.groups),
            fields.clone(),
        )?;
        let hud = super::hud::Hud::new(files, &defs, &mut host, &mut fields)?;
        let super::super::Value::Text(file) = defs.survey.field("Flag", "shapeFile")? else {
            return Err("missing flag model".into());
        };
        let super::super::Value::Number(radius) = defs.survey.field("Flag", "pickupRadius")? else {
            return Err("missing flag pickupRadius".into());
        };
        let sensors = std::mem::take(&mut host.sensors)
            .into_iter()
            .map(|(id, team, shape)| pulse::Pulse::read(inv, &defs, id, team, shape))
            .collect::<Result<Vec<_>, _>>()?;
        let mut flags = Vec::new();
        let mut stands = Vec::new();
        for (&id, &block) in &host.blocks {
            if block != STAND_DATA {
                continue;
            }
            let super::super::Value::Text(model) =
                defs.survey.field("ExteriorFlagStand", "shapeFile")?
            else {
                return Err("missing stand model".into());
            };
            let mut stand = host.models[&id].clone();
            stand.file = model.to_ascii_lowercase();
            stands.push(stand);
        }
        for team in 1..=2 {
            let Some(Object(id)) = fields.global_value(&format!("$TeamFlag[{team}]")) else {
                return Err("missing flag".into());
            };
            let mut shape = host.models.get(id).ok_or("missing flag model")?.clone();
            shape.file = file.to_ascii_lowercase();
            let position = shape.position;
            let skin = host
                .targets
                .get(id)
                .and_then(|t| t.get("settargetskin"))
                .ok_or("missing team skin")?
                .text()?
                .to_ascii_lowercase();
            let [x, y, z] = position;
            flags.push(Flag {
                id: *id,
                mount: FlagMount::read(&defs, "FlagImage", shape)?,
                skin,
                position: V(x, y, z),
                velocity: V::default(),
                resting: true,
                overlap: false,
                wet: false,
            });
        }
        let link = |name| {
            Program::objects(
                &defs,
                name,
                &[
                    ("Game", GAME, "CTFGame"),
                    ("MissionGroup", ROOT, "SimGroup"),
                    ("", STAND_DATA, "ExteriorFlagStand"),
                ],
            )
        };
        let number = |key| match defs.survey.field("Flag", key)? {
            super::super::Value::Number(n) if n.is_finite() && *n >= 0. => Ok(*n as f32),
            _ => Err(format!("invalid Flag.{key}")),
        };
        let mass = number("mass")?;
        if mass <= 0. {
            return Err("invalid flag mass".into());
        }
        host.ai.graph = files
            .get(&format!(
                "terrains/{}.nav",
                terrain.trim_end_matches(".ter")
            ))
            .map(|data| nav::Graph::read(data, spacing, heights).map(Arc::new))
            .transpose()?;
        let station_hum = pulse::hum(inv, &defs, "StationInventory")?;
        let templates = turret::templates(&mut host, &mut fields, &defs, inv)?;
        let scripts = Arc::new(Scripts {
            icons: [
                markers::Style::read(&defs, "Flag")?,
                markers::Style::read(&defs, "FlagMarker")?,
            ],
            station_hum,
            station_capacity: match defs.survey.field("StationInventory", "maxEnergy")? {
                super::super::Value::Number(n) => *n as f32,
                _ => return Err("missing inventory station maxEnergy".into()),
            },
            sensors,
            select_turret: link("TurretData::selectTarget")?,
            repair: crate::settings::Repair::read(&defs)?,
            repaired: Program::objects(
                &defs,
                "CTFGame::objectRepaired",
                &[("Game", GAME, "CTFGame DefaultGame")],
            )?,
            disabled: Program::objects(
                &defs,
                "ShapeBaseData::onDisabled",
                &[("", STAND_DATA, "ShapeBaseData")],
            )?,
            destroy_generator: Program::datablock_with_objects(
                &defs,
                GENERATOR,
                "GeneratorLarge",
                "onDestroyed",
                &[("Game", GAME, "CTFGame DefaultGame")],
                &[],
            )?,
            destroy_fixture: host
                .turrets
                .values()
                .chain(templates.iter().map(|(t, _)| t))
                .map(|t| (t.data, &t.block))
                .chain(
                    host.sensor_data
                        .values()
                        .map(|(data, block)| (*data, block)),
                )
                .map(|(data, block)| (data, block.as_str()))
                .chain([(INVENTORY, "StationInventory")])
                .map(|(data, block)| {
                    Ok((
                        data,
                        Program::datablock_with_objects(
                            &defs,
                            data,
                            block,
                            "onDestroyed",
                            &[("Game", GAME, "CTFGame DefaultGame")],
                            &[],
                        )?,
                    ))
                })
                .collect::<Result<_, String>>()?,
            chat: chat::Scripts::new(&defs, files)?,
            actors: super::actors::Rules::new(&defs)?,
            selection: select::Selection::new(&defs)?,
            respawn_command: respawn::RespawnCommand::new(&defs)?,
            mass,
            friction: number("friction")?,
            elasticity: number("elasticity")?,
            contact: collision(&defs)?,
            begin: link("CTFGame::beginStalemate")?,
            show: link("CTFGame::showStalemateTargets")?,
            hide: link("CTFGame::hideStalemateTargets")?,
            warning: link("notifyMatchEnd")?,
            clock: Program::objects_with_deferred(
                &defs,
                "DefaultGame::checkTimeLimit",
                &[
                    ("Game", GAME, "CTFGame DefaultGame"),
                    ("MissionGroup", ROOT, "SimGroup"),
                ],
                &[
                    "defaultgame::gameover",
                    "findnextcyclemission",
                    "loadmission",
                ],
            )?,
            start: Program::objects(
                &defs,
                "DefaultGame::startMatch",
                &[("Game", GAME, "CTFGame DefaultGame")],
            )?,
            camp: link("checkVehicleCamping")?,
            enter: link("CTFGame::enterMissionArea")?,
            leave: link("CTFGame::leaveMissionArea")?,
            boundary: link("CTFGame::boundaryLoseFlag")?,
            liquid: link("Flag::onEnterLiquid")?,
            bounds: crate::settings::sensor::bounds(
                inv.asset(&format!("shapes/{}", file.to_ascii_lowercase()))
                    .map_err(|e| e.to_string())?,
            )?,
            drop: Program::objects(
                &defs,
                "serverCmdThrowFlag",
                &[
                    ("Game", GAME, "CTFGame"),
                    ("MissionGroup", ROOT, "SimGroup"),
                    ("", DATA, "Flag"),
                    ("", PLAYER, "ShapeBase"),
                ],
            )?,
            fade: link("CTFGame::flagReturnFade")?,
            restore: link("CTFGame::flagReturn")?,
            reset: link("CTFGame::resetDontScoreTimer")?,
            radius: *radius as f32,
        });
        Ok(Self {
            stands,
            templates,
            turrets: turret::models(&mut host, &defs, inv)?,
            score: super::score::Board::new(&defs, files)?,
            tracks: Vec::new(),
            dishes: vec![],
            spawns,
            initial: Arc::new((host.clone(), fields.clone(), hud.clone())),
            hud,
            scripts,
            host,
            fields,
            flags,
        })
    }
    pub(crate) fn seed_vehicle_totals(&self, fields: &mut Fields) {
        fields.import_globals(&self.initial.1, "$VehicleTotalCount[");
    }
    pub(crate) fn power_startup(&self) -> &[crate::station::PowerStartup] {
        &self.initial.0.power
    }
    pub(crate) fn request_respawn(&self, c: &mut Combat, pos: V) -> Result<(), String> {
        self.scripts.respawn_command.run(&self.fields, c, pos)
    }
    pub fn voice(&mut self, eye: V, right: V) -> Option<(&[u8], [f32; 2])> {
        self.scripts.chat.take(&mut self.host, eye, right)
    }
    pub fn steer(
        &mut self,
        index: usize,
        world: &crate::collision::World,
        damage: &crate::targets::Damage,
    ) -> Option<(V, f32)> {
        let goal = self.goal(index);
        let actor = self.host.actors.get_mut(index)?;
        match (&self.host.ai.graph, goal) {
            (Some(g), Some(goal)) => Some(actor.route.steer(g, actor.state, goal, world, damage)),
            (_, None) => {
                actor.route = Default::default();
                None
            }
            _ => goal,
        }
    }
    #[cfg(test)]
    pub(super) fn captured(&self, team: u8) -> bool {
        self.fields.get(PEER, "flagCaps") == Some(&Num(1.))
            && self.fields.global_value(&format!("$TeamScore[{team}]")) == Some(&Num(101.))
    }
    pub(super) fn goal(&self, index: usize) -> Option<(V, f32)> {
        self.host.ai.goals.get(&(PEER + index as u32)).copied()
    }
    pub fn toggle_score(&mut self) -> Result<(), String> {
        self.score.toggle(&mut self.host, &mut self.fields)
    }
    pub fn score_pixels(&self) -> Option<&[u8]> {
        (self.score.open && !self.score.pixels.is_empty()).then_some(self.score.pixels.as_slice())
    }
    pub fn clock_panel(&self) -> Option<([u32; 4], &[u8])> {
        self.hud.clock_panel()
    }
    pub(crate) fn replay_panel(&mut self, team: u8, scores: [u16; 2]) -> Option<([u32; 4], &[u8])> {
        self.hud.replay(scores).ok()?;
        self.panel(team)
    }
    pub fn panel(&self, team: u8) -> Option<([u32; 4], &[u8])> {
        (!self.hud.state_empty()).then_some((self.hud.rect, self.hud.team_pixels(team)))
    }
    pub(crate) fn human_spawn(&mut self, c: &Combat, team: u8) -> Result<(V, f32), String> {
        self.spawns.for_team(c, team)
    }
    #[cfg(test)]
    pub(crate) fn check_human(&mut self, name: &str) {
        assert_eq!(self.host.actors.len(), 1);
        assert_eq!(self.fields.get(PEER, "name"), Some(&Text(name.into())));
        assert_eq!(
            self.host
                .call_method(PEER, "isaicontrolled", &[], &mut self.fields)
                .unwrap(),
            Num(0.)
        );
        assert!(self.host.ai.defaults.is_empty());
        assert!(self.goal(0).is_none());
        assert!(self
            .host
            .items
            .weapon(&self.fields, BODY)
            .unwrap()
            .is_some());
    }
    pub(crate) fn human_stat(&self, key: &str) -> [u32; 2] {
        [CLIENT, PEER].map(|id| {
            self.fields
                .get(id, key)
                .and_then(|n| n.number().ok())
                .unwrap_or(0.) as u32
        })
    }
    pub(crate) fn practice_spawn(&mut self, c: &Combat, team: u8) -> Result<V, String> {
        self.spawns.for_team(c, team).map(|s| s.0)
    }
    pub(crate) fn equip_local(&mut self, c: &mut Combat) -> Result<(), String> {
        let h = &mut self.host;
        let f = &mut self.fields;
        f.put(CLIENT, "team", Num(c.range.team(None).into()));
        self.scripts
            .actors
            .clear_inventory
            .run(h, f, &[Object(PLAYER)])?;
        self.scripts
            .actors
            .spawn
            .run(h, f, &[Object(GAME), Object(PLAYER)])?;
        self.issue(c, PLAYER)
    }
    pub(crate) fn equip_peer(&self, c: &mut Combat) -> Result<(), String> {
        self.issue(c, BODY)
    }
    fn issue(&self, c: &mut Combat, body: u32) -> Result<(), String> {
        use crate::combat::Weapon;
        let f = &self.fields;
        let h = &self.host;
        let (mounted, _) = h.items.weapon(f, body)?.ok_or("missing spawn weapon")?;
        let count = f
            .get(body, "weaponSlotCount")
            .ok_or("missing spawn slots")?
            .number()? as usize;
        let mut weapons = Vec::new();
        let mut ammo = [0; Weapon::ALL.len()];
        let amount = |item: &str| -> Result<u32, String> {
            Ok(f.get(body, &format!("inv[{item}]"))
                .unwrap_or(&Empty)
                .number()? as u32)
        };
        for i in 0..count {
            let name = f
                .get(body, &format!("weaponSlot[{i}]"))
                .ok_or("missing spawn slot")?
                .text()?;
            let weapon =
                Weapon::from_item(&name).ok_or_else(|| format!("unknown spawn weapon {name}"))?;
            if let Text(resource) = h.items.field(weapon.image(), "ammo") {
                ammo[weapon as usize] = amount(&resource)?;
            }
            weapons.push(weapon);
        }
        if !weapons.contains(&mounted) {
            return Err("unissued spawn weapon".into());
        }
        let hand = &c
            .settings
            .equipment
            .as_ref()
            .ok_or("missing spawn HUD")?
            .weapons
            .hand;
        let mut items = hand.counts(&BTreeMap::new());
        for (item, n) in &mut items {
            *n = amount(item)?;
        }
        c.inventory_panel = hand.purchase(&items)?;
        c.stock.items = items;
        c.role_weapons(weapons, ammo, mounted);
        c.sync_weapon_hud(true);
        Ok(())
    }
    pub(crate) fn select_side(&self, team: u8) -> Result<(), String> {
        if self.host.team != 0 && self.host.team != u32::from(team) {
            return Err("Select a team before joining the match".into());
        }
        Ok(())
    }
    pub fn respawn(&mut self, c: &Combat) -> Result<(V, f32), String> {
        let spawn = self.spawns.respawn(c)?;
        for flag in &mut self.flags {
            flag.overlap = false;
        }
        Ok(spawn)
    }
    pub fn bind_stands(
        &mut self,
        inv: &crate::Inventory,
        mesh: &mut crate::Mesh,
        mut next: usize,
    ) -> std::io::Result<usize> {
        for gun in &mut self.turrets {
            next = gun.bind(inv, mesh, next)?;
        }
        self.dishes.clear();
        for s in &self.scripts.sensors {
            let shape = &s.shape;
            let track = inv.append_fixture(mesh, shape, next, |mesh| {
                inv.bind_fixture(mesh, shape, "Ambient", next)
            })?;
            next = track.end();
            self.dishes.push(Dish {
                track: Arc::new(track),
                playing: false,
                destroyed: false,
                elapsed: 0,
            });
        }
        self.tracks.clear();
        for (&id, shape) in self.host.clips.keys().zip(&self.stands) {
            let track = inv.bind_fixture(mesh, shape, &self.host.clips[&id], next)?;
            next = track.end();
            self.tracks.push((id, Arc::new(track), 0));
        }
        Ok(next)
    }
    #[cfg(test)]
    pub(crate) fn check_dishes(&self, name: &str, a: &[[f32; 8]], b: &[[f32; 8]], active: bool) {
        let count = match name {
            "titan" | "dangerouscrossing" | "archipelago" => 4,
            "riverdance" | "minotaur" => 0,
            _ => 2,
        };
        assert_eq!(self.dishes.len(), count, "{name}");
        for d in &self.dishes {
            assert_eq!(d.playing, active, "{name}");
            let range = d.track.start()..d.track.end();
            assert_eq!(a[range.clone()] != b[range], active, "{name}");
        }
    }
    #[cfg(test)]
    pub(crate) fn check_station_hum(
        &self,
        stations: &crate::station::Stations,
        pads: &[crate::Shape],
    ) {
        let mut frames = vec![crate::EmitterFrame::default(); self.fixture_paths().count()];
        let (name, clip) = &self.scripts.station_hum;
        assert!(clip.path.ends_with("station_hum.wav"));
        for (i, id) in self.host.stations.keys().enumerate() {
            let at = self.host.models[id].position;
            let index = pads.iter().position(|p| p.position == at).unwrap();
            let active = stations.lights()[index / 32] & (1 << (index % 32)) != 0;
            assert_eq!(stations.station_sound(at), active.then_some(name.as_str()));
            let [x, y, z] = at;
            let right = V(1., 0., 0.);
            for distance in [1., clip.far + 1.] {
                self.fixture_audio(stations, V(x, y, z) - right * distance, right, &mut frames);
                let frame = frames[self.scripts.sensors.len() + i];
                assert_eq!(frame.start, u32::from(active && distance < clip.far));
                assert_eq!(frame.pan, 1.);
                assert_eq!(frame.volume, if active { clip.gain(distance) } else { 0. });
            }
        }
    }
    #[cfg(test)]
    pub(crate) fn check_sensors(&self, stations: &crate::station::Stations, active: bool) {
        let mut frames = vec![crate::EmitterFrame::default(); self.scripts.sensors.len()];
        let right = V(1., 0., 0.);
        for (i, s) in self.scripts.sensors.iter().enumerate() {
            let [x, y, z] = s.shape.position;
            let at = V(x, y, z);
            s.check(stations, active);
            let sound = &s.sound;
            assert_eq!(
                stations.sensor_profile(s.shape.position),
                active.then_some(s.profile.as_str())
            );
            assert!(sound.path.ends_with("sensor_hum.wav"));
            for side in [-1., 1.] {
                self.fixture_audio(stations, at - right * side, right, &mut frames);
                assert_eq!(frames[i].looping, 1);
                assert_eq!(frames[i].start, u32::from(active));
                assert_eq!(frames[i].pan, side);
                assert_eq!(frames[i].volume, if active { sound.gain(1.) } else { 0. });
            }
            self.fixture_audio(stations, at + right * (sound.far + 1.), right, &mut frames);
            assert_eq!(frames[i].start, 0);
            assert_eq!(frames[i].volume, 0.);
        }
    }
    #[cfg(test)]
    pub(crate) fn check_turret_aim(&self) {
        for model in &self.turrets {
            model.check_aim(&self.host);
        }
    }
    #[cfg(test)]
    pub(crate) fn stand_range(&self) -> std::ops::Range<usize> {
        match (self.tracks.first(), self.tracks.last()) {
            (Some(first), Some(last)) => first.1.start()..last.1.end(),
            _ => 0..0,
        }
    }
    pub(crate) fn damage_joints(&self, c: &Combat, out: &mut [u8; 120]) {
        let guns = self
            .turrets
            .iter()
            .filter_map(|g| g.damage_joints(&self.host));
        let dishes = self
            .dishes
            .iter()
            .zip(&self.scripts.sensors)
            .map(|(d, s)| (s.id, d.track.start()..d.track.end()));
        for (id, range) in guns.chain(dishes) {
            if let Some(body) = c.fixtures.iter().find(|f| f.id == id) {
                out[range].fill(body.damage_frame());
            }
        }
    }
    pub fn stand_poses(&self, out: &mut [[f32; 8]; 120], mut count: usize) -> usize {
        for gun in &self.turrets {
            count = gun.sample(&self.host, out, count);
        }
        for dish in &self.dishes {
            dish.track.sample(dish.elapsed, false, out);
            if dish.destroyed {
                for key in &mut out[dish.track.start()..dish.track.end()] {
                    key[7] = 2.;
                }
            }
            count = dish.track.end();
        }
        for (_, track, elapsed) in &self.tracks {
            track.sample(*elapsed, false, out);
            count = track.end();
        }
        count
    }
    pub(crate) fn advance_drop(
        &self,
        world: &crate::collision::World,
        gravity: f32,
        position: &mut V,
        velocity: &mut V,
    ) -> bool {
        self.scripts.advance_drop(
            world,
            gravity,
            crate::network::MOVE_MS as f32 / 1000.,
            position,
            velocity,
        )
    }
    pub(crate) fn flag_mount(&self, index: usize) -> Option<&FlagMount> {
        self.flags.get(index).map(|f| &f.mount)
    }
    pub fn models(&self) -> impl Iterator<Item = (&crate::Shape, &str)> {
        self.flags
            .iter()
            .map(|flag| (&flag.mount.home, flag.skin.as_str()))
    }
    pub fn poses<'a>(
        &'a self,
        range: &'a crate::targets::Range,
        rig: Option<&'a AimRig>,
        view: &'a ChaseView,
    ) -> impl Iterator<Item = [f32; 8]> + 'a {
        self.flag_transforms(move |carrier, mount| {
            if carrier == PLAYER {
                rig.and_then(|rig| mount.pose(rig, view))
            } else {
                range.flag_pose(carrier.checked_sub(BODY)? as usize, mount)
            }
        })
    }
    pub(crate) fn human_flag_transforms<'a>(
        &'a self,
        views: [Option<(&'a AimRig, ChaseView)>; 2],
    ) -> impl Iterator<Item = [f32; 8]> + 'a {
        self.flag_transforms(move |carrier, mount| {
            let i = match carrier {
                PLAYER => 0,
                BODY => 1,
                _ => return None,
            };
            let (rig, view) = views[i].as_ref()?;
            mount.pose(rig, view)
        })
    }
    fn flag_transforms<'a>(
        &'a self,
        pose: impl Fn(u32, &FlagMount) -> Option<[f32; 8]> + 'a,
    ) -> impl Iterator<Item = [f32; 8]> + 'a {
        self.flags.iter().map(move |flag| {
            if self.host.hidden.get(&flag.id) == Some(&true) {
                if self.fields.get(PLAYER, "holdingflag") == Some(&Object(flag.id))
                    && self.host.image.is_some()
                {
                    if let Some(p) = pose(PLAYER, &flag.mount) {
                        return p;
                    }
                } else if let Some(Object(id)) = self.fields.get(flag.id, "carrier") {
                    if let Some(p) = pose(*id, &flag.mount) {
                        return p;
                    }
                }
                return [0., 0., 0., 1., 0., 0., 0., -1.];
            }
            let [x, y, z] = flag.mount.home.position;
            let V(a, b, c) = flag.position - V(x, y, z);
            [0., 0., 0., 1., a, b, c, 1.]
        })
    }
    fn timers(&mut self, ms: u32) -> Result<(), String> {
        let mut faults = Faults::default();
        let mut elapsed = ms;
        while let Some(delay) = self.host.timers.remaining().filter(|d| *d <= elapsed) {
            elapsed -= delay;
            for event in self.host.timers.advance(delay).collect::<Vec<_>>() {
                faults.note(self.timer(event));
            }
        }
        drop(self.host.timers.advance(elapsed));
        faults.finish()
    }
    fn timer(&mut self, event: Action) -> Result<(), String> {
        let h = &mut self.host;
        let f = &mut self.fields;
        let s = &self.scripts;
        match event {
            Action::CtfRadio(thread) => {
                s.chat.process.run(h, f, &[Num(thread as f32)])?;
            }
            Action::CtfChatTimer(id, reset) => {
                let program = if reset {
                    &s.chat.reset
                } else {
                    &s.chat.timeout
                };
                program.run(h, f, &[Object(id)])?;
            }
            Action::CtfVoice(slot) => s.chat.run(h, f, slot)?,
            Action::MatchWarning(left) => {
                s.warning.run(h, f, &[Num(left as f32)])?;
            }
            Action::MatchClock => s.clock.forward(h, f, &[Object(GAME)])?,
            Action::CtfScores => self.score.refresh(h, f)?,
            Action::CtfDeleteTurret(id) => {
                h.turrets.remove(&id);
                self.turrets.retain(|m| m.id() != id);
                h.damage_fraction.remove(&id);
                h.repair_points.remove(&id);
            }
            Action::CtfCamp(team) => {
                s.camp.run(h, f, &[Num(team as f32)])?;
            }
            Action::CtfBoundary(player) => {
                if player == PLAYER
                    || player
                        .checked_sub(BODY)
                        .is_some_and(|i| (i as usize) < h.actors.len())
                {
                    s.boundary.run(h, f, &[Object(GAME), Object(player)])?;
                }
            }
            Action::CtfTouch(team) => {
                s.reset.run(h, f, &[Object(GAME), Num(team as f32)])?;
            }
            Action::CtfFade(id) => {
                s.fade.run(h, f, &[Object(GAME), Object(id)])?;
            }
            Action::CtfReturn(id) => {
                s.restore.run(h, f, &[Object(GAME), Object(id), Empty])?;
            }
            Action::CtfEval(i) => {
                let text = h.eval[i as usize]
                    .take()
                    .ok_or("missing timed expression")?;
                let body = format!("(){{{text}}}");
                let func = crate::script::function::Function::parse(&lex(&body)?)?;
                Program::link(&Definitions::default(), "ctfeval".into(), func)?.run(h, f, &[])?;
            }
            Action::CtfBegin | Action::CtfShow | Action::CtfHide => {
                let program = match event {
                    Action::CtfBegin => &s.begin,
                    Action::CtfShow => &s.show,
                    _ => &s.hide,
                };
                program.run(h, f, &[Object(GAME)])?;
            }
            _ => return Err("unexpected CTF event".into()),
        }
        Ok(())
    }
    pub(crate) fn throw_peer(&mut self, aim: V) -> Result<(), String> {
        let peer = self
            .host
            .actors
            .first_mut()
            .filter(|actor| actor.human)
            .ok_or("missing human peer")?;
        peer.aim = aim;
        self.scripts
            .drop
            .run(&mut self.host, &mut self.fields, &[Object(PEER)])?;
        self.apply_release()
    }
    pub fn throw(&mut self, pos: V, velocity: V, aim: V, size: V) -> Result<(), String> {
        let h = &mut self.host;
        let f = &mut self.fields;
        let Some(Object(_)) = f.get(PLAYER, "holdingflag") else {
            return Ok(());
        };
        let V(x, y, z) = pos;
        let V(w, d, height) = size;
        h.bounds = format!(
            "{} {} {z} {} {} {}",
            x - w * 0.5,
            y - d * 0.5,
            x + w * 0.5,
            y + d * 0.5,
            z + height
        );
        h.velocity = velocity;
        h.aim = aim;
        h.center = pos + V(0., 0., height * 0.5);
        self.scripts.drop.run(h, f, &[Object(CLIENT)])?;
        self.apply_release()
    }
    fn apply_release(&mut self) -> Result<(), String> {
        let h = &mut self.host;
        for (id, impulse) in std::mem::take(&mut h.releases) {
            let flag = self
                .flags
                .iter_mut()
                .find(|flag| flag.id == id)
                .ok_or("missing carried flag")?;
            flag.position = crate::script::runtime::as_vector(&Text(h.transforms[&id].clone()))?;
            flag.velocity = impulse * (1. / self.scripts.mass);
            flag.resting = false;
        }
        Ok(())
    }
    fn check_area(&mut self, body: u32, client: u32, point: V) -> Result<(), String> {
        let [x, y, w, d] = self.host.area;
        let outside = !(x..=x + w).contains(&point.0) || !(y..=y + d).contains(&point.1);
        if outside
            != self
                .fields
                .get(client, "outofbounds")
                .is_some_and(Val::truth)
        {
            let callback = if outside {
                &self.scripts.leave
            } else {
                &self.scripts.enter
            };
            callback.run(
                &mut self.host,
                &mut self.fields,
                &[Object(GAME), Object(ARMOUR), Object(body)],
            )?;
        }
        Ok(())
    }
    pub(crate) fn assign_generator_teams(&self, c: &mut Combat) {
        for (&id, &(bit, _)) in &self.host.generator_states {
            c.generators.teams[bit.trailing_zeros() as usize] = self
                .fields
                .get(id, "team")
                .and_then(|v| v.number().ok())
                .map(|n| n as u32);
        }
    }
    #[cfg(test)]
    pub(crate) fn test_plasma_muzzle(&self) -> V {
        self.host
            .turrets
            .values()
            .find(|t| t.team == 2 && t.barrel.eq_ignore_ascii_case("PlasmaBarrelLarge"))
            .unwrap()
            .muzzle
    }
    /// Queue a script timer that calls a function which does not exist.
    #[cfg(test)]
    pub(crate) fn inject_fault(&mut self) {
        let slot = self.host.eval.len();
        self.host.eval.push(Some("missingModFunction();".into()));
        self.host
            .timers
            .schedule(1., Action::CtfEval(slot as u8))
            .unwrap();
    }
    #[cfg(test)]
    pub(crate) fn flag_homes(&self) -> Vec<V> {
        self.models()
            .map(|(m, _)| V(m.position[0], m.position[1], m.position[2]))
            .collect()
    }
    #[cfg(test)]
    pub(crate) fn local_stat(&self, key: &str) -> f32 {
        self.fields
            .get(CLIENT, key)
            .map_or(0., |v| v.number().unwrap())
    }
    pub(crate) fn repair_asset(
        &mut self,
        id: u32,
        source: Option<usize>,
        local: bool,
        soiled: bool,
        done: Option<Val>,
    ) -> Result<(), String> {
        if local {
            self.fields.put(
                id,
                "repairedBy",
                Object(source.map_or(CLIENT, |i| PEER + i as u32)),
            );
        }
        if soiled {
            self.fields.put(id, "soiledByEnemyRepair", Num(1.));
        }
        if let Some(name) = done {
            self.scripts.repaired.run(
                &mut self.host,
                &mut self.fields,
                &[Object(GAME), Object(id), name],
            )?;
        }
        Ok(())
    }
    pub(crate) fn generator_id(&self, bit: u8) -> Option<u32> {
        self.host
            .generator_states
            .iter()
            .find(|(_, v)| v.0 == bit)
            .map(|(&id, _)| id)
    }
    pub(crate) fn install_fixture_collision(&self, world: &mut crate::collision::World) {
        for sensor in &self.scripts.sensors {
            for &tri in &sensor.faces {
                world.insert_body(tri);
            }
        }
        for model in &self.turrets {
            for &tri in model.collision.iter() {
                world.insert_body(tri);
            }
        }
    }
    pub(crate) fn install_stations(
        &self,
        c: &mut Combat,
        world: &mut crate::collision::World,
        stations: &[crate::Shape],
    ) {
        world.pad_fixtures = vec![None; stations.len()];
        for &id in self.host.stations.keys() {
            let shape = &self.host.models[&id];
            let Some(pad) = stations.iter().position(|s| s.position == shape.position) else {
                continue;
            };
            let team = self
                .fields
                .get(id, "team")
                .and_then(|v| v.number().ok())
                .unwrap_or_default() as u32;
            let mut body = crate::combat::turrets::Fixture::new(
                id,
                team,
                shape,
                c.settings.fixture_hulls["stationinventory"].clone(),
                self.scripts.station_capacity,
            );
            body.kind = crate::combat::turrets::Kind::Station(pad);
            world.pad_fixtures[pad] = Some(c.fixtures.len());
            c.fixtures.push(body);
        }
    }
    pub(crate) fn recorded_turret_pose(
        &self,
        model: usize,
        q: [f32; 4],
        direction: V,
    ) -> Option<Vec<[f32; 8]>> {
        let (t, m) = self.templates.get(model)?;
        m.recorded_pose(t.clone(), q, direction).ok()
    }
    pub(crate) fn turret_pose(&self, id: u32) -> Option<&[[f32; 8]]> {
        Some(&self.host.turrets.get(&id)?.pose)
    }
    pub(crate) fn add_turret(
        &mut self,
        c: &mut Combat,
        d: &mut crate::combat::turrets::Deployed,
    ) -> Result<(), String> {
        let (mut t, mut model) = self.templates[d.model].clone();
        let id = self.host.alloc();
        model.place(id, &mut t, d)?;
        self.fields.put(id, "team", Num(t.team as f32));
        self.fields.put(id, "needsNoPower", Num(1.));
        let hull = c.settings.fixture_hulls[&t.block.to_ascii_lowercase()].clone();
        c.fixtures.push(crate::combat::turrets::Fixture::new(
            id, t.team, &t.base, hull, t.capacity,
        ));
        self.host.turrets.insert(id, t);
        self.turrets.push(model);
        d.id = Some(id);
        Ok(())
    }
    pub(crate) fn install_turrets(&self, c: &mut Combat) {
        c.settings.repair = Some(self.scripts.repair.clone());
        c.fixtures = self
            .host
            .turrets
            .iter()
            .map(|(&id, t)| {
                let hull = c.settings.fixture_hulls[&t.block.to_ascii_lowercase()].clone();
                crate::combat::turrets::Fixture::new(id, t.team, &t.base, hull, t.capacity)
            })
            .collect();
        for s in &self.scripts.sensors {
            let block = &self.host.sensor_data[&s.id].1;
            let hull = c.settings.fixture_hulls[&block.to_ascii_lowercase()].clone();
            let mut body =
                crate::combat::turrets::Fixture::new(s.id, s.team, &s.shape, hull, s.capacity);
            body.kind = crate::combat::turrets::Kind::Sensor;
            c.fixtures.push(body);
        }
    }
    pub(crate) fn reset_beams(&mut self, c: &mut Combat) {
        for t in self.host.turrets.values_mut() {
            t.reset_beam();
        }
        c.turret_beams.clear();
        c.elf_modifier = 0.;
    }
    fn attacker(&self, by: Option<crate::settings::static_damage::Attacker>) -> Val {
        use crate::settings::static_damage::Attacker;
        match by {
            Some(Attacker::Local) => Object(CLIENT),
            Some(Attacker::Peer(i)) if i < self.host.actors.len() => Object(PEER + i as u32),
            _ => Empty,
        }
    }
    pub(crate) fn fire_turrets(
        &mut self,
        c: &mut Combat,
        world: &crate::collision::World,
        dt: f32,
    ) -> Result<(), String> {
        self.fixture_callbacks(c)?;
        let locked = turret::fire_turrets(&mut self.host, c, world, dt)?;
        let (_, homing) = c.warnings_for(crate::fire::Target::Local);
        c.incoming_warnings(locked[0], homing)
    }
    pub(crate) fn human_defenses(
        &mut self,
        c: &mut Combat,
        peer: &mut Combat,
        world: &crate::collision::World,
        dt: f32,
    ) -> Result<[(bool, bool); 2], String> {
        use crate::fire::Target;
        self.fixture_callbacks(c)?;
        let locks = turret::fire_turrets(&mut self.host, c, world, dt)?;
        // Fixed weapons and their projectiles live on the host side only.
        let (_, base_home) = c.warnings_for(Target::Local);
        let (a, b) = peer.warnings_for(Target::Armour(0));
        let (x, y) = c.warnings_for(Target::Armour(0));
        let warnings = [(a || locks[0], b || base_home), (x || locks[1], y)];
        for (actor, (lock, home)) in [c, peer].into_iter().zip(warnings) {
            actor.incoming_warnings(lock, home)?;
        }
        Ok(warnings)
    }
    pub(crate) fn fixture_callbacks(&mut self, c: &mut Combat) -> Result<(), String> {
        // Deployables follow all fixed mission and station slots.
        c.fixtures
            .retain(|t| !t.turret() || self.host.turrets.contains_key(&t.id));
        c.deployed_turrets
            .retain(|d| d.id.is_some_and(|id| self.host.turrets.contains_key(&id)));
        for (dish, s) in self.dishes.iter_mut().zip(&self.scripts.sensors) {
            dish.destroyed = c.fixtures.iter().any(|t| t.id == s.id && !t.intact());
        }
        for t in &mut c.fixtures {
            let data = if t.station().is_some() {
                INVENTORY
            } else if t.sensor() {
                self.host.sensor_data[&t.id].0
            } else {
                // Replay dispatches damage without running autonomous targeting.
                let mount = self.host.turrets.get_mut(&t.id).unwrap();
                mount.destroyed = !t.intact();
                mount.data
            };
            if std::mem::take(&mut t.disabled) {
                self.fields.put(
                    t.id,
                    "lastDamagedByTeam",
                    t.state.last_team.map_or(Empty, |x| Num(x as f32)),
                );

                self.scripts.disabled.forward(
                    &mut self.host,
                    &mut self.fields,
                    &[Object(data), Object(t.id)],
                )?;
            }
            let Some(old) = t.destroyed_from.take() else {
                continue;
            };
            let client = self.attacker(t.state.last_client);

            self.fields.put(t.id, "lastDamagedBy", client);
            self.scripts.destroy_fixture[&data].forward(
                &mut self.host,
                &mut self.fields,
                &[Object(data), Object(t.id), old.value()],
            )?;
        }
        for (source, peer, kind) in c.turret_hits.drain(..) {
            let victim = peer.map_or(CLIENT, |i| PEER + i as u32);
            self.scripts.actors.damaged.run(
                &mut self.host,
                &mut self.fields,
                &[
                    Object(GAME),
                    Object(victim),
                    Num(0.),
                    Num(kind),
                    Object(source),
                ],
            )?;
        }
        Ok(())
    }
    pub(crate) fn scene_paths(&self) -> impl Iterator<Item = &str> {
        self.fixture_paths()
            .chain((0..crate::targets::LIMIT).flat_map(|_| {
                self.scripts
                    .repair
                    .scripts
                    .sounds
                    .iter()
                    .map(|s| s.path.as_str())
            }))
    }
    pub(crate) fn scene_audio(
        &mut self,
        stations: &crate::station::Stations,
        eye: V,
        right: V,
        out: &mut [crate::EmitterFrame],
    ) {
        let scripts = &self.scripts.repair.scripts;
        let count = scripts.sounds.len();
        let (fixed, voices) = out.split_at_mut(out.len() - count * crate::targets::LIMIT);
        self.fixture_audio(stations, eye, right, fixed);
        if count == 0 {
            return;
        }
        for (i, frames) in voices.chunks_exact_mut(count).enumerate() {
            if let Some(actor) = self
                .host
                .actors
                .get_mut(i)
                .filter(|p| p.state.death.is_none())
            {
                actor
                    .repair
                    .audio(scripts, actor.state.center - eye, right, frames);
            } else {
                for (voice, clip) in frames.iter_mut().zip(&scripts.sounds) {
                    *voice = crate::EmitterFrame {
                        looping: clip.looping as u32,
                        ..Default::default()
                    };
                }
            }
        }
    }
    fn fixture_paths(&self) -> impl Iterator<Item = &str> {
        self.scripts
            .sensors
            .iter()
            .map(|s| s.sound.path.as_str())
            .chain(
                self.host
                    .stations
                    .keys()
                    .map(|_| self.scripts.station_hum.1.path.as_str()),
            )
    }
    pub(crate) fn fixture_sources<'a>(
        &'a self,
        stations: &'a crate::station::Stations,
    ) -> impl Iterator<Item = ([f32; 3], &'a crate::settings::StateSound, bool)> + 'a {
        let sensors = self.scripts.sensors.iter().map(move |s| {
            (
                s.shape.position,
                &s.hum,
                &s.sound,
                stations.sensor_sound(s.shape.position),
            )
        });
        let pads = self.host.stations.keys().map(move |id| {
            let at = self.host.models[id].position;
            let (name, clip) = &self.scripts.station_hum;
            (at, name, clip, stations.station_sound(at))
        });
        sensors.chain(pads).map(|(at, name, clip, playing)| {
            (
                at,
                clip,
                playing.is_some_and(|s| s.eq_ignore_ascii_case(name)),
            )
        })
    }
    pub(crate) fn fixture_audio(
        &self,
        stations: &crate::station::Stations,
        eye: V,
        right: V,
        out: &mut [crate::EmitterFrame],
    ) {
        for (([x, y, z], clip, active), frame) in self.fixture_sources(stations).zip(out) {
            let delta = V(x, y, z) - eye;
            let volume = if active {
                clip.gain(delta.length())
            } else {
                0.
            };
            *frame = crate::EmitterFrame {
                volume,
                pan: crate::combat::stereo_pan(delta, right),
                looping: 1,
                start: u32::from(volume > 0.),
            };
        }
    }
    pub(crate) fn update_power(&mut self, stations: &crate::station::Stations) {
        turret::power(&mut self.host, stations);
        for (dish, sensor) in self.dishes.iter_mut().zip(&self.scripts.sensors) {
            dish.playing = stations.sensor_ambient(sensor.shape.position);
        }
    }
    pub(crate) fn update_stations(&mut self, stations: &crate::station::Stations, c: &Combat) {
        if let Some(config) = &c.settings.station {
            self.host.sync_stations(stations, config);
        }
    }
    pub(crate) fn leave_objectives(&mut self, c: &mut Combat) {
        c.range.restore_range_kits(&c.settings);
        c.range.aim_targets.fill(crate::targets::AimTarget::Local);
        let count = c.range.roster().len();
        for i in 0..count {
            c.range.repair_pose(i, None);
            c.resupply_runner(i, true);
        }
        for peer in &mut self.host.actors {
            peer.repair = Default::default();
            peer.spawned = false;
            peer.switched = false;
            peer.purchased = false;
            peer.suit = None;
        }
    }
    pub(crate) fn repairs(
        &mut self,
        c: &mut Combat,
        world: &crate::collision::World,
    ) -> Result<(), String> {
        for i in 0..self.host.actors.len() {
            let id = PEER + i as u32;
            let peer = &self.host.actors[i];
            let eye = peer.state.center + V(0., 0., peer.state.half.2 * 0.75);
            c.range.repair_pose(i, None);
            let mut session = std::mem::take(&mut self.host.actors[i].repair);
            let Some(&range) = self.host.ai.repair_ranges.get(&id) else {
                continue;
            };
            let Some(at) = self
                .host
                .ai
                .objects
                .get(&id)
                .and_then(|t| self.host.repair_points.get(t))
            else {
                continue;
            };
            let point = *at;
            let delta = point - eye;
            let distance = delta.length();
            if distance > range || distance <= 0. || c.range.repair_power(i).is_none() {
                continue;
            }
            let contact = session.service(self, c, world, i, eye, delta * (1. / distance))?;
            c.range.repair_pose(i, Some((point, contact)));
            self.host.actors[i].repair = session;
        }
        Ok(())
    }
    pub(crate) fn purchases(&mut self, c: &mut Combat) -> Result<(), String> {
        for (i, peer) in self.host.actors.iter_mut().enumerate() {
            if c.range.objectives() {
                c.range.aim_targets[i] = self.host.ai.aim(PEER + i as u32, &self.fields);
            }
            if std::mem::take(&mut peer.purchased) {
                let armor = peer.suit.take().unwrap_or(peer.state.armour);
                let pack = inventory::pack(&self.fields, BODY + i as u32);
                let bought = self.host.items.weapon(&self.fields, BODY + i as u32)?;
                c.range.equip_runner(i, armor, bought, pack, &c.settings)?;
                c.resupply_runner(i, bought.is_some());
            } else if std::mem::take(&mut peer.switched) {
                if let Some(weapon) = self.host.items.weapon(&self.fields, BODY + i as u32)? {
                    c.range.change_weapon(i, weapon);
                    c.resupply_runner(i, true);
                }
            }
        }
        Ok(())
    }
    pub fn tick(
        &mut self,
        c: &Combat,
        world: &crate::collision::World,
        pos: V,
        velocity: V,
        mounted: bool,
        ms: u32,
    ) -> Result<Option<Notice>, String> {
        let ([local, _], result) = self.tick_clients(c, world, pos, velocity, mounted, ms);
        result.map(|()| local)
    }
    pub(crate) fn send_chat(
        &mut self,
        sender: usize,
        team: bool,
        text: String,
    ) -> Result<(), String> {
        let client = *[CLIENT, PEER].get(sender).ok_or("unknown chat sender")?;
        let scripts = &self.scripts.chat;
        if self.fields.global_value("$Host::MaxMessageLen").is_none() {
            for program in &scripts.defaults {
                program.run(&mut self.host, &mut self.fields, &[])?;
            }
        }
        scripts.submit[team as usize].run(
            &mut self.host,
            &mut self.fields,
            &[Object(client), Text(text)],
        )?;
        Ok(())
    }
    pub(crate) fn tick_clients(
        &mut self,
        c: &Combat,
        world: &crate::collision::World,
        pos: V,
        velocity: V,
        mounted: bool,
        ms: u32,
    ) -> ([Option<Notice>; 2], Result<(), String>) {
        let mut faults = Faults::default();
        if self.host.cycle {
            self.score.close(); // Offline practice restarts the same mission on cycleMissions.
            self.turrets
                .retain(|m| self.initial.0.turrets.contains_key(&m.id()));
            (self.host, self.fields, self.hud) = (*self.initial).clone();
            for flag in &mut self.flags {
                flag.overlap = false;
            }
        }
        if self.host.team == 0 {
            self.host.team = c.range.team(None).into();
            self.fields.put(CLIENT, "team", Num(self.host.team as f32));
            faults.note(
                self.scripts
                    .start
                    .run(&mut self.host, &mut self.fields, &[Object(GAME)]),
            );
        }
        faults.note(
            self.scripts
                .actors
                .sync(&mut self.host, &mut self.fields, c, pos),
        );
        if self.host.dead && c.status.health > 0. {
            self.fields
                .put(CLIENT, "spawnTime", Num(self.host.timers.now_ms() as f32));
        }
        self.host.dead = c.status.health <= 0.;
        for t in &c.fixtures {
            self.host.damage_fraction.insert(t.id, t.damage_fraction());
            let [x, y, z] = t.position;
            self.host.repair_points.insert(
                t.id,
                if t.station().is_some() {
                    V(x, y, z)
                } else {
                    t.center
                },
            );
        }
        let mut disabled = Vec::new();
        let mut destroyed = Vec::new();
        for (&id, (bit, state)) in &mut self.host.generator_states {
            if let Some(g) = &c.settings.generator {
                self.host
                    .damage_fraction
                    .insert(id, c.generators.damage_level(*bit) / g.maximum);
            }
            let center = world
                .generators
                .iter()
                .find(|g| g.0 == *bit)
                .map_or(self.host.generators[&id], |g| g.1);
            self.host.repair_points.insert(id, center);
            let next = c.generators.condition(*bit);
            if *state != next && next == crate::settings::static_damage::Condition::Disabled {
                self.fields.put(
                    id,
                    "lastDamagedByTeam",
                    c.generators
                        .last_team(*bit)
                        .map_or(Empty, |t| Num(t as f32)),
                );
                disabled.push(id);
            }
            if *state != next && next == crate::settings::static_damage::Condition::Destroyed {
                destroyed.push((id, *state, c.generators.last_client(*bit)));
            }
            *state = next;
        }
        for id in disabled {
            faults.note(self.scripts.disabled.forward(
                &mut self.host,
                &mut self.fields,
                &[Object(GENERATOR), Object(id)],
            ));
        }
        for (id, old, by) in destroyed {
            let client = self.attacker(by);
            self.fields.put(id, "lastDamagedBy", client);
            faults.note(self.scripts.destroy_generator.forward(
                &mut self.host,
                &mut self.fields,
                &[Object(GENERATOR), Object(id), old.value()],
            ));
        }
        let center = pos + V(0., 0., c.player_size().2 * 0.5);
        self.host.center = center;
        self.host.velocity = velocity;
        if !self.host.dead {
            faults.note(self.check_area(PLAYER, CLIENT, pos));
        }
        for i in 0..self.host.actors.len() {
            let actor = self.host.actors[i].state;
            if actor.death.is_none() {
                faults.note(self.check_area(BODY + i as u32, PEER + i as u32, actor.center));
            }
        }
        faults.note(self.timers(ms));
        faults.note(self.apply_release());
        if self.host.dead && self.host.image.is_some() {
            faults.note(self.throw(pos, velocity, V::default(), c.player_size()));
        }
        let h = &mut self.host;
        let f = &mut self.fields;

        h.mounted = mounted;
        faults.note(turret::select(
            h,
            f,
            &self.scripts.select_turret,
            world,
            c,
            ms,
            &self.turrets,
        ));
        for flag in &mut self.flags {
            let id = flag.id;
            if f.get(id, "isHome").is_some_and(Val::truth) {
                let [x, y, z] = flag.mount.home.position;
                flag.position = V(x, y, z);
                flag.resting = true;
                if h.timeout == Some(id) {
                    h.timeout = None;
                }
            } else if !flag.resting && h.hidden.get(&id) != Some(&true) {
                flag.resting = self.scripts.advance_drop(
                    world,
                    c.settings.tuning.gravity,
                    ms as f32 / 1000.,
                    &mut flag.position,
                    &mut flag.velocity,
                );
                let at = crate::script::runtime::vector_text(flag.position).text();
                if let Some(at) = faults.note(at) {
                    h.transforms.insert(id, at);
                }
            }
            let wet = if h.hidden.get(&id) == Some(&true)
                || f.get(id, "isHome").is_some_and(Val::truth)
            {
                0.
            } else {
                c.water
                    .item_coverage(flag.position, 0., self.scripts.bounds)
            };
            if wet > 0. && !flag.wet {
                faults.note(self.scripts.liquid.run(
                    h,
                    f,
                    &[
                        Object(DATA),
                        Object(id),
                        Num(wet),
                        Num(c.water.kind as u8 as f32),
                    ],
                ));
            }
            flag.wet = wet > 0.;
            let inside = (center - flag.position).length() <= self.scripts.radius;
            if h.timeout == Some(id) && (!inside || h.dead) {
                h.timeout = None;
            }
            let touch = !h.dead
                && h.timeout != Some(id)
                && !mounted
                && h.hidden.get(&id) != Some(&true)
                && inside;
            if touch && !flag.overlap {
                faults.note(self.scripts.contact.run(
                    h,
                    f,
                    &[Object(DATA), Object(id), Object(PLAYER)],
                ));
            }
            flag.overlap = touch;
            for i in 0..h.actors.len() {
                let peer = &mut h.actors[i];
                let inside = (peer.state.center - flag.position).length() <= self.scripts.radius;
                if peer.timeout == Some(id)
                    && (!inside
                        || peer.state.death.is_some()
                        || flag.resting && f.get(id, "isHome").is_some_and(Val::truth))
                {
                    peer.timeout = None
                }
                let touching = inside
                    && peer.timeout != Some(id)
                    && peer.state.death.is_none()
                    && h.hidden.get(&id) != Some(&true);
                let prev = peer.overlap.contains(&id);
                if touching && !prev {
                    peer.overlap.push(id);
                    faults.note(self.scripts.contact.run(
                        h,
                        f,
                        &[Object(DATA), Object(id), Object(BODY + i as u32)],
                    ));
                } else if !touching && prev {
                    peer.overlap.retain(|v| *v != id);
                }
            }
        }
        if c.range.human.is_none() {
            let selection = &self.scripts.actors.selection;
            faults.note(selection.roles(h, f, c.range.objective_mode()));
            selection.sight(h, world, ms, c.concealed());
            faults.note(selection.prepare(h, f, c, ms));
            faults.note(selection.update(h, f, ms));
            if c.range.objectives() {
                faults.note(selection.engagement.update(h, f, c, ms));
            }
        }
        for dish in &mut self.dishes {
            if dish.playing {
                dish.elapsed = (dish.elapsed + ms) % dish.track.duration_ms();
            }
        }
        for (id, track, elapsed) in &mut self.tracks {
            *elapsed = if h.threads[id].1 {
                elapsed.saturating_add(ms).min(track.duration_ms())
            } else {
                elapsed.saturating_sub(ms)
            };
        }
        self.hud.advance(ms);
        faults.note(self.hud.deliver(h));

        // Host bindings already convert local team messages to messageClient.
        // The visitor is the first actor in the two-human session. Their team
        // broadcasts remain in the original messageTeam form.
        let visitor = h
            .actors
            .first()
            .filter(|a| a.human)
            .map(|a| a.state.team as u32);
        let mut notices: [Option<Notice>; 2] = [None, None];
        let mut collect = |i: usize, item: Result<Notice, String>| {
            if let Some(item) = faults.note(item).filter(|n| *n != Notice::default()) {
                notices[i].get_or_insert_with(Notice::default).append(item);
            }
        };
        let radio = std::mem::take(&mut h.chat.radio);
        let packets = h.requests.drain(..);
        if let Some(ui) = &c.settings.equipment {
            for (_, name, args) in packets {
                let deliver = |recipient: u32, body: &[Val]| -> Result<Notice, String> {
                    let mut packet = vec![Object(recipient)];
                    packet.extend_from_slice(body);
                    ui.client_notice(&[packet])
                };
                match (name.as_str(), args.as_slice()) {
                    ("chatmessage", [Object(CLIENT), _, packet @ ..]) => {
                        collect(0, ui.chat_notice(packet))
                    }
                    ("chatmessage", [Object(PEER), _, packet @ ..]) if visitor.is_some() => {
                        collect(1, ui.chat_notice(packet))
                    }
                    ("messageclient", [Object(CLIENT), ..]) => {
                        collect(0, ui.client_notice(&[args]))
                    }
                    ("messageclient", [Object(PEER), ..]) if visitor.is_some() => {
                        collect(1, ui.client_notice(&[args]))
                    }
                    ("messageteam", [team, body @ ..])
                        if visitor.is_some_and(|t| team.number() == Ok(t as f32)) =>
                    {
                        collect(1, deliver(PEER, body))
                    }
                    ("deathmessage", [_, Text(line), ..]) if !line.is_empty() => {
                        collect(0, deliver(CLIENT, &args));
                        if visitor.is_some() {
                            collect(1, deliver(PEER, &args));
                        }
                    }
                    ("messageall", [Text(key), ..])
                        if key.eq_ignore_ascii_case("MsgGameOver")
                            || key.eq_ignore_ascii_case("MsgMissionEnd") =>
                    {
                        collect(0, deliver(CLIENT, &args));
                        if visitor.is_some() {
                            collect(1, deliver(PEER, &args));
                        }
                    }
                    _ => {}
                }
            }
            for packet in radio {
                collect(0, ui.radio_notice(&packet));
            }
        }
        (notices, faults.finish())
    }
}
#[cfg(test)]
fn check_aa(mut live: Live, settings: &crate::settings::Settings) {
    let (&id, t) = live.host.turrets.iter().find(|(_, t)| t.team == 2).unwrap();
    let at = t.muzzle + V(0., 25., 4.);
    let mut victim = Combat::new(Default::default(), settings.clone());
    let start = victim.status.health;
    let scene = crate::collision::World::empty();
    let eye = at + V(0., 0., victim.eye_height());
    let mut fired = Vec::new();
    let mut impacts = 0;
    let mut traced = false;
    for tick in 0..465 {
        // Hold cold past activation, then lose heat after the first shot.
        let rate = if tick >= 200 && fired.is_empty() {
            1.
        } else {
            -1.
        };
        victim.tracking.local_jets(rate, 0.008);
        live.tick(&victim, &scene, at, V::default(), false, 8)
            .unwrap();
        live.fire_turrets(&mut victim, &scene, 0.008).unwrap();
        victim.tick(0.008, &scene, eye, &mut V::default(), V(0., 1., 0.));
        if victim.bolt_segment(0)[3] > 0. {
            traced = true;
            assert_eq!(victim.bolt_segment(0)[7], 8.);
        }
        impacts += victim.turret_hits.len();
        for voice in victim
            .vehicle_audio(eye, V(1., 0., 0.))
            .0
            .into_iter()
            .filter(|v| *v != 0)
        {
            if settings.sounds[voice as usize - 1]
                .path
                .ends_with("turret_aa_fire.wav")
            {
                fired.push(tick);
                victim.tracking.local_jets(-1., 1.);
            }
        }
    }
    assert_eq!(
        fired.len(),
        2,
        "{fired:?} {impacts} {traced} {:?}",
        live.host.turrets[&id].target
    );
    assert!((398..=401).contains(&fired[0]));
    assert!((43..=44).contains(&(fired[1] - fired[0])));
    assert_eq!(impacts, 2);
    assert!(traced && victim.status.health < start && !victim.callback_error);
}
#[test]
#[ignore = "requires local installer"]
fn turret_credit() {
    let (inv, settings) = crate::Inventory::load_game(Path::new(crate::INSTALLER)).unwrap();
    let mut live = inv.terrain("titan").unwrap().ctf.unwrap();
    let mut c = Combat::new(Default::default(), settings);
    live.install_turrets(&mut c);
    live.assign_generator_teams(&mut c);
    let mut world = crate::collision::World::empty();
    let i = c.fixtures.iter().position(|t| t.team == 2).unwrap();
    let at = c.fixtures[i].center;
    let away = at + V(0., 250., 0.);
    world.insert_terrain(
        away + V(-20., -20., 0.),
        away + V(20., -20., 0.),
        away + V(0., 20., 0.),
    );
    assert!(c.range.place_on_team(
        &world,
        &c.settings.damage,
        away + V(0., 0., 8.),
        V(0., 0., -1.),
        0,
        1
    ));
    live.tick(&c, &world, away, V::default(), false, 8).unwrap();
    for _ in 0..40 {
        c.test_blast(
            &world,
            crate::combat::Weapon::Disc,
            at,
            c.settings.tuning.disc,
        );
        if !c.fixtures[i].enabled() {
            break;
        }
    }
    assert!(c.fixtures[i].intact() && !c.fixtures[i].enabled());
    let finish = crate::combat::Hit {
        slot: crate::combat::Weapon::Disc as usize,
        owner: Some(0),
        amount: 100.,
        point: at,
        momentum: V::default(),
    };
    c.hit_fixture(i, finish);
    assert!(!c.fixtures[i].intact());
    live.fire_turrets(&mut c, &world, 0.008).unwrap();
    live.fire_turrets(&mut c, &world, 0.008).unwrap();
    assert_eq!(live.fields.get(CLIENT, "turretDestroys"), Some(&Num(1.)));
    let j = c
        .fixtures
        .iter()
        .rposition(|t| !t.sensor() && t.team == 2)
        .unwrap();
    assert_ne!(i, j);
    c.hit_fixture(j, finish);
    live.fire_turrets(&mut c, &world, 0.008).unwrap();
    assert_eq!(live.fields.get(PEER, "turretDestroys"), Some(&Num(1.)));
    let (&friendly, &(own, _)) = live
        .host
        .generator_states
        .iter()
        .find(|(id, _)| live.fields.get(**id, "team") == Some(&Num(1.)))
        .unwrap();
    c.generators.hit(
        &c.settings,
        own,
        live.host.generators[&friendly],
        crate::combat::Weapon::Disc,
        100.,
    );
    assert!((c.generators.damage_level(own) - 0.8).abs() < 1e-5);
    assert_eq!(
        c.generators.condition(own),
        crate::settings::static_damage::Condition::Enabled
    );
    let (&generator, &(bit, _)) = live
        .host
        .generator_states
        .iter()
        .find(|(id, _)| live.fields.get(**id, "team") == Some(&Num(2.)))
        .unwrap();
    c.generators.hit(
        &c.settings,
        bit,
        live.host.generators[&generator],
        crate::combat::Weapon::Disc,
        100.,
    );
    for _ in 0..2 {
        live.tick(&c, &world, away, V::default(), false, 8).unwrap();
    }
    assert_eq!(live.fields.get(CLIENT, "genDestroys"), Some(&Num(1.)));
}
#[test]
#[ignore = "requires local installer"]
fn elf_turret() {
    let (inv, settings) = crate::Inventory::load_game(Path::new(crate::INSTALLER)).unwrap();
    let t = inv.terrain("titan").unwrap();
    let mut mesh = inv.interiors(&t.instances).unwrap();
    inv.append_shapes(&mut mesh, &t.fixtures).unwrap();
    let mut c = Combat::new(Default::default(), settings);
    let mut grid = crate::station::Stations::new(&t, &mesh, c.settings.station.as_ref());
    grid.sync_power(&c).unwrap();
    let mut live = t.ctf.unwrap();
    live.install_turrets(&mut c);
    live.update_power(&grid);
    let (&id, t) = live
        .host
        .turrets
        .iter()
        .find(|(_, t)| t.team == 2 && t.barrel.eq_ignore_ascii_case("ELFBarrelLarge"))
        .unwrap();
    assert!(t.powered);
    let origin = t.muzzle;
    for (&key, t) in &mut live.host.turrets {
        t.powered &= key == id;
    }
    let scene = crate::collision::World::empty();

    let at = origin + V(0., 25., 4.);
    let health = c.status.health;
    let mut contact = 0;
    for _ in 0..330 {
        live.tick(&c, &scene, at, V::default(), false, 8).unwrap();
        live.fire_turrets(&mut c, &scene, 0.008).unwrap();
        if !c.turret_beams.is_empty() {
            assert_eq!(c.turret_beams.len(), 1);
            assert!(c.turret_beams[0].1.iter().all(|v| *v != 0));
            assert_eq!(c.elf_modifier, -1.);
            if contact == 0 {
                let (voices, mix) = c.beam_audio(at, V(1., 0., 0.));
                assert!(voices
                    .iter()
                    .all(|&v| v > 0 && c.settings.sounds[v as usize - 1].looping));
                assert!(mix[1][0] > 0.);
                assert_eq!(c.shield_flash, 1.);
                assert_eq!(c.status.health, health);
                c.energy = 0.;
            }
            contact += 1;
            if contact == 5 {
                break;
            }
        }
    }
    assert_eq!(contact, 5);
    assert!(c.status.health < health);
    assert_eq!(c.turret_hits.len(), 1);
    live.host.turrets.get_mut(&id).unwrap().powered = false;
    live.fire_turrets(&mut c, &scene, 0.008).unwrap();
    assert!(c.turret_beams.is_empty());
    assert_eq!(c.elf_modifier, 0.);
    assert_eq!(c.beam_audio(at, V(1., 0., 0.)).0, [0, 0]);
    let mut scene = scene;
    scene.insert_terrain(
        at + V(-4., -4., 0.),
        at + V(4., -4., 0.),
        at + V(0., 4., 0.),
    );
    assert!(c.range.place_on_team(
        &scene,
        &c.settings.damage,
        at + V(0., 0., 6.),
        V(0., 0., -1.),
        0,
        1
    ));
    let base = c.range.power(0).0.rate;
    live.host.turrets.get_mut(&id).unwrap().powered = true;
    let away = at + V(0., 150., 0.);
    for _ in 0..360 {
        live.tick(&c, &scene, away, V::default(), false, 8).unwrap();
        live.fire_turrets(&mut c, &scene, 0.008).unwrap();
        if !c.turret_beams.is_empty() {
            break;
        }
    }
    assert_eq!(c.elf_modifier, 0.);
    assert_eq!(c.range.power(0).0.rate, base - 1.);
    live.host.turrets.get_mut(&id).unwrap().powered = false;
    live.fire_turrets(&mut c, &scene, 0.008).unwrap();
    assert!((c.range.power(0).0.rate - base).abs() < 1e-6);
    live.host.turrets.get_mut(&id).unwrap().powered = true;
    let i = c.fixtures.iter().position(|t| t.id == id).unwrap();
    c.fixtures[i].state.condition = crate::settings::static_damage::Condition::Disabled;
    c.fixtures[i].state.energy = 0.;
    for _ in 0..160 {
        live.tick(&c, &scene, away, V::default(), false, 8).unwrap();
        live.fire_turrets(&mut c, &scene, 0.008).unwrap();
        assert!(live.host.turrets[&id].target.is_none());
    }
    assert_eq!(c.fixtures[i].state.energy, 0.);
    c.fixtures[i].state.condition = crate::settings::static_damage::Condition::Enabled;
    live.tick(&c, &scene, away, V::default(), false, 8).unwrap();
    live.fire_turrets(&mut c, &scene, 0.008).unwrap();
    assert!(c.fixtures[i].state.energy > 0.);
}
#[test]
#[ignore = "requires local installer"]
fn missile_turret() {
    let (inv, settings) = crate::Inventory::load_game(Path::new(crate::INSTALLER)).unwrap();
    let t = inv.terrain("raindance").unwrap();
    let mut mesh = inv.interiors(&t.instances).unwrap();
    inv.append_shapes(&mut mesh, &t.fixtures).unwrap();
    let mut c = Combat::new(Default::default(), settings);
    let mut grid = crate::station::Stations::new(&t, &mesh, c.settings.station.as_ref());
    grid.sync_power(&c).unwrap();
    let mut live = t.ctf.unwrap();
    live.install_turrets(&mut c);
    live.update_power(&grid);
    let (&id, t) = live
        .host
        .turrets
        .iter()
        .find(|(_, t)| t.team == 2 && t.barrel.eq_ignore_ascii_case("MissileBarrelLarge"))
        .unwrap();
    assert!(t.powered);
    let origin = t.muzzle;
    for (&key, t) in &mut live.host.turrets {
        t.powered &= key == id;
    }
    let scene = crate::collision::World::empty();
    c.tracking.local_jets(1., 1.);
    let mut launched = false;
    let mut warnings = 0;
    for (range, ticks) in [(20., 220), (80., 430)] {
        for _ in 0..ticks {
            let at = origin + V(if launched { 2. } else { 0. }, range, 5.);
            let eye = at + V(0., 0., c.eye_height());
            live.tick(&c, &scene, at, V::default(), false, 8).unwrap();
            live.fire_turrets(&mut c, &scene, 0.008).unwrap();
            c.tick(0.008, &scene, eye, &mut V::default(), V(0., 1., 0.));
            warnings |= c.tracking.audio.mask;
            if range == 20. {
                assert_eq!(warnings, 0);
            }
            for lock in c.tracking.guidance.iter().flatten() {
                assert!(range > 40.);
                assert_eq!(*lock, crate::fire::Lock::Object(crate::fire::Target::Local));
                launched = true;
            }
            if !c.turret_hits.is_empty() {
                break;
            }
        }
    }
    assert!(launched);
    assert_eq!(warnings & 8, 8);
    c.incoming_warnings(false, false).unwrap();
    assert_eq!(c.tracking.audio.mask, 0);
    c.incoming_warnings(true, false).unwrap();
    assert_eq!(c.tracking.audio.mask, 4);
    c.incoming_warnings(true, true).unwrap();
    assert_eq!(c.tracking.audio.mask, 12);
    c.incoming_warnings(false, false).unwrap();
    c.incoming_warnings(true, true).unwrap();
    assert_eq!(c.tracking.audio.mask, 8);
    c.incoming_warnings(false, false).unwrap();
    assert_eq!(c.tracking.audio.mask, 0);
    assert_eq!(c.turret_hits.len(), 1);
    assert!(!c.callback_error);
}
#[test]
#[ignore = "requires local installer"]
fn ctf_live() {
    let (inv, settings) = crate::Inventory::load_game(Path::new(crate::INSTALLER)).unwrap();
    let t = inv.terrain("archipelago").unwrap();
    let mut mesh = inv.interiors(&t.instances).unwrap();
    inv.append_shapes(&mut mesh, &t.fixtures).unwrap();
    let world = crate::collision::World::new(&t, &mesh, &settings.ground);
    let mut sim = crate::movement::Simulation::new(&t, &mesh, settings);
    sim.append_vehicle_scene(&inv, &mut mesh, &t).unwrap();
    assert!(
        mesh.names.iter().any(|s| s == "skins/beagle.flag"),
        "{:?}",
        mesh.names
    );
    assert!(mesh.names.iter().any(|s| s == "skins/dsword.flag"));
    let mut c = Combat::new(Default::default(), sim.settings().clone());
    let mut grid = crate::station::Stations::new(&t, &mesh, c.settings.station.as_ref());
    let mut live = t.ctf.unwrap();
    let mut powered = live.clone();
    let mut guns = crate::Mesh::default();
    let mut next = 0;
    for gun in &mut powered.turrets {
        next = gun.bind(&inv, &mut guns, next).unwrap();
    }
    let poses = |l: &Live| {
        let mut out = [[0.; 8]; 120];
        assert_eq!(l.stand_poses(&mut out, 0), next);
        out
    };
    let rest = poses(&powered);
    let test = |l: &mut Live, grid: &mut crate::station::Stations, team: u32, blocked: bool| {
        grid.sync_power(&c).unwrap();
        l.update_power(grid);
        let (&id, t) = l.host.turrets.iter().find(|(_, t)| t.team == team).unwrap();
        let mut scene = crate::collision::World::empty();
        if blocked {
            let at = t.muzzle + V(0., 8., 0.);
            scene.insert(
                at + V(-4., 0., -2.),
                at + V(4., 0., -2.),
                at + V(0., 0., 4.),
            );
        }
        l.tick(
            &c,
            &scene,
            t.muzzle + V(0., 16., 0.),
            V(3., 0., 0.),
            false,
            200,
        )
        .unwrap();
        let t = &l.host.turrets[&id];
        (t.powered, t.target)
    };
    assert_eq!(test(&mut powered, &mut grid, 1, false), (true, None));
    assert_eq!(
        test(&mut powered, &mut grid, 2, false),
        (true, Some(PLAYER))
    );
    assert_eq!(poses(&powered), rest);
    assert_eq!(
        test(&mut powered, &mut grid, 2, false),
        (true, Some(PLAYER))
    );
    let partial = poses(&powered);
    assert_ne!(partial, rest);
    assert_eq!(test(&mut powered, &mut grid, 2, true), (true, None));
    let full = poses(&powered);
    assert_ne!(full, partial);
    assert_eq!(test(&mut powered, &mut grid, 2, true), (true, None));
    assert_eq!(poses(&powered), full);
    grid.outage = u8::MAX;
    assert_eq!(test(&mut powered, &mut grid, 2, false), (false, None));
    assert_ne!(poses(&powered), full);
    assert_eq!(test(&mut powered, &mut grid, 2, false), (false, None));
    assert_eq!(poses(&powered), rest);
    grid.outage = 0;
    assert_eq!(
        test(&mut powered, &mut grid, 2, false),
        (true, Some(PLAYER))
    );
    check_aa(powered, &c.settings);
    let mut clock = live.clone();
    let mut timed = clock.clone();
    assert_eq!(
        timed.fields.global_value("$Host::TimeLimit"),
        Some(&Num(30.))
    );
    timed.fields.global("$Host::TimeLimit", Num(0.5));
    let middle = (live.flags[0].position + live.flags[1].position) * 0.5;
    let advance = |t: &mut Live, dt| t.tick(&c, &world, middle, V::default(), false, dt).unwrap();
    advance(&mut timed, 8);
    assert_eq!(timed.hud.clock_ms(), 29992);
    let (rect, initial_clock) = timed.clock_panel().unwrap();
    assert_eq!(rect, [16, 38, 65, 23]);
    // The sensor symbol must show through around the clock glyphs.
    let pixels = initial_clock.as_chunks::<4>().0;
    assert!(pixels.iter().any(|p| p[3] > 0));
    for (i, pixel) in pixels.iter().enumerate() {
        assert!(pixel[3] <= 229);
        if !(10..55).contains(&(i % 65)) || !(4..17).contains(&(i / 65)) {
            assert_eq!(*pixel, [0; 4]);
        }
    }
    let initial_clock = initial_clock.to_vec();
    advance(&mut timed, 1000);
    assert_ne!(timed.clock_panel().unwrap().1, initial_clock);
    assert_eq!(timed.hud.clock_ms(), 28992);
    let n = advance(&mut timed, 18997).unwrap();
    assert!(n.line.contains("10 seconds"), "{n:?}");
    assert_eq!(n.sound.as_deref(), Some("fx/misc/hunters_10.wav"));
    assert_eq!(timed.hud.clock_ms(), 9995);
    advance(&mut timed, 8995);
    assert_eq!(timed.hud.clock_ms(), 1000);
    advance(&mut timed, 1000);
    assert!(!timed.host.cycle);
    advance(&mut timed, 1);
    assert!(timed.host.cycle);
    advance(&mut timed, 8);
    assert!(!timed.host.cycle);
    assert_eq!(timed.hud.clock_ms(), 1799992);
    let handles = |l: &Live| {
        [1, 2].map(|team| {
            l.fields
                .get(GAME, &format!("campThread_{team}"))
                .unwrap()
                .number()
                .unwrap()
        })
    };
    let first = handles(&clock);
    clock.timers(999).unwrap();
    assert_eq!(handles(&clock), first);
    clock.timers(1).unwrap();
    assert!(handles(&clock).into_iter().all(|id| id > first[1]));
    let mut playback = live.clone();
    let clean = playback.replay_panel(2, [0, 0]).unwrap().1.to_vec();
    let scored = playback.replay_panel(2, [218, 821]).unwrap().1.to_vec();
    assert_ne!(clean, scored);
    assert_eq!(playback.hud.value("teamName[2]"), "Diamond Sword");
    assert_eq!(playback.hud.value("teamScore[1]"), "218");
    assert_eq!(playback.hud.value("teamScore[2]"), "821");
    assert_eq!(playback.hud.value("flagLocation[2]"), "");
    assert_ne!(playback.replay_panel(1, [218, 821]).unwrap().1, scored);
    assert_eq!(playback.replay_panel(2, [0, 0]).unwrap().1, clean);
    assert_eq!(live.hud.value("teamName[2]"), "Diamond Sword");
    assert_eq!(live.hud.value("flagLocation[2]"), "<At Base>");
    let (rect, initial) = live.panel(1).unwrap();
    assert_eq!(rect, [8, 6, 245, 37]);
    let initial = initial.to_vec();
    assert_ne!(initial, live.panel(2).unwrap().1);
    let home_icons = live.objectives(1);
    assert!(
        home_icons[0].image > 0 && home_icons[2].image > 0,
        "{home_icons:?}"
    );
    assert_eq!(home_icons[0].color, [0, 255, 0, 255]);
    assert_eq!(home_icons[2].color, [255, 0, 0, 255]);
    assert_eq!(live.objectives(2)[2].color, [0, 255, 0, 255]);
    assert_eq!(home_icons[3].image, 0);
    let own = live.flags[0].position;
    let enemy = live.flags[1].position;
    let notice = live
        .tick(&c, &world, enemy, V::default(), false, 8)
        .unwrap()
        .unwrap();
    assert_eq!(
        live.fields.global_value("$TeamRank[1,0]"),
        Some(&Object(CLIENT))
    );
    assert!(live.fields.get(CLIENT, "matchStartReady").unwrap().truth());
    assert_ne!(live.panel(1).unwrap().1, &initial);
    assert_eq!(live.hud.value("flagLocation[2]"), "Local");
    let away = live.objectives(1);
    assert_eq!(away[2].image, 0);
    assert_ne!(away[3].image, 0);
    assert_eq!(away[3].position, home_icons[2].position);
    assert!(away[3].name.starts_with(b"Diamond Sword"));
    assert_eq!(live.hud.value("teamScore[1]"), "1");
    assert!(notice.line.contains("Diamond Sword"), "{notice:?}");
    let mut cheering = live.clone();
    let mut team = Combat::new(Default::default(), sim.settings().clone());
    assert!(team.range.place_on_team(
        &world,
        &team.settings.damage,
        own + V(4., 0., 8.),
        V(0., 0., -1.),
        0,
        1
    ));
    cheering
        .tick(&team, &world, enemy, V::default(), false, 8)
        .unwrap();
    cheering.timers(600).unwrap();
    cheering
        .tick(&team, &world, own, V::default(), false, 8)
        .unwrap();
    assert!(cheering
        .fields
        .global_value("$EventTagTimeArray[EnemyFlagCaptured]")
        .is_some());
    let mut removed = cheering.clone();
    removed
        .tick(&c, &world, own, V::default(), false, 8)
        .unwrap();
    removed.timers(2300).unwrap();
    assert!(removed.host.chat.audio.is_empty());
    cheering.timers(750).unwrap();
    assert!(cheering.host.chat.audio.is_empty());
    cheering.timers(1500).unwrap();
    let mut far = cheering.clone();
    assert!(far.voice(enemy, V(1., 0., 0.)).is_none());
    let (clip, [gain, pan]) = cheering.voice(own, V(1., 0., 0.)).unwrap();
    assert_eq!(&clip[20..22], &[1, 0]);
    assert!(gain > 0. && pan > 0.);
    assert!(cheering.voice(own, V(1., 0., 0.)).is_none());
    live.toggle_score().unwrap();
    assert!(live.score.open);
    let before = live.score_pixels().unwrap().to_vec();
    assert_eq!(before.len(), 640 * 480 * 4);
    assert_eq!(
        live.fields.global_value("$TeamRank[2,count]"),
        Some(&Num(0.))
    );
    let notice = live
        .tick(&c, &world, own, V::default(), false, 8)
        .unwrap()
        .unwrap();
    assert!(notice.line.contains("captured"), "{notice:?}");
    assert_eq!(notice.sound.as_deref(), Some("fx/misc/flag_capture.wav"));
    assert_eq!(live.hud.value("teamScore[1]"), "101");
    live.timers(2991).unwrap();
    assert_eq!(live.score.updates, 1);
    live.timers(1).unwrap();
    assert_eq!(live.score.updates, 2);
    assert!(live.score_pixels().unwrap() != before.as_slice());
    live.toggle_score().unwrap();
    assert!(!live.score.open);
    assert!(live.score_pixels().is_none());
    live.timers(3000).unwrap();
    assert_eq!(live.score.updates, 2);
    assert_eq!(live.hud.value("flagLocation[2]"), "<At Base>");
    assert_eq!(live.objectives(1)[2].image, home_icons[2].image);
    assert_eq!(live.objectives(1)[3].image, 0);
    assert_eq!(live.fields.global_value("$teamScore[1]"), Some(&Num(101.)));
    live.tick(&c, &world, enemy, V::default(), false, 8)
        .unwrap();
    let mut edge = live.clone();
    let [x, y, w, d] = edge.host.area;
    let outside = V(x + w + 5., y + d * 0.5, enemy.2 + 50.);
    let lost = edge
        .tick(&c, &world, outside, V::default(), false, 0)
        .unwrap()
        .unwrap();
    assert!(lost.line.contains("lost the flag"), "{lost:?}");
    assert!(edge.host.image.is_none());
    assert!(edge.flags[1].velocity.0 < 0.);
    assert_eq!(edge.hud.value("flagLocation[2]"), "<In the Field>");
    let dropped = edge.objectives(1);
    assert_eq!(dropped[2].image, home_icons[2].image);
    assert_ne!(dropped[2].position, dropped[3].position);
    assert_eq!(dropped[3].image, away[3].image);
    edge.tick(&c, &world, outside + V(10., 0., 0.), V::default(), false, 0)
        .unwrap();
    edge.tick(&c, &world, outside, V::default(), false, 0)
        .unwrap();
    assert!(edge.host.image.is_some());
    edge.tick(&c, &world, outside, V::default(), false, 2999)
        .unwrap();
    assert!(edge.host.image.is_some());
    let mut safe = edge.clone();
    safe.tick(&c, &world, enemy, V::default(), false, 1)
        .unwrap();
    assert!(safe.host.image.is_some());
    edge.tick(&c, &world, outside, V::default(), false, 1)
        .unwrap();
    assert!(edge.host.image.is_none());
    let mut practice = live.clone();
    let mut range = Combat::new(Default::default(), sim.settings().clone());
    let damage = range.settings.damage.clone();
    let mut run = clock.clone();
    let mut runner = Combat::new(Default::default(), sim.settings().clone());
    assert!(runner
        .range
        .place(&world, &damage, own + V(4., 0., 8.), V(0., 0., -1.), 0));
    for _ in 0..3 {
        runner.range.cycle_practice(true);
    }
    let tick = |l: &mut Live, c: &Combat| {
        l.tick(c, &world, enemy, V::default(), false, 8).unwrap();
    };
    loot::check(clock.clone(), sim.settings(), own);
    check_mine_task(clock.clone(), sim.settings(), own, true);
    check_mine_task(clock.clone(), sim.settings(), own, false);
    check_taunt(clock.clone(), sim.settings(), own);
    check_duel(clock.clone(), sim.settings(), own);
    let mut life = clock.clone();
    let mut fresh = Combat::new(Default::default(), sim.settings().clone());
    assert!(fresh
        .range
        .place(&world, &damage, own + V(4., 0., 8.), V(0., 0., -1.), 0));
    tick(&mut life, &fresh);
    assert!(life.fields.get(BODY, "selectedWeapon").is_none());
    for _ in 0..3 {
        fresh.range.cycle_practice(true);
    }
    let spawn = |life: &mut Live, c: &mut Combat| {
        tick(life, c);
        life.purchases(c).unwrap();
        assert_eq!(c.range.equipment(0).0, crate::combat::Weapon::Blaster);
        assert_eq!(life.fields.get(BODY, "inv[DiscAmmo]"), Some(&Num(15.)));
        assert_eq!(life.fields.get(BODY, "inv[ChaingunAmmo]"), Some(&Num(100.)));
        assert_eq!(life.fields.get(BODY, "weaponSlotCount"), Some(&Num(4.)));
    };
    spawn(&mut life, &mut fresh);
    let tasks = life.host.ai.defaults[&PEER].clone();
    assert_eq!(tasks.len(), 5);
    assert!(tasks.contains_key("aiengagetask"));
    let mut encounter = life.clone();
    let scene = crate::collision::World::empty();
    let origin = encounter.host.actors[0].state.center;
    let approach = |l: &mut Live, fresh: &mut Combat, distance| {
        l.tick(
            fresh,
            &scene,
            origin + V(0., distance, 0.),
            V::default(),
            false,
            500,
        )
        .unwrap();
        l.purchases(fresh).unwrap();
    };
    let mut alert = life.clone();
    let fight_task = tasks["aiengagetask"];
    fresh.toggle_return_fire();
    approach(&mut alert, &mut fresh, 60.);
    assert_eq!(
        alert.fields.get(fight_task, "taskWeight"),
        alert.fields.global_value("$AIWeightFoundEnemy")
    );
    approach(&mut alert, &mut fresh, 12.);
    assert_eq!(
        alert.fields.get(fight_task, "taskWeight"),
        alert.fields.global_value("$AIWeightReturnFire")
    );
    assert!(
        alert.host.ai.engaging.contains(&PEER),
        "{:?}",
        alert.fields.get(PEER, "objectiveWeight")
    );
    let mut search = alert.clone();
    let mut cover = crate::collision::World::empty();
    let at = origin + V(0., 6., 0.);
    cover.insert(
        at + V(-4., 0., -2.),
        at + V(4., 0., -2.),
        at + V(0., 0., 4.),
    );
    // getDetectPeriod is independent of the practice polling interval.
    for _ in 0..11 {
        search
            .tick(
                &fresh,
                &cover,
                origin + V(0., 12., 0.),
                V::default(),
                false,
                500,
            )
            .unwrap();
        assert!(!search.host.ai.visible.contains(&(PEER, CLIENT)));
        assert_eq!(search.host.ai.targets.get(&PEER), Some(&CLIENT));
    }
    let seen = search.host.center;
    search
        .tick(
            &fresh,
            &cover,
            origin + V(0., 15., 0.),
            V::default(),
            false,
            500,
        )
        .unwrap();
    assert!(!search.host.ai.targets.contains_key(&PEER));
    let (last, radius) = search.goal(0).unwrap();
    assert!(
        (last - seen).length() < 0.01 && radius == 4.,
        "{last:?} {seen:?} {radius}"
    );
    fresh.toggle_return_fire();
    approach(&mut alert, &mut fresh, 85.);
    assert!(!alert.host.ai.engaging.contains(&PEER));
    assert!(alert.goal(0).is_some());
    approach(&mut encounter, &mut fresh, 12.);
    assert_eq!(fresh.range.aim_targets[0], crate::targets::AimTarget::Local);
    assert_eq!(encounter.host.ai.targets.get(&PEER), Some(&CLIENT));
    let Some(Object(task)) = encounter.fields.get(PEER, "objectiveTask") else {
        panic!("no runner task")
    };
    assert_eq!(
        encounter.fields.get(*task, "taskWeight"),
        encounter.fields.get(PEER, "objectiveWeight")
    );
    approach(&mut encounter, &mut fresh, 55.);
    assert_eq!(encounter.host.ai.targets.get(&PEER), Some(&CLIENT));
    approach(&mut encounter, &mut fresh, 85.);
    assert_eq!(fresh.range.aim_targets[0], crate::targets::AimTarget::Hold);
    assert!(!encounter.host.ai.targets.contains_key(&PEER));
    life.fields.put(BODY, "inv[DiscAmmo]", Num(3.));
    tick(&mut life, &fresh);
    assert_eq!(life.fields.get(BODY, "inv[DiscAmmo]"), Some(&Num(3.)));
    for _ in 0..100 {
        fresh.range.bullet(&damage, 0);
    }
    tick(&mut life, &fresh);
    fresh.range.reset();
    spawn(&mut life, &mut fresh);
    assert_eq!(life.host.ai.defaults[&PEER], tasks);
    fresh.range.cycle_practice(true);
    fresh.range.cycle_practice(true);
    fresh.range.cycle_practice(true);
    life.leave_objectives(&mut fresh);
    assert_eq!(fresh.range.aim_targets[0], crate::targets::AimTarget::Local);
    assert_eq!(
        fresh.range.equipment(0),
        (crate::combat::TARGET_WEAPONS[0], None)
    );
    for _ in 0..3 {
        fresh.range.cycle_practice(true);
    }
    spawn(&mut life, &mut fresh);
    assert_eq!(life.host.ai.defaults[&PEER], tasks);
    tick(&mut life, &range);
    assert!(life.host.ai.defaults.is_empty());
    let mut squad = Combat::new(Default::default(), sim.settings().clone());
    for (i, team) in [1, 2].into_iter().enumerate() {
        assert!(squad.range.place_on_team(
            &world,
            &damage,
            own + V(4. + i as f32 * 3., 0., 8.),
            V(0., 0., -1.),
            0,
            team
        ));
    }
    for _ in 0..3 {
        squad.range.cycle_practice(true);
    }
    let mut chat = clock.clone();
    let mut retired = false;
    for _ in 0..160 {
        chat.tick(
            &squad,
            &world,
            (own + enemy) * 0.5,
            V::default(),
            false,
            100,
        )
        .unwrap();
        if !retired
            && chat
                .fields
                .global_value("$AIMsgThreadActive")
                .is_some_and(Val::truth)
        {
            let mut cleared = chat.clone();
            cleared
                .tick(&c, &world, (own + enemy) * 0.5, V::default(), false, 8)
                .unwrap();
            assert!(!cleared
                .fields
                .global_value("$AIMsgThreadActive")
                .unwrap()
                .truth());
            cleared.timers(5000).unwrap();
            assert!(cleared.host.chat.radio.is_empty());
            retired = true;
        }
    }
    assert!(retired);
    for step in 0..132 {
        run.tick(&runner, &world, (own + enemy) * 0.5, V::default(), false, 8)
            .unwrap();
        if step == 0 {
            assert_eq!(run.hud.value("flagLocation[1]"), "<At Base>");
            assert_eq!(run.goal(0), Some((own, 0.25)));
        }
        runner.range.follow_goals(|i| run.goal(i));
        runner.range.tick(&world, 0.008);
    }
    assert_eq!(
        run.hud.value("flagLocation[1]"),
        "Practice 1",
        "{:?} {:?}",
        own,
        runner.range.roster().next().unwrap().center
    );
    assert_eq!(run.goal(0), Some((enemy, 0.25)));
    assert!(range
        .range
        .place(&world, &damage, own + V(0., 0., 8.), V(0., 0., -1.), 0));
    let armour = inv.armour(sim.settings()).unwrap();
    range.range.rigs = Some(Arc::new(armour.each_ref().map(|a| a.aim.clone())));
    let alert = practice
        .tick(&range, &world, enemy, V::default(), false, 8)
        .unwrap()
        .unwrap();
    assert_eq!(alert.sound.as_deref(), Some("fx/misc/flag_taken.wav"));
    assert_eq!(practice.hud.value("flagLocation[1]"), "Practice 1");
    let view = ChaseView::default();
    let mounted = practice.poses(&range.range, None, &view).next().unwrap();
    assert_eq!(mounted[7], 1.);
    assert!(mounted[4..7].iter().any(|x| x.abs() > 0.01));
    let mut cleared = practice.clone();
    tick(&mut cleared, &c);
    assert_eq!(cleared.hud.value("flagLocation[1]"), "<At Base>");
    assert!(cleared
        .fields
        .get(cleared.flags[0].id, "isHome")
        .unwrap()
        .truth());
    assert_eq!(
        practice.fields.global_value("$TeamRank[2,0]"),
        Some(&Object(PEER))
    );
    // Preserve the practice client across two samples of its position.
    let mut raid = clock.clone();
    let middle = (own + enemy) * 0.5;
    raid.tick(&range, &world, middle, V::default(), false, 8)
        .unwrap();
    assert_eq!(raid.hud.value("flagLocation[1]"), "Practice 1");
    let Some(Object(task)) = raid.fields.get(PEER, "objectiveTask") else {
        panic!("no task")
    };
    assert_eq!(
        raid.fields.get(*task, "mode"),
        Some(&Text("FlagCapture".into()))
    );
    let mut at_base = Combat::new(Default::default(), sim.settings().clone());
    assert!(at_base
        .range
        .place(&world, &damage, enemy + V(0., 0., 8.), V(0., 0., -1.), 0));
    let mut contested = practice.clone();
    contested
        .tick(&at_base, &world, middle, V::default(), false, 500)
        .unwrap();
    assert!(contested.host.ai.idle.contains(&PEER));
    assert_eq!(contested.goal(0), None);
    assert_eq!(contested.hud.value("flagLocation[1]"), "Practice 1");
    let old_escort = raid.fields.get(PEER, "escort").unwrap().clone();
    raid.tick(&at_base, &world, middle, V::default(), false, 500)
        .unwrap();
    assert_eq!(raid.hud.value("flagLocation[1]"), "<At Base>");
    let Some(Object(task)) = raid.fields.get(PEER, "objectiveTask") else {
        panic!("no next task")
    };
    assert_eq!(
        raid.fields.get(*task, "mode"),
        Some(&Text("FlagGrab".into()))
    );
    assert_eq!(
        raid.fields.get(*task, "targetObject"),
        Some(&Object(raid.flags[0].id))
    );
    assert!(matches!(old_escort, Object(_)));
    assert_eq!(raid.fields.get(PEER, "flagCaps"), Some(&Num(1.)));
    assert_eq!(raid.hud.value("teamScore[2]"), "101");
    raid.scripts
        .actors
        .score(
            &mut raid.host,
            &mut raid.fields,
            PEER,
            own,
            (
                damage.armour.kinds[crate::combat::Weapon::Chain as usize],
                None,
            ),
        )
        .unwrap();
    assert_eq!(raid.fields.get(CLIENT, "flagDefends"), Some(&Num(1.)));
    practice.toggle_score().unwrap();
    let mut defend = practice.clone();
    let generator = defend
        .host
        .generators
        .iter()
        .find_map(|(id, &pos)| (defend.fields.get(*id, "team") == Some(&Num(1.))).then_some(pos))
        .unwrap();
    defend
        .scripts
        .actors
        .score(
            &mut defend.host,
            &mut defend.fields,
            PEER,
            generator,
            (
                damage.armour.kinds[crate::combat::Weapon::Chain as usize],
                None,
            ),
        )
        .unwrap();
    assert_eq!(defend.fields.get(CLIENT, "genDefends"), Some(&Num(1.)));
    let mut fall = Combat::new(Default::default(), sim.settings().clone());
    fall.damage(10.);
    let mut suicide = live.clone();
    tick(&mut suicide, &fall);
    assert_eq!(suicide.fields.get(CLIENT, "suicides"), Some(&Num(1.)));
    for _ in 0..100 {
        range.range.bullet(&damage, 0);
    }
    assert_eq!(range.range.live_ids().count(), 0);
    tick(&mut practice, &range);
    tick(&mut practice, &range);
    assert_eq!(practice.fields.get(CLIENT, "kills"), Some(&Num(1.)));
    assert_eq!(practice.fields.get(PEER, "deaths"), Some(&Num(1.)));
    assert_eq!(practice.fields.get(CLIENT, "carrierKills"), Some(&Num(1.)));
    assert_eq!(practice.hud.value("flagLocation[1]"), "<In the Field>");
    assert!(practice.flags[0].velocity.length() > 0.);
    range.range.reset();
    tick(&mut practice, &range);
    range.armour_hit(
        crate::combat::Hit {
            slot: crate::combat::Weapon::Chain as usize,
            owner: Some(0),
            amount: 10.,
            point: enemy,
            momentum: V::default(),
        },
        None,
    );
    assert!(range.status.health <= 0.);
    assert!(range.death_score().is_some());
    tick(&mut practice, &range);
    tick(&mut practice, &range);
    assert_eq!(practice.fields.get(PEER, "carrierKills"), Some(&Num(1.)));
    assert_eq!(practice.fields.get(CLIENT, "deaths"), Some(&Num(1.)));
    assert!(practice.host.image.is_none());
    range.clear_targets();
    tick(&mut practice, &range);
    assert_eq!(
        practice.fields.global_value("$TeamRank[2,count]"),
        Some(&Num(0.))
    );
    let mut allies = Combat::new(Default::default(), sim.settings().clone());
    assert!(allies
        .range
        .place_on_team(&world, &damage, own + V(0., 0., 8.), V(0., 0., -1.), 0, 1));
    let mut team = clock.clone();
    tick(&mut team, &allies);
    assert_eq!(
        team.fields.global_value("$TeamRank[1,count]"),
        Some(&Num(2.))
    );
    team.scripts
        .actors
        .score(
            &mut team.host,
            &mut team.fields,
            PEER,
            own,
            (
                damage.armour.kinds[crate::combat::Weapon::Chain as usize],
                None,
            ),
        )
        .unwrap();
    assert_eq!(team.fields.get(CLIENT, "teamKills"), Some(&Num(1.)));
    assert_eq!(
        team.fields.global_value("$TeamRank[1,0]"),
        Some(&Object(PEER))
    );
    let mut pass = live.clone();
    pass.throw(enemy, V(0., 2., 0.), V(0., 1., 0.), c.player_size())
        .unwrap();
    assert!((pass.flags[1].velocity.1 - 22. * 40. / 55.).abs() < 0.001);
    pass.tick(&c, &world, enemy, V::default(), false, 8)
        .unwrap();
    assert!(pass.host.image.is_none());
    pass.tick(&c, &world, own, V::default(), false, 8).unwrap();
    pass.tick(&c, &world, enemy, V::default(), false, 8)
        .unwrap();
    assert!(pass.host.image.is_some());
    pass.timers(45000).unwrap();
    assert!(pass.host.image.is_some());
    assert!(!pass
        .fields
        .global_value("$dontScoreTimer[1]")
        .unwrap()
        .truth());
    pass.fields.put(ROOT, "CTF_scoreLimit", Num(2.));
    pass.tick(&c, &world, own, V::default(), false, 8).unwrap();
    assert!(pass.host.cycle);
    assert_eq!(pass.fields.global_value("$teamScore[1]"), Some(&Num(0.)));
    c.status.health = 0.;
    let midfield = (own + enemy) * 0.5;
    live.tick(&c, &world, midfield, V::default(), false, 8)
        .unwrap();
    assert_eq!(live.hud.value("flagLocation[2]"), "<In the Field>");
    assert!(live.host.image.is_none());
    assert!(live.flags[1].velocity.length() > 0.);
    let saved_water = c.water;
    c.water = crate::combat::Water::from_environment(crate::Environment {
        water: [midfield.0 - 25., midfield.1 - 25., midfield.2 + 10., 1.],
        extent: [50., 50., 0., 0.],
        ..Default::default()
    });
    for kind in [crate::LiquidType::OceanWater, crate::LiquidType::Lava] {
        c.water.kind = kind;
        let mut submerged = live.clone();
        submerged
            .tick(&c, &world, own, V::default(), false, 0)
            .unwrap();
        assert!(submerged.flags[1].wet);
        submerged.timers(2999).unwrap();
        let home = |l: &Live| l.fields.get(l.flags[1].id, "isHome").unwrap().truth();
        assert!(!home(&submerged));
        submerged.timers(1).unwrap();
        assert_eq!(home(&submerged), kind == crate::LiquidType::Lava);
    }
    c.water = saved_water;
    let mut defender = live.clone();
    defender.host.team = 2;
    defender.fields.put(CLIENT, "team", Num(2.));
    c.status.health = 1.;
    defender
        .tick(&c, &world, midfield, V::default(), false, 8)
        .unwrap();
    assert!(defender
        .fields
        .get(defender.flags[1].id, "isHome")
        .unwrap()
        .truth());
    assert!(
        defender
            .fields
            .get(CLIENT, "returnPts")
            .unwrap()
            .number()
            .unwrap()
            > 0.
    );
    c.status.health = 0.;
    live.tick(&c, &world, own, V::default(), false, 45000)
        .unwrap();
    assert_eq!(live.flags[1].position, enemy);
    assert_eq!(live.hud.value("flagLocation[2]"), "<At Base>");
}
#[test]
#[ignore = "requires local installer"]
fn ctf_buy() {
    let (inv, settings) = crate::Inventory::load_game(Path::new(crate::INSTALLER)).unwrap();
    let t = inv.terrain("beggarsrun").unwrap();
    let mut mesh = inv.interiors(&t.instances).unwrap();
    inv.append_shapes(&mut mesh, &t.fixtures).unwrap();
    let world = crate::collision::World::new(&t, &mesh, &settings.ground);
    let config = settings.station.as_ref().unwrap();
    let mut stations = crate::station::Stations::new(&t, &mesh, Some(config));
    let mut c = Combat::new(Default::default(), settings.clone());
    stations.sync_power(&c).unwrap();
    let mut live = t.ctf.unwrap();
    live.host.sync_stations(&stations, config);
    assert!(live.host.stations.values().any(|s| s.powered));
    let home = live.flags[0].position;
    assert!(c.range.place_on_team(
        &world,
        &settings.damage,
        home + V(4., 0., 6.),
        V(0., 0., -1.),
        0,
        1
    ));
    for _ in 0..3 {
        c.range.cycle_practice(true);
    }
    for _ in 0..4 {
        live.tick(&c, &world, V::default(), V::default(), false, 500)
            .unwrap();
    }
    let (pos, _) = live.goal(0).expect("no station goal");
    assert!(
        live.host
            .stations
            .values()
            .any(|s| (s.trigger - pos).length() < 0.001),
        "{pos:?}"
    );
    let mut busy = live.clone();
    for _ in 0..2 {
        busy.tick(
            &c,
            &world,
            pos - V(0., 0., c.player_size().2 * 0.5),
            V::default(),
            false,
            500,
        )
        .unwrap();
    }
    assert!(busy.fields.get(BODY, "inv[energypack]").is_none());
    assert!(busy.goal(0).is_some_and(|(p, _)| (p - pos).length() >= 5.));
    busy.tick(&c, &world, V::default(), V::default(), false, 500)
        .unwrap();
    busy.tick(&c, &world, V::default(), V::default(), false, 500)
        .unwrap();
    assert_eq!(busy.goal(0), live.goal(0));
    // BeggarsRun has no generators. Simulate all stations losing power separately.
    let mut lost = live.clone();
    stations.outage = u8::MAX;
    stations.sync_power(&c).unwrap();
    lost.host.sync_stations(&stations, config);
    assert!(lost.host.stations.values().any(|s| s.powered));
    for s in lost.host.stations.values_mut() {
        s.powered = false;
    }
    lost.tick(&c, &world, V::default(), V::default(), false, 500)
        .unwrap();
    assert!(lost.fields.get(BODY, "inv[energypack]").is_none());
    let mut walk = live.clone();
    for _ in 0..6000 {
        let goal = walk.steer(0, &world, &settings.damage);
        c.range.follow_goals(|_| goal);
        c.range.tick(&world, 0.008);
        walk.tick(&c, &world, V::default(), V::default(), false, 8)
            .unwrap();
        if walk.fields.get(BODY, "inv[energypack]").is_some() {
            break;
        }
    }
    assert_eq!(
        walk.fields.get(BODY, "inv[energypack]").cloned(),
        Some(Num(1.)),
        "from {home:?}, now {:?}, to {pos:?}, goal {:?}, steer {:?}",
        c.range.roster().next().unwrap().center,
        walk.goal(0),
        walk.steer(0, &world, &settings.damage)
    );
    assert_eq!(walk.goal(0), Some((walk.flags[1].position, 0.25)));
    assert_eq!(c.range.render(None).packs[0], 0);
    assert!(
        walk.fields.get(BODY, "selectedWeapon") == Some(&Text("chaingun".into())),
        "{:?} {:?}",
        walk.fields.get(BODY, "selectedWeapon"),
        walk.fields.get(BODY, "weaponSlotCount")
    );
    let before = c.range.power(0).0.rate;
    walk.purchases(&mut c).unwrap();
    assert_eq!(
        c.range.render(None).packs[0],
        crate::settings::Pack::Energy as u32 + 1
    );
    let (weapon, rounds) = c.range.equipment(0);
    assert_eq!(weapon, crate::combat::Weapon::Chain);
    assert!(rounds.is_some_and(|n| n > 0));
    assert_eq!(
        c.range.render(None).weapons[0],
        weapon.model_slot() as u32 + 1
    );
    let after = c.range.power(0).0.rate;
    assert!(after > before);
    walk.purchases(&mut c).unwrap();
    assert_eq!(c.range.power(0).0.rate, after);
    check_engagement(walk.clone(), &settings);
    for _ in 0..64000 {
        let goal = walk.steer(0, &world, &settings.damage);
        c.range.follow_goals(|_| goal);
        c.range.tick(&world, 0.008);
        walk.tick(&c, &world, V::default(), V::default(), false, 8)
            .unwrap();
        if walk.captured(1) {
            break;
        }
    }
    assert!(
        walk.captured(1),
        "{:?} {:?}",
        c.range.roster().next().unwrap().center,
        walk.goal(0)
    );
    let t = inv.terrain("katabatic").unwrap();
    let mut stations = crate::station::Stations::new(&t, &crate::Mesh::default(), Some(config));
    let mut powered = t.ctf.unwrap();
    stations.sync_power(&c).unwrap();
    powered.update_stations(&stations, &c);
    let online = powered.host.stations.values().filter(|s| s.powered).count();
    assert!(online > 0);
    stations.outage = u8::MAX;
    stations.sync_power(&c).unwrap();
    powered.update_stations(&stations, &c);
    assert!(powered.host.stations.values().filter(|s| s.powered).count() < online);
}

#[test]
#[ignore = "requires local installer"]
fn ctf_defend() {
    let (inv, settings) = crate::Inventory::load_game(Path::new(crate::INSTALLER)).unwrap();
    let t = inv.terrain("beggarsrun").unwrap();
    let mut mesh = inv.interiors(&t.instances).unwrap();
    inv.append_shapes(&mut mesh, &t.fixtures).unwrap();
    let world = crate::collision::World::new(&t, &mesh, &settings.ground);
    let config = settings.station.as_ref().unwrap();
    let mut stations = crate::station::Stations::new(&t, &mesh, Some(config));
    let mut c = Combat::new(Default::default(), settings.clone());
    stations.sync_power(&c).unwrap();
    let mut live = t.ctf.unwrap();
    live.host.sync_stations(&stations, config);
    assert!(live.host.stations.values().any(|s| s.powered));
    let across = V(12., 0., 0.);
    for (motion, covered) in [(V::default(), false), (across, false), (across, true)] {
        let mut plasma = live.clone();
        plasma.update_power(&stations);
        let (&id, t) = plasma
            .host
            .turrets
            .iter()
            .find(|(_, t)| t.team == 2 && t.barrel.eq_ignore_ascii_case("PlasmaBarrelLarge"))
            .unwrap();
        assert!(t.powered);
        let start_at = t.muzzle + V(0., 20., 3.) - motion;
        // Cover appears between the sensor poll and the gun's trigger check.
        let mut path = crate::collision::World::empty();
        if covered {
            path.insert(
                t.muzzle + V(-40., 10., -20.),
                t.muzzle + V(40., 10., -20.),
                t.muzzle + V(0., 10., 30.),
            );
        }
        let scene = crate::collision::World::empty();
        let mut victim = Combat::new(Default::default(), settings.clone());
        let start = victim.status.health;
        let mut velocity = V::default();
        let mut heard = vec![];
        let mut reports = 0;
        for step in 0..240 {
            let at = start_at + motion * (step as f32 * 0.008);
            let eye = at + V(0., 0., victim.eye_height());
            plasma.tick(&victim, &scene, at, motion, false, 8).unwrap();
            plasma.fire_turrets(&mut victim, &path, 0.008).unwrap();
            victim.tick(0.008, &scene, eye, &mut velocity, V(0., 1., 0.));
            for v in victim
                .vehicle_audio(eye, V(1., 0., 0.))
                .0
                .into_iter()
                .filter(|v| *v != 0)
            {
                heard.push(&settings.sounds[v as usize - 1].path);
            }
            reports += victim
                .turret_hits
                .iter()
                .filter(|(source, peer, _)| *source == id && peer.is_none())
                .count();
        }
        if covered {
            assert_eq!(plasma.host.turrets[&id].target, Some(PLAYER));
            assert!(!heard.iter().any(|p| p.ends_with("turret_plasma_fire.wav")));
            assert_eq!(reports, 0);
            assert_eq!(victim.status.health, start);
            continue;
        }
        assert!(
            heard.iter().any(|p| p.ends_with("turret_plasma_fire.wav")),
            "{heard:?} {:?}",
            plasma.host.turrets[&id].target
        );
        assert!(heard
            .iter()
            .any(|p| p.ends_with("turret_plasma_explode.wav")));
        assert_eq!(reports, 1);
        assert!(victim.status.health < start && velocity.length() > 0. && !victim.callback_error);
    }
    let home = live.flags[0].position;
    assert!(c.range.place_on_team(
        &world,
        &settings.damage,
        home + V(4., 0., 6.),
        V(0., 0., -1.),
        0,
        1
    ));
    for _ in 0..4 {
        c.range.cycle_practice(true);
    }
    for _ in 0..13000 {
        let goal = live.steer(0, &world, &settings.damage);
        c.range.follow_goals(|_| goal);
        c.range.tick(&world, 0.008);
        live.tick(&c, &world, V::default(), V::default(), false, 8)
            .unwrap();
        live.purchases(&mut c).unwrap();
        if live.host.ai.idle.contains(&PEER) {
            break;
        }
    }
    assert!(live.host.ai.idle.contains(&PEER), "{:?}", live.goal(0));
    assert!(live.goal(0).is_none());
    assert_eq!(
        inventory::pack(&live.fields, BODY),
        Some(crate::settings::Pack::Energy)
    );
    let Some(Object(task)) = live.fields.get(PEER, "objectiveTask") else {
        panic!("missing guard")
    };
    let location =
        crate::script::runtime::position_operand(live.fields.get(*task, "location").unwrap())
            .unwrap();
    assert!((c.range.roster().next().unwrap().center - location).length() < 10.);
    for _ in 0..26 {
        live.tick(&c, &world, V::default(), V::default(), false, 500)
            .unwrap();
    }
    // Let the local client approach the equipped guard from the opposing team.
    live.host.team = 2;
    live.fields.put(CLIENT, "team", Num(2.));
    let mut scene = crate::collision::World::empty();
    let eye = live.host.actors[0].state.center;
    let intruder = eye + V(0., 12., -1.);
    let advance = |l: &mut Live, scene: &crate::collision::World| {
        l.tick(&c, scene, intruder, V::default(), false, 500)
            .unwrap();
    };
    advance(&mut live, &scene);
    assert_eq!(live.host.ai.targets.get(&PEER), Some(&CLIENT));
    assert!(live.host.ai.engaging.contains(&PEER));
    let at = eye + V(0., 6., 0.);
    scene.insert(
        at + V(-4., 0., -2.),
        at + V(4., 0., -2.),
        at + V(0., 0., 4.),
    );
    advance(&mut live, &scene);
    assert!(!live.host.ai.visible.contains(&(PEER, CLIENT)));
    for _ in 0..54 {
        advance(&mut live, &scene);
    }
    assert!(!live.host.ai.targets.contains_key(&PEER));
    assert!(live.host.ai.idle.contains(&PEER));
    for map in [
        "katabatic",
        "riverdance",
        "sanctuary",
        "minotaur",
        "dusttodust",
        "tombstone",
    ] {
        let t = inv.terrain(map).unwrap();
        let mut mesh = inv.interiors(&t.instances).unwrap();
        inv.append_shapes(&mut mesh, &t.fixtures).unwrap();
        let world = crate::collision::World::new(&t, &mesh, &settings.ground);
        let mut stations = crate::station::Stations::new(&t, &mesh, Some(config));
        let mut c = Combat::new(Default::default(), settings.clone());
        let mut guard = t.ctf.unwrap();
        stations.sync_power(&c).unwrap();
        let flag = guard.flags[1].position;
        // The flag may be inside an enclosed room. Scan the surrounding
        // ground for a legal practice placement with full standing clearance.
        assert!(
            [5., 12., 40.]
                .into_iter()
                .any(|z| (-5..=5).any(|x| (-5..=5).any(|y| c.range.place_on_team(
                    &world,
                    &settings.damage,
                    flag + V(x as f32 * 3., y as f32 * 3., z),
                    V(0., 0., -1.),
                    0,
                    2
                )))),
            "{map}"
        );
        for _ in 0..4 {
            c.range.cycle_practice(true);
        }
        if map == "katabatic" {
            let mut motion = guard.clone();
            motion.update_power(&stations);
            let (&id, t) = motion
                .host
                .turrets
                .iter()
                .find(|(_, t)| t.team == 2 && t.barrel.eq_ignore_ascii_case("SentryTurretBarrel"))
                .unwrap();
            assert!(t.powered);
            let at = t.muzzle + V(0., 10., -2.);
            let scene = crate::collision::World::empty();
            for (speed, expected) in [(0., None), (3., Some(PLAYER)), (0., None)] {
                motion
                    .tick(&c, &scene, at, V(speed, 0., 0.), false, 200)
                    .unwrap();
                assert_eq!(motion.host.turrets[&id].target, expected);
            }
            let mut victim = Combat::new(Default::default(), settings.clone());
            // Katabatic mounts this sentry upside down. It detects the low
            // target, but thetaMin prevents the muzzle reaching that far down.
            let mut low = motion.clone();
            for _ in 0..120 {
                low.tick(&victim, &scene, at, V(3., 0., 0.), false, 8)
                    .unwrap();
                low.fire_turrets(&mut victim, &scene, 0.008).unwrap();
            }
            assert_eq!(low.host.turrets[&id].target, Some(PLAYER));
            assert_eq!(victim.vehicle_audio(at, V(1., 0., 0.)).0, [0; 4]);
            let at = at + V(0., 0., 4.);
            let start = victim.status.health;
            let eye = at + V(0., 0., victim.eye_height());
            let mut flight = false;
            let mut hits = 0;
            let mut reports = 0;
            let mut fired = Vec::new();
            for tick in 0..160 {
                let speed = V(3., 0., 0.);
                motion.tick(&victim, &scene, at, speed, false, 8).unwrap();
                motion.fire_turrets(&mut victim, &scene, 0.008).unwrap();
                victim.tick(0.008, &scene, eye, &mut V::default(), V(0., 1., 0.));
                for &(source, peer, kind) in &victim.turret_hits {
                    assert_eq!((source, peer), (id, None));
                    assert_eq!(
                        kind,
                        settings.damage.armour.kinds[crate::settings::shield::SENTRY]
                    );
                    reports += 1;
                }
                let (voices, _) = victim.vehicle_audio(eye, V(1., 0., 0.));
                for voice in voices.into_iter().filter(|v| *v != 0) {
                    let path = &victim.settings.sounds[voice as usize - 1].path;
                    if path.ends_with("sentry_fire.wav") {
                        fired.push(tick);
                    }
                    if path.ends_with("sentry_impact.wav") {
                        hits += 1;
                    }
                }
                if victim.bolt_segment(0)[3] > 0. {
                    assert_eq!(victim.bolt_segment(0)[7], 7.);
                    flight |= victim.bolt_audio(eye, V(1., 0., 0.)).1[0] > 0.;
                }
            }
            assert_eq!(fired.len(), 2, "{fired:?} {hits}");
            assert!(flight);
            assert_eq!(hits, 2);
            assert!((66..=67).contains(&(fired[1] - fired[0])));
            assert!(victim.status.health < start && !victim.callback_error);
            assert_eq!(reports, 2);
            assert!(victim.turret_hits.is_empty());
            // The stock callback only assigns the retaliation task for deployed turrets.
            assert!(motion.fields.get(CLIENT, "lastDamageTurret").is_none());
            let mut report = guard.clone();
            report.tick(&c, &scene, at, V::default(), false, 8).unwrap();
            let script = &report.scripts.actors.damaged;
            let args = [
                Object(GAME),
                Object(PEER),
                Num(0.),
                Num(victim.settings.damage.armour.kinds[crate::settings::shield::SENTRY]),
                Object(id),
            ];
            script
                .run(&mut report.host, &mut report.fields, &args)
                .unwrap();
            assert!(!matches!(
                report.fields.get(PEER, "lastDamageTurret"),
                Some(Object(_))
            ));
            let task = report.host.ai.defaults[&PEER]["aiengageturrettask"];
            // Only change the fixture's reported type. The mission is left intact.
            report.host.turrets.get_mut(&id).unwrap().block = "TurretDeployedFloorIndoor".into();
            script
                .run(&mut report.host, &mut report.fields, &args)
                .unwrap();
            assert_eq!(
                report.fields.get(PEER, "lastDamageTurret"),
                Some(&Object(id))
            );
            assert_eq!(
                report.fields.get(PEER, "lastDamageTurretTime"),
                Some(&Num(report.host.timers.now_ms() as f32))
            );
            report.scripts.actors.selection.check_retaliation(
                &mut report.host,
                &mut report.fields,
                task,
                id,
            );
            let mut patrol = guard.clone();
            let mut squad = Combat::new(Default::default(), settings.clone());
            for i in 0..2 {
                let position = patrol
                    .host
                    .generators
                    .iter()
                    .filter(|(id, _)| patrol.fields.get(**id, "team") == Some(&Num(2.)))
                    .nth(i)
                    .unwrap()
                    .1;
                assert!((-4..=4).any(|x| (-4..=4).any(|y| squad.range.place_on_team(
                    &world,
                    &settings.damage,
                    *position + V(x as f32 * 2., y as f32 * 2., 6.),
                    V(0., 0., -1.),
                    0,
                    2
                ))));
            }
            for _ in 0..4 {
                squad.range.cycle_practice(true);
            }
            let advance = |p: &mut Live, c: &Combat| {
                for _ in 0..6 {
                    p.tick(c, &world, V::default(), V::default(), false, 500)
                        .unwrap();
                }
            };
            advance(&mut patrol, &squad);
            let targets = |p: &Live| {
                (0..2)
                    .filter_map(|i| {
                        let Object(task) = p.fields.get(PEER + i, "objectiveTask")? else {
                            return None;
                        };
                        let Object(obj) = p.fields.get(*task, "targetObject")? else {
                            return None;
                        };
                        Some(*obj)
                    })
                    .collect::<Vec<_>>()
            };
            let before = targets(&patrol);
            let id = *before
                .iter()
                .find(|id| patrol.host.generators.contains_key(id))
                .unwrap_or_else(|| panic!("no generator in {before:?}"));
            let bit = patrol.host.generator_states[&id].0;
            let pos = patrol.host.generators[&id];
            squad
                .generators
                .hit(&settings, bit, pos, crate::combat::Weapon::Disc, 100.);
            assert_eq!(squad.generators.destroyed, bit);
            advance(&mut patrol, &squad);
            let after = targets(&patrol);
            assert!(!after.contains(&id), "{before:?} -> {after:?}");
            assert_eq!(after.len(), 2);
            let config = settings.generator.as_ref().unwrap();
            squad
                .generators
                .repair(config, bit, pos, config.maximum)
                .unwrap();
            advance(&mut patrol, &squad);
            assert_eq!(
                patrol.host.call(Some(id), "getdamagestate", &[]).unwrap(),
                Text("Enabled".into())
            );
        }
        guard.update_stations(&stations, &c);
        for _ in 0..24 {
            guard
                .tick(&c, &world, V::default(), V::default(), false, 500)
                .unwrap_or_else(|e| panic!("{map} {e}"));
        }
        assert!(
            guard
                .fields
                .get(PEER, "objectiveTask")
                .is_some_and(Val::truth),
            "{map}"
        );
        if map == "katabatic" {
            let h = &mut guard.host;
            h.center = h.actors[0].state.center + V(0., 10., 0.);
            let mut scene = crate::collision::World::empty();
            let selection = &guard.scripts.actors.selection;
            selection.sight(h, &scene, 500, false);
            assert!(h.ai.visible.contains(&(PEER, CLIENT)));
            let at = h.center - V(0., 5., 0.);
            scene.insert(
                at + V(-3., 0., -2.),
                at + V(3., 0., -2.),
                at + V(0., 0., 3.),
            );
            selection.sight(h, &scene, 500, false);
            assert!(!h.ai.visible.contains(&(PEER, CLIENT)));
            assert!(h.ai.seen.contains_key(&(PEER, CLIENT)));
            selection
                .roles(h, &mut guard.fields, crate::targets::Objectives::Flags)
                .unwrap();
            assert!(h.ai.seen.is_empty());
        }
    }
}

#[cfg(test)]
fn check_mine_task(mut live: Live, settings: &crate::settings::Settings, home: V, near_flag: bool) {
    let mut scene = crate::collision::World::empty();
    scene.insert(
        home + V(-120., -100., 0.),
        home + V(120., -100., 0.),
        home + V(0., 160., 0.),
    );
    let at = home + V(if near_flag { 12. } else { -50. }, 0., 0.);
    let player = home + V(110., 0., 0.);
    let mut c = Combat::new(Default::default(), settings.clone());
    c.queued_loadout = 1;
    c.resupply();
    let advance = |c: &mut Combat| {
        c.tick(
            0.008,
            &scene,
            player + V(0., 0., 1.5),
            &mut V::default(),
            V(0., 1., 0.),
        )
    };
    c.deploy_test_mine(at, advance);
    let (serial, center) = c.deployed_mines().next().unwrap();
    assert!(c.range.place(
        &scene,
        &settings.damage,
        center + V(-11., 0., 8.),
        V(0., 0., -1.),
        0
    ));
    for _ in 0..3 {
        c.range.cycle_practice(true);
    }
    c.toggle_return_fire();
    let step = |l: &mut Live, c: &mut Combat| {
        l.tick(c, &scene, player, V::default(), false, 500).unwrap();
        l.purchases(c).unwrap();
    };
    step(&mut live, &mut c);
    let task = live.host.ai.defaults[&PEER]["aidetectminetask"];
    assert_eq!(live.fields.get(task, "taskWeight"), Some(&Num(0.)));
    c.range.follow_goals(|_| Some((center, 0.25)));
    for _ in 0..35 {
        c.range.tick(&scene, 0.008);
    }
    step(&mut live, &mut c);
    assert_eq!(
        live.fields.get(task, "taskWeight"),
        live.fields.global_value("$AIWeightDetectMine")
    );
    if near_flag {
        assert!(
            live.fields
                .get(PEER, "objectiveWeight")
                .unwrap()
                .number()
                .unwrap()
                > live
                    .fields
                    .get(task, "taskWeight")
                    .unwrap()
                    .number()
                    .unwrap()
        );
        assert!(live.goal(0).is_some());
        assert!(live.host.ai.objects.is_empty());
        return;
    }
    step(&mut live, &mut c);
    assert_eq!(
        c.range.aim_targets[0],
        crate::targets::AimTarget::Mine(serial)
    );
    assert_eq!(c.range.equipment(0).0, crate::combat::Weapon::Disc);
    let rounds = c.range.equipment(0).1.unwrap();
    for _ in 0..360 {
        c.range.follow_goals(|i| live.goal(i));
        advance(&mut c);
        live.tick(&c, &scene, player, V::default(), false, 8)
            .unwrap();
        live.purchases(&mut c).unwrap();
        if c.deployed_mines().next().is_none() {
            break;
        }
    }
    assert!(c.deployed_mines().next().is_none());
    assert!(c.runner_ammo(0).is_some_and(|n| n < rounds));
    assert!(c.range.roster().next().unwrap().death.is_none());
    step(&mut live, &mut c);
    assert_eq!(live.fields.get(task, "taskWeight"), Some(&Num(0.)));
    assert!(live.host.ai.objects.is_empty());
}

#[cfg(test)]
fn check_taunt(mut live: Live, settings: &crate::settings::Settings, home: V) {
    let mut scene = crate::collision::World::empty();
    scene.insert(
        home + V(-120., -100., 0.),
        home + V(120., -100., 0.),
        home + V(0., 160., 0.),
    );
    let mut c = Combat::new(Default::default(), settings.clone());
    let at = home + V(12., 0., 0.);
    for team in [1, 2] {
        assert!(c.range.place_on_team(
            &scene,
            &settings.damage,
            at + V(0., (team - 1) as f32 * 1.8, 8.),
            V(0., 0., -1.),
            0,
            team
        ));
    }
    for _ in 0..3 {
        c.range.cycle_practice(true);
    }
    c.toggle_return_fire();
    let step = |l: &mut Live, c: &mut Combat| {
        l.tick(c, &scene, home + V(110., 0., 0.), V::default(), false, 500)
            .unwrap();
        l.purchases(c).unwrap();
    };
    step(&mut live, &mut c);
    let point = c.range.roster().nth(1).unwrap().center;
    for _ in 0..100 {
        c.range.hit(
            &settings.damage,
            1,
            crate::combat::Hit {
                slot: crate::combat::Weapon::Chain as usize,
                owner: Some(0),
                amount: settings.damage.bullet,
                point,
                momentum: V::default(),
            },
            500,
        );
    }
    let task = live.host.ai.defaults[&PEER]["aitauntcorpsetask"];
    let mut threatened = live.clone();
    threatened.host.team = 2;
    threatened.fields.put(CLIENT, "team", Num(2.));
    threatened
        .tick(&c, &scene, at + V(10., 0., 0.), V::default(), false, 500)
        .unwrap();
    assert_eq!(threatened.fields.get(task, "taskWeight"), Some(&Num(0.)));
    assert_eq!(threatened.host.ai.targets.get(&PEER), Some(&CLIENT));
    step(&mut live, &mut c);
    assert_eq!(
        live.fields.get(task, "taskWeight"),
        live.fields.global_value("$AIWeightTauntVictim")
    );
    assert!(live.fields.get(task, "tauntTime").is_some_and(Val::truth));
    live.host.chat.audio.clear();
    live.timers(999).unwrap();
    assert!(live.host.chat.audio.is_empty());
    live.timers(1).unwrap();
    assert!(live.voice(at, V(1., 0., 0.)).is_some());
    for _ in 0..12 {
        step(&mut live, &mut c);
    }
    assert_eq!(live.fields.get(task, "taskWeight"), Some(&Num(0.)));
    c.range.reset();
    step(&mut live, &mut c);
    assert!(live.host.ai.victims.is_empty());
}

#[cfg(test)]
fn check_duel(mut live: Live, settings: &crate::settings::Settings, home: V) {
    use crate::targets::AimTarget;
    let mut scene = crate::collision::World::empty();
    scene.insert(
        home + V(-120., -100., 0.),
        home + V(120., -100., 0.),
        home + V(0., 160., 0.),
    );
    let mut c = Combat::new(Default::default(), settings.clone());
    for team in [1, 2] {
        assert!(c.range.place_on_team(
            &scene,
            &settings.damage,
            home + V(0., if team == 1 { -10. } else { 10. }, 8.),
            V(0., 0., -1.),
            0,
            team
        ));
    }
    for _ in 0..3 {
        c.range.cycle_practice(true);
    }
    c.toggle_return_fire();
    let player = home + V(45., 0., 0.);
    let health = c.status.health;
    for step in 0..350 {
        live.tick(&c, &scene, player, V::default(), false, 8)
            .unwrap();
        live.purchases(&mut c).unwrap();
        if step == 0 {
            assert_eq!(
                &c.range.aim_targets[..2],
                &[AimTarget::Peer(1), AimTarget::Peer(0)]
            );
            // Keep their selected targets fixed while the local player blocks both muzzles.
            for _ in 0..180 {
                c.tick(
                    0.008,
                    &scene,
                    home + V(0., 0., 1.5),
                    &mut V::default(),
                    V(0., 1., 0.),
                );
            }
            assert_eq!(c.status.health, health);
            for i in 0..2 {
                assert_eq!(c.range.damage_fraction(i), 0.);
            }
        }
        c.tick(
            0.008,
            &scene,
            player + V(0., 0., 1.5),
            &mut V::default(),
            V(0., 1., 0.),
        );
        if step >= 75 && c.range.damage_fraction(0) > 0. && c.range.damage_fraction(1) > 0. {
            break;
        }
    }
    assert_eq!(c.status.health, health);
    for i in 0..2 {
        assert!(c.range.damage_fraction(i) > 0., "actor {i} took no damage");
    }
}

#[cfg(test)]
fn check_engagement(mut live: Live, settings: &crate::settings::Settings) {
    use crate::combat::Weapon;
    let mut world = crate::collision::World::empty();
    world.insert(V(-120., -20., 0.), V(120., -20., 0.), V(0., 160., 0.));
    let mut c = Combat::new(Default::default(), settings.clone());
    assert!(c
        .range
        .place(&world, &settings.damage, V(0., 20., 8.), V(0., 0., -1.), 0));
    live.host.actors[0].state = c.range.roster().next().unwrap();
    live.host.actors[0].purchased = true;
    // Isolate weapon choice with the local enemy already selected.
    live.host.ai.targets.insert(PEER, CLIENT);
    live.purchases(&mut c).unwrap();
    let rate = c.range.power(0).0.rate;
    let choose = |live: &mut Live, c: &mut Combat, velocity: V| {
        live.host.velocity = velocity;
        live.host.center = V(0., 0., 0.5);
        live.scripts
            .actors
            .selection
            .engagement
            .observe(&mut live.host, &mut live.fields, c)
            .unwrap();
        live.scripts
            .actors
            .selection
            .engagement
            .update(&mut live.host, &mut live.fields, c, 500)
            .unwrap();
        live.purchases(c).unwrap();
        c.range.equipment(0)
    };
    let (gun, rounds) = choose(&mut live, &mut c, V::default());
    assert_eq!(gun, Weapon::Chain);
    c.toggle_return_fire();
    assert_eq!(choose(&mut live, &mut c, V::default()).0, Weapon::Disc);
    let fast = V(20., 0., 0.);
    assert_eq!(choose(&mut live, &mut c, fast).0, Weapon::Chain);
    for _ in 0..200 {
        c.tick(
            0.008,
            &world,
            V(0., 0., 1.5),
            &mut V::default(),
            V(0., 1., 0.),
        );
        if c.runner_ammo(0).is_some_and(|n| n < rounds.unwrap()) {
            break;
        }
    }
    let left = rounds.unwrap() - 1;
    assert_eq!(c.runner_ammo(0), Some(left));
    assert_eq!(choose(&mut live, &mut c, V::default()).0, Weapon::Disc);
    assert_eq!(choose(&mut live, &mut c, fast), (Weapon::Chain, Some(left)));
    assert_eq!(c.range.power(0).0.rate, rate);
}

#[test]
#[ignore = "requires local installer"]
fn ctf_repair_walk() {
    let (inv, settings) = crate::Inventory::load_game(Path::new(crate::INSTALLER)).unwrap();
    let t = inv.terrain("katabatic").unwrap();
    let mut mesh = inv.interiors(&t.instances).unwrap();
    inv.append_shapes(&mut mesh, &t.fixtures).unwrap();
    inv.append_generators(&mut mesh, &t, &settings).unwrap();
    inv.append_stations(&mut mesh, &t, &settings).unwrap();
    let mut blocked = crate::collision::World::new(&t, &mesh, &settings.ground);
    let mut world = crate::collision::World::new(&t, &mesh, &settings.ground);
    let config = settings.station.as_ref().unwrap();
    let mut stations = crate::station::Stations::new(&t, &mesh, Some(config));
    let mut c = Combat::new(Default::default(), settings.clone());
    let mut live = t.ctf.unwrap();
    live.assign_generator_teams(&mut c);
    live.install_turrets(&mut c);
    live.install_stations(&mut c, &mut world, &t.stations);
    live.install_fixture_collision(&mut world);
    let id = live.host.ai.find("Team2GeneratorLarge1").unwrap();
    let bit = live.host.generator_states[&id].0;
    let pos = live.host.generators[&id];
    let pad = live.host.ai.find("Team2StationInventory4").unwrap();
    let [x, y, z] = live.host.models[&pad].position;
    assert!(c.range.place_on_team(
        &world,
        &settings.damage,
        V(x + 4., y, z + 5.),
        V(0., 0., -1.),
        0,
        2
    ));
    for _ in 0..4 {
        c.range.cycle_practice(true);
    }
    for _ in 0..100 {
        c.generators
            .hit(&settings, bit, pos, crate::combat::Weapon::Disc, 0.1);
        if c.generators.condition(bit) != crate::settings::static_damage::Condition::Enabled {
            break;
        }
    }
    assert_eq!(
        c.generators.condition(bit),
        crate::settings::static_damage::Condition::Disabled
    );
    stations.sync_power(&c).unwrap();
    live.update_stations(&stations, &c);
    live.tick(&c, &world, V::default(), V::default(), false, 8)
        .unwrap();
    // Observe the disable callback before the finishing hit.
    c.generators
        .hit(&settings, bit, pos, crate::combat::Weapon::Disc, 100.);
    assert_eq!(c.generators.destroyed, bit);
    blocked.destroyed = bit;
    // Isolate one authored objective from the higher priority flag defence.
    live.scripts
        .actors
        .selection
        .focus_repair(&mut live.host, &mut live.fields, id);
    let start = c.generators.damage_level(bit);
    let mut armour = inv.armour(&settings).unwrap();
    let mut arsenal = inv.arsenal().unwrap();
    inv.append_repair(&mut arsenal, &settings).unwrap();
    for a in &mut armour {
        a.append_player_weapons(&arsenal);
    }
    c.range.rigs = Some(Arc::new(armour.each_ref().map(|a| a.aim.clone())));
    let mut visible = false;
    let mut frames = vec![crate::EmitterFrame::default(); live.scene_paths().count()];
    let base = live.fixture_paths().count();
    assert!(live
        .scene_paths()
        .nth(base)
        .unwrap()
        .ends_with("packs.repairpackon.wav"));
    assert!(live
        .scene_paths()
        .nth(base + 1)
        .unwrap()
        .ends_with("repair_use.wav"));
    let mut activated = false;
    let mut audible = false;
    let mut covered = None;
    for step in 0..7500 {
        world.destroyed = c.generators.destroyed;
        live.tick(&c, &world, V::default(), V::default(), false, 8)
            .unwrap();
        live.purchases(&mut c).unwrap();
        if covered.is_none() && live.host.ai.objects.get(&PEER) == Some(&id) {
            let actor = live.host.actors[0].state;
            assert!((actor.center - V(x, y, z)).length() > 10.);
            assert_eq!(
                inventory::pack(&live.fields, BODY),
                Some(crate::settings::Pack::Repair)
            );
            let mid = (actor.center + live.host.repair_points[&id]) * 0.5;
            let d = actor.center - mid;
            let side = V(-d.1, d.0, 0.) * 4.;
            let up = V(0., 0., 5.);
            blocked.insert(mid - side - up, mid + side - up, mid + up);
            covered = Some(step + 80);
        }
        if covered.is_some_and(|end| step < end) {
            live.repairs(&mut c, &blocked).unwrap();
            assert_eq!(c.generators.damage_level(bit), start);
        } else {
            live.repairs(&mut c, &world).unwrap();
        }
        if live.fields.get(PEER, "genRepairs") == Some(&Num(1.))
            && !live.host.ai.repair_ranges.contains_key(&PEER)
        {
            break;
        }
        let goal = live.steer(0, &world, &settings.damage);
        c.range.follow_goals(|_| goal);
        c.range.tick(&world, crate::movement::DT);
        c.range
            .track_repairs(crate::movement::DT, step as f32 * crate::movement::DT);
        let frame = c.range.render(None);
        let beam = frame.repairs[0];
        let right = V(1., 0., 0.);
        let eye = live.host.actors[0].state.center - right;
        live.scene_audio(&stations, eye, right, &mut frames);
        if frames[base].start != 0 {
            activated = true;
            assert_eq!(frames[base].looping, 0);
            live.scene_audio(&stations, eye, right, &mut frames);
            assert_eq!(frames[base].start, 0);
        }
        if frames[base + 1].start != 0 {
            audible = true;
            assert_eq!(frames[base + 1].looping, 1);
            assert!(frames[base + 1].pan > 0. && frames[base + 1].volume > 0.);
            let far = live.scripts.repair.scripts.sounds[1].far;
            live.scene_audio(&stations, eye - right * far, right, &mut frames);
            assert_eq!(frames[base + 1].volume, 0.);
        }
        if covered.is_some_and(|end| step < end) {
            assert_eq!(beam, [0.; 8]);
        }
        if beam[3] > 0. {
            assert_eq!(frame.weapons[0], 5);
            assert!(frame.poses[0].count > 0);
            assert!(beam[7] > 0. && beam[7].is_finite());
            let contact = V(beam[4], beam[5], beam[6]);
            assert!((contact - pos).length() < 5.);
            visible = true;
        }
    }
    assert!(activated && audible);
    live.scene_audio(
        &stations,
        live.host.actors[0].state.center,
        V(1., 0., 0.),
        &mut frames,
    );
    assert_eq!(frames[base + 1].volume, 0.);
    assert!(visible);
    assert_eq!(c.range.render(None).repairs[0], [0.; 8]);
    assert!(covered.is_some());
    assert_eq!(c.generators.damage_level(bit), 0.);
    assert_eq!(live.fields.get(PEER, "genRepairs"), Some(&Num(1.)));
    assert_eq!(live.local_stat("genRepairs"), 0.);
    assert!(!live.host.ai.repair_ranges.contains_key(&PEER));
    assert_eq!(live.fields.get(PEER, "repairObject"), Some(&Num(-1.)));
}

#[test]
#[ignore = "requires local installer"]
fn deployed_turret_fire() {
    let (inv, s) = crate::Inventory::load_game(Path::new(crate::INSTALLER)).unwrap();
    let initial = inv.terrain("beggarsrun").unwrap().ctf.unwrap();
    for model in 0..4 {
        let mut live = initial.clone();
        let mut c = Combat::new(Default::default(), s.clone());
        let world = crate::collision::World::empty();
        let mut d = crate::combat::turrets::Deployed {
            team: 2,
            point: V(0., 0., 0.),
            normal: [V(0., 0., 1.), V(0., 0., 1.), V(0., 1., 0.), V(0., 0., -1.)][model],
            model,
            start: 0,
            id: None,
        };
        live.add_turret(&mut c, &mut d).unwrap();
        let id = d.id.unwrap();
        let at = V(0., 10., 0.);
        let eye = at + V(0., 0., c.eye_height());
        let start = c.status.health;
        let mut blocked = crate::collision::World::empty();
        blocked.insert(V(-20., 5., -20.), V(0., 5., 20.), V(20., 5., -20.));
        for _ in 0..120 {
            live.tick(&c, &blocked, at, V::default(), false, 8).unwrap();
            live.fire_turrets(&mut c, &blocked, 0.008).unwrap();
            assert!(live.host.turrets[&id].target.is_none());
        }
        for _ in 0..450 {
            live.tick(&c, &world, at, V::default(), false, 8).unwrap();
            live.fire_turrets(&mut c, &world, 0.008).unwrap();
            c.tick(0.008, &world, eye, &mut V::default(), V(0., 1., 0.));
            if c.status.health < start {
                break;
            }
        }
        let t = &live.host.turrets[&id];
        let barrel = s
            .turret_images
            .iter()
            .find(|b| b.graph.name.eq_ignore_ascii_case(&t.barrel))
            .unwrap();
        assert_ne!(barrel.graph.fire_sound(), 0);
        assert!(!t.pose.is_empty() && t.pose.len() <= 128);
        assert!(
            c.status.health < start && !c.callback_error,
            "{model} {:?} {:?}",
            t.target,
            t.muzzle
        );
        c.hit_fixture(
            0,
            crate::combat::Hit {
                slot: 0,
                owner: None,
                amount: 100.,
                point: d.point,
                momentum: V::default(),
            },
        );
        assert!(!d.intact(&c));
        live.tick(&c, &world, at, V::default(), false, 8).unwrap();
        live.fire_turrets(&mut c, &world, 0.008).unwrap();
        assert!(!live.host.turrets[&id].enabled);
        live.timers(700).unwrap();
        live.fixture_callbacks(&mut c).unwrap();
        assert!(c.fixtures.is_empty());
    }
}
