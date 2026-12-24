mod beacon;
pub(crate) mod camera;
mod concussion;
pub(crate) mod control;
mod elf;
pub(crate) mod flare;
pub(crate) mod hand;
pub(crate) mod liquid;
mod repair_kit;
pub mod replay;
pub(crate) mod turrets;
pub use liquid::vehicle;
pub(crate) mod satchel;
mod seeker;
mod targeting;
mod tones;
pub(crate) mod vehicles;
mod whiteout;
// Offline weapons. Projectile integration and collision remain provisional.
pub(crate) mod armour;
pub(crate) mod death;
pub(crate) mod radius;
pub(crate) mod rifle;
pub(crate) mod sensors;
use crate::{
    collision::{World, UP, V},
    script::events::{Action, Recloak},
    settings::{equipment::WeaponEvent, Pack, SensorKind, Settings},
};

#[derive(Clone, Copy)]
pub(crate) struct Hit {
    pub slot: usize,
    pub owner: Option<usize>,
    pub amount: f32,
    pub point: V,
    pub momentum: V,
}

impl Hit {
    // Two-player headless match. Its other view has the opposite local slot.
    pub(crate) fn other_perspective(owner: Option<usize>) -> Option<usize> {
        match owner {
            None => Some(0),
            Some(0) => None,
            other => other,
        }
    }
    // The offline roster reserves None for the local player and 0..LIMIT
    // for peers. Unowned turrets must never award a kill to either.
    pub(crate) fn turret_owner(team: u8) -> usize {
        crate::targets::LIMIT + usize::from(team)
    }
    pub(crate) fn turret_team(self) -> Option<u8> {
        if !matches!(
            self.slot,
            crate::settings::shield::SENTRY
                | crate::settings::shield::AA
                | crate::settings::shield::TURRET_PLASMA
                | crate::settings::shield::TURRET_MISSILE
                | crate::settings::shield::TURRET_ELF
                | crate::settings::shield::LANDSPIKE
                | crate::settings::shield::SPIDER
        ) {
            return None;
        }
        self.owner?
            .checked_sub(crate::targets::LIMIT)?
            .try_into()
            .ok()
    }
}

#[derive(Default)]
pub(crate) struct Detection {
    pub detected: bool,
    pub ping: bool,
}

pub const FIRE: u32 = 1;
pub const RELOAD: u32 = 2;
pub const IMPACT: u32 = 4;
pub const EMPTY: u32 = 8;
pub const DEATH: u32 = 16;
pub const LAND: u32 = 32;
pub const WET_IMPACT: u32 = 64;

#[derive(Clone, Copy, Default)]
pub(crate) struct Water {
    pub kind: crate::LiquidType,
    pub bottom: Option<f32>,
    pools: [[f32; 6]; 9],
    x: f32,
    y: f32,
    z: f32,
    width: f32,
    height: f32,
}
impl Water {
    pub fn from_environment(env: crate::Environment) -> Self {
        let [x, y, z, _] = env.water;
        Self {
            x,
            y,
            z,
            width: env.extent[0],
            height: env.extent[1],
            pools: env
                .pools
                .map(|[p, e, b]| [p[0], p[1], p[2], e[0], e[1], b[0]]),
            ..Default::default()
        }
    }
    fn volumes(&self) -> impl Iterator<Item = [f32; 6]> + '_ {
        std::iter::once([
            self.x,
            self.y,
            self.z,
            self.width,
            self.height,
            self.bottom.unwrap_or(f32::NEG_INFINITY),
        ])
        .chain(self.pools.iter().copied())
        .take_while(|v| v[3] > 0.)
    }
    fn column(&self, p: V) -> Option<(f32, f32)> {
        self.volumes()
            .filter_map(|[x, y, z, w, h, base]| {
                ((x..=x + w).contains(&p.0) && (y..=y + h).contains(&p.1)).then_some((z, base))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))
    }
    // Approximate coverage by vertical overlap at the item's box centre.
    fn coverage(&self, center: V, half_height: f32) -> f32 {
        let Some((surface, bottom)) = self.column(center) else {
            return 0.;
        };
        if half_height <= 0. {
            return 0.;
        }
        let lo = (center.2 - half_height).max(bottom);
        let hi = (center.2 + half_height).min(surface);
        ((hi - lo) / (2. * half_height)).clamp(0., 1.)
    }
    pub(crate) fn item_coverage(self, position: V, yaw: f32, (offset, half): (V, V)) -> f32 {
        if self.width <= 0. {
            return 0.;
        }
        let (s, c) = yaw.sin_cos();
        let center = position
            + V(
                c * offset.0 - s * offset.1,
                s * offset.0 + c * offset.1,
                offset.2,
            );
        self.coverage(center, half.2)
    }
    fn on_surface(&self, p: V) -> bool {
        self.column(p).is_some_and(|(z, _)| z == p.2)
    }
    pub(crate) fn depth(&self, p: V) -> f32 {
        self.column(p).map_or(0., |(z, _)| (z - p.2).max(0.))
    }
    pub(crate) fn submerged(&self, p: V) -> bool {
        self.depth(p) > 0.
    }
    pub(crate) fn crossing(&self, p: V, delta: V) -> Option<V> {
        if delta.2.abs() < 1e-6 {
            return None;
        }
        self.volumes()
            .filter_map(|[x, y, z, w, h, _]| {
                let t = (z - p.2) / delta.2;
                let mut q = p + delta * t;
                q.2 = z;
                ((0. ..=1.).contains(&t)
                    && (x..=x + w).contains(&q.0)
                    && (y..=y + h).contains(&q.1))
                .then_some((t, q))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, q)| q)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum Weapon {
    #[default]
    Disc,
    Chain,
    Grenade,
    Mortar,
    Plasma,
    Blaster,
    Rifle,
    Elf,
    Lance,
    Missile,
    Targeter,
}
pub(crate) type WeaponTable<T> = [T; Weapon::ALL.len()];
const MORTAR_HIT: u32 = 4096;
const WET_MORTAR: u32 = 8192;
impl Weapon {
    // Stable IDs index simulation and presentation tables, never favourite slots.
    pub const ALL: [Self; 11] = [
        Self::Disc,
        Self::Chain,
        Self::Grenade,
        Self::Mortar,
        Self::Plasma,
        Self::Blaster,
        Self::Rifle,
        Self::Elf,
        Self::Lance,
        Self::Missile,
        Self::Targeter,
    ];
    pub fn model_slot(self) -> usize {
        // Model slot four is occupied by the repair tool.
        if self as usize >= 4 {
            self as usize + 1
        } else {
            self as usize
        }
    }
    pub(crate) fn image(self) -> &'static str {
        match self {
            Self::Disc => "DiscImage",
            Self::Chain => "ChaingunImage",
            Self::Grenade => "GrenadeLauncherImage",
            Self::Mortar => "MortarImage",
            Self::Plasma => "PlasmaImage",
            Self::Blaster => "BlasterImage",
            Self::Rifle => "SniperRifleImage",
            Self::Elf => "ELFGunImage",
            Self::Lance => "ShockLanceImage",
            Self::Targeter => "TargetingLaserImage",
            Self::Missile => "MissileLauncherImage",
        }
    }
    pub(crate) fn item(self) -> &'static str {
        self.image()
            .strip_suffix("Image")
            .expect("weapon image name")
    }
    pub(crate) fn from_item(item: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|w| w.item().eq_ignore_ascii_case(item))
    }
    pub(crate) fn ballistic(self) -> bool {
        matches!(self, Self::Grenade | Self::Mortar)
    }
    /// Provisional sprite fades shared by first-person and practice weapons.
    /// The launcher Fire track moves the barrel and has no flash material.
    pub fn muzzle_flash(self, elapsed: f32) -> f32 {
        let duration = match self {
            Self::Disc => 0.10,
            Self::Chain => 0.06,
            Self::Grenade
            | Self::Mortar
            | Self::Plasma
            | Self::Blaster
            | Self::Rifle
            | Self::Elf
            | Self::Lance
            | Self::Missile
            | Self::Targeter => return 0.,
        };
        (1. - elapsed / duration).clamp(0., 1.)
    }
}
// The report channels share the weapon ID order through Blaster.
pub(crate) const REPORTS: usize = Weapon::Blaster as usize + 1;
pub const TARGET_WEAPONS: [Weapon; 3] = [Weapon::Disc, Weapon::Chain, Weapon::Grenade];

#[derive(Clone, Copy)]
struct Gunner {
    image: crate::image_state::Cursor,
    ammo: u32,
    seed: u32,
    last_shot: Option<usize>,
    light_start: f32,
}

pub const SPIN_UP: u32 = 128;
pub const SPIN_DOWN: u32 = 256;
pub const BULLET_HIT: u32 = 512;
pub const GRENADE_HIT: u32 = 1024;
pub const WET_GRENADE: u32 = 2048;
pub const GRENADE_LIFE: f32 = 10.; // safety timeout for shots outside the map
#[derive(Clone, Copy, Debug)]
struct Shot {
    // Keep damage attribution while allowing a returning bolt to hit its shooter.
    reflected: bool,
    owner: Option<usize>,
    weapon: Weapon,
    position: V,
    velocity: V,
    life: f32,
}

impl Shot {
    fn reflect(&mut self, point: V, normal: V, bounce: crate::settings::Bounce) {
        self.velocity = self.velocity.planar(normal) * (1. - bounce.friction)
            - normal * (self.velocity.dot(normal) * bounce.elasticity);
        self.position = point + normal * 0.002;
        self.reflected = true;
    }
}

// xyz + signed seconds remaining (negative for impacts), velocity + weapon ID.
// On impact the velocity slots hold duration, deep-water flag and billboard depth bias.
pub type Effect = [f32; 8];

/// Head XYZ and intensity, tail XYZ and texture style. Keep the final
/// segment briefly so even hits within a single tick can be presented.
#[derive(Clone, Copy, Default)]
pub(crate) struct TracerSegment(pub [f32; 8]);
impl TracerSegment {
    pub(crate) fn advance(&mut self, from: V, head: V, length: f32) {
        let tail = if self.0[3] > 0. {
            V(self.0[4], self.0[5], self.0[6])
        } else {
            from
        };
        // Bullet speed changes at the surface. Measure the actual path
        // instead of inferring its length from age and current speed.
        let tail = head + (tail - head).limited(length);
        self.0 = [head.0, head.1, head.2, 1., tail.0, tail.1, tail.2, 0.];
    }
    fn fade(&mut self, dt: f32) {
        self.0[3] = (self.0[3] - dt / 0.032).max(0.);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Status {
    pub health: f32,
    pub weapon: Weapon,
    pub ammo: u32,
    pub cooldown: f32,
    pub respawn: f32,
    pub events: u32,
    pub effects: [Effect; 40],
}

/// The first seven slots follow projectiles. The remaining eleven are impact
/// triggers, whose pan continues to follow the original hit after triggering.
#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct SpatialAudio {
    pub gain: [f32; 18],
    pub pan: [f32; 18],
    pub report_pan: [f32; REPORTS],
    pub generator_gain: f32,
    pub generator_pan: f32,
    pub sensor_gain: f32,
    pub sensor_pan: f32,
}

pub(crate) fn stereo_pan(offset: V, right: V) -> f32 {
    // Direction cosine on the camera's horizontal right axis. Soften the
    // centre within one unit to avoid a hard flip on a point-blank pass.
    (offset.dot(right) / offset.length().max(1.)).clamp(-1., 1.)
}

// The station script can inspect the purchased armour before committing it.
pub(crate) struct Supply {
    stock: crate::settings::pack_transfer::Stock,
    inventory_panel: crate::movement::WeaponPanel,
    weapon_events: Option<Vec<WeaponEvent>>,
    pub armour: crate::settings::Armour,
    pub health: f32,
    profile: usize,
    field: bool,
    pack: Option<crate::settings::Pack>,
    client: Option<std::sync::Arc<crate::settings::purchase::Client>>,
    charges: u32,
    ammo: WeaponTable<u32>,
    weapons: Vec<Weapon>,
}

pub(crate) struct Combat {
    // Station orders survive dropping the physical pack or picking up another.
    pub energy: f32,
    pub recharge: crate::settings::energy::Recharge,
    // None is off. Zero means concealed. A positive timer temporarily reveals the player.
    pub cloak: Option<u32>,
    pub recloak: Recloak,
    pub in_station: bool,
    pub station_cloaked: bool,
    pub jamming: bool,
    hud_weapon: Option<Weapon>,
    death: Option<death::Pending>,
    pub close_inventory: bool,
    pub visibility: crate::settings::equipment::Visibility,
    pub stock: crate::settings::pack_transfer::Stock,
    beacons: beacon::Network,
    pub inventory_panel: crate::movement::WeaponPanel,
    pub weapon_hud: crate::settings::equipment::WeaponHud,
    hud_ammo: WeaponTable<u32>,
    pub(crate) weapons: Vec<Weapon>,
    // Status retains the last model index for the renderer even with an empty slot.
    pub(crate) unarmed: bool,
    pub pack_icon: u32,
    pub pack_notice: crate::settings::equipment::Notice,
    pack_image: Option<crate::settings::equipment::Session>,
    pub sensor_charges: u32,
    pub sensors: [Vec<sensors::Sensor>; 2],
    pub deployed_network: bool,
    sensor_gain: f32,
    sensor_origin: Option<V>,
    shield: Option<crate::settings::shield::Session>,
    pub shield_flash: f32,
    pub(crate) damage_flash: f32,
    pub active_repair: bool,
    pub queued_repair: bool,
    pub worn_pack: Option<crate::settings::Pack>,
    pub active_client: Option<std::sync::Arc<crate::settings::purchase::Client>>,
    pub queued_client: Option<std::sync::Arc<crate::settings::purchase::Client>>,
    pub active_loadout: usize,
    pub field_order: bool,
    pub queued_loadout: usize,
    pub(crate) player_profile: usize,
    pub(crate) match_state: armour::MatchState,
    pub(crate) role_size: Option<V>,
    pub generators: crate::generator::Bank,
    pub fragments: crate::debris::Fragments,
    pub casings: crate::casing::Casings,
    pub tracers: [TracerSegment; 32],
    pub pilot_seat: Option<(usize, u32)>,
    pub(crate) elf_modifier: f32,
    pub(crate) turret_beams: Vec<([f32; 8], [u32; 2])>,
    pub(crate) deployed_turrets: Vec<turrets::Deployed>,
    pub(crate) fixtures: Vec<turrets::Fixture>,
    pub(crate) turret_waves: Vec<[f32; 4]>,
    pub(crate) turret_hits: Vec<(u32, Option<usize>, f32)>,
    turret_sounds: std::collections::BTreeMap<u32, (u32, V)>,
    bolts: Vec<vehicles::Bolt>,
    pub bolt_hits: [crate::trail::Smoke; 2],
    pub beam: rifle::Beam,
    pub elf: crate::settings::elf::Projector,
    pub designator: targeting::Designator,
    pub tracking: seeker::Tracking,
    pending_repair: f32,
    hand_key: crate::script::runtime::Fields,
    pub grenades: hand::Grenades,
    pub charge: Option<satchel::Charge>,
    pub remote: control::Remote,
    pub range: crate::targets::Range,
    pub bullet_hits: [crate::trail::BulletHits; 2],
    pub land_grenade: crate::trail::LandBlast,
    pub submerged_grenade: [crate::trail::Smoke; 4],
    pub mortar_bursts: [crate::trail::Smoke; 4],
    pub splash: WeaponTable<crate::trail::Splash>,
    pub mortar_smoke: crate::trail::Smoke,
    pub smoke: crate::trail::Smoke,
    pub settings: Settings,
    pub status: Status,
    liquid: liquid::Session,
    pub water: Water,
    impact_gain: [f32; 11],
    impact_positions: [Option<V>; 11],
    report_positions: [Option<V>; REPORTS],
    shots: [Option<Shot>; 32],
    gunners: [Option<Gunner>; crate::targets::LIMIT],
    pub(crate) ammo: WeaponTable<u32>,
    image: crate::image_state::Cursor,
    pending: Option<Weapon>,
    seed: u32,
    pub(crate) time_ms: u32,
    hit_frame: Option<(V, V)>,
    last_shot: Option<usize>,
    light_start: WeaponTable<f32>,
    pub(crate) callback_error: bool,
    reported: String,
    trigger: bool,
}
#[cfg(test)]
impl Default for Combat {
    fn default() -> Self {
        Self::new(Water::default(), crate::settings::baseline())
    }
}
impl Combat {
    pub(crate) fn eye_height(&self) -> f32 {
        if self.role_size.is_some() {
            if let Some(rigs) = &self.range.rigs {
                return rigs[self.player_profile].eye_height;
            }
        }
        crate::movement::EYE
    }
    pub(crate) fn player_size(&self) -> V {
        self.role_size
            .unwrap_or(self.settings.damage.profiles[self.player_profile].size)
    }
    pub fn new(water: Water, settings: Settings) -> Self {
        Self::new_life(water, settings, false)
    }
    // A new life must not delete other players, their contacts, or
    // projectiles that are already in flight.
    pub(crate) fn retain_flight(&mut self, previous: &mut Self) {
        self.shots = previous.shots;
        self.grenades.retain_world(&mut previous.grenades);
        self.tracking.turret = previous.tracking.turret;
        self.tracking.guidance = previous.tracking.guidance;
        self.tracking.flares = std::mem::take(&mut previous.tracking.flares);
        self.time_ms = previous.time_ms;
        self.beacons = std::mem::take(&mut previous.beacons);
        self.seed = previous.seed;
    }
    pub(crate) fn new_life(water: Water, settings: Settings, ctf: bool) -> Self {
        let ammo = settings.tuning.guns.map(|gun| gun.ammo);
        let practice_repair = !ctf && settings.repair.is_some();
        let (stock, inventory_panel) = settings
            .equipment
            .as_ref()
            .filter(|_| !ctf)
            .map(|s| s.weapons.hand.spawn().expect("validated default equipment"))
            .unwrap_or_default();
        let mut combat = Self {
            water,
            liquid: Default::default(),
            energy: settings.tuning.armour.capacity,
            recharge: crate::settings::energy::Recharge::new(settings.tuning.armour.recharge),
            cloak: None,
            recloak: Default::default(),
            in_station: false,
            station_cloaked: false,
            jamming: false,
            hud_weapon: None,
            death: None,
            close_inventory: false,
            visibility: settings
                .equipment
                .as_ref()
                .map(|s| s.display.enter("Standard").expect("validated HUD mode"))
                .unwrap_or_default(),
            stock,
            beacons: Default::default(),
            inventory_panel,
            weapon_hud: Default::default(),
            unarmed: false,
            weapons: settings
                .loadouts
                .first()
                .map_or_else(|| Weapon::ALL.to_vec(), |kit| kit.weapons.clone()),
            hud_ammo: ammo,
            pack_icon: 0,
            pack_notice: Default::default(),
            pack_image: None,
            sensor_charges: 0,
            sensors: Default::default(),
            deployed_network: false,
            sensor_gain: 0.,
            sensor_origin: None,
            shield: None,
            shield_flash: 0.,
            damage_flash: 0.,
            active_repair: practice_repair,
            queued_repair: practice_repair,
            worn_pack: practice_repair.then_some(crate::settings::Pack::Repair),
            active_client: None,
            queued_client: None,
            active_loadout: 0,
            field_order: false,
            queued_loadout: 0,
            player_profile: 0,
            match_state: Default::default(),
            role_size: None,
            generators: Default::default(),
            range: Default::default(),
            fragments: Default::default(),
            casings: Default::default(),
            tracers: Default::default(),
            pilot_seat: None,
            elf_modifier: 0.,
            turret_beams: Vec::new(),
            deployed_turrets: Vec::new(),
            fixtures: Vec::new(),
            turret_waves: Vec::new(),
            turret_hits: Vec::new(),
            turret_sounds: Default::default(),
            bolts: Vec::new(),
            bolt_hits: Default::default(),
            smoke: Default::default(),
            bullet_hits: Default::default(),
            land_grenade: Default::default(),
            submerged_grenade: Default::default(),
            mortar_bursts: Default::default(),
            splash: Default::default(),
            mortar_smoke: Default::default(),
            status: Status {
                health: settings.tuning.armour.health,
                weapon: Weapon::Disc,
                ammo: ammo[0],
                cooldown: 0.,
                respawn: 0.,
                events: 0,
                effects: [[0.; 8]; 40],
            },
            image: settings.graphs[Weapon::Disc as usize].start(true),
            settings,
            impact_gain: [0.; 11],
            impact_positions: [None; 11],
            report_positions: [None; REPORTS],
            shots: [None; 32],
            gunners: [None; crate::targets::LIMIT],
            ammo,
            pending: None,
            seed: 12345,
            time_ms: 0,
            hit_frame: None,
            beam: Default::default(),
            elf: Default::default(),
            designator: Default::default(),
            tracking: Default::default(),
            pending_repair: 0.,
            hand_key: Default::default(),
            grenades: Default::default(),
            charge: None,
            remote: Default::default(),
            last_shot: None,
            light_start: [0.; Weapon::ALL.len()],
            callback_error: false,
            reported: String::new(),
            trigger: false,
        };
        if ctf {
            combat.weapons.clear();
            combat.ammo.fill(0);
            combat.unarmed = true;
        } else {
            combat.exchange_weapon_hud(None);
            combat.sync_weapon_hud(true);
        }
        combat
    }
    // The repair tool and station can temporarily unmount a weapon without
    // changing which weapon is selected. Dispatch only actual slot changes.
    pub fn sync_weapon_hud(&mut self, mounted: bool) {
        if self.status.health <= 0. {
            return;
        }
        let next = (mounted && !self.unarmed).then_some(self.status.weapon);
        if next == self.hud_weapon {
            return;
        }
        let old = std::mem::replace(&mut self.hud_weapon, next);
        let Some(scripts) = &self.settings.equipment else {
            return;
        };
        for (slot, mount) in [(old, false), (next, true)] {
            let Some(weapon) = slot else { continue };
            if let Err(e) = scripts.weapons.change(
                weapon,
                self.ammo[weapon as usize],
                mount,
                &mut self.weapon_hud,
            ) {
                self.weapon_hud = Default::default();
                eprintln!("Weapon HUD change: {e}");
            }
        }
    }
    pub(crate) fn exchange_weapon_hud(&mut self, events: Option<Vec<WeaponEvent>>) {
        let Some(scripts) = &self.settings.equipment else {
            return;
        };
        // Local practice orders have no purchase script. Feed their initial
        // inventory through the same item and ammo callbacks as a favourite.
        let events = events.unwrap_or_else(|| {
            let mut events = vec![WeaponEvent::Clear];
            for &weapon in &self.weapons {
                let index = weapon as usize;
                events.push(WeaponEvent::Item(index, 1));
                if !self.settings.callbacks[index].uses_energy() {
                    events.push(WeaponEvent::Ammo(index, self.ammo[index]));
                }
            }
            events
        });
        match scripts
            .weapons
            .exchange(&events, self.hud_weapon, &mut self.weapon_hud)
        {
            Ok(()) => self.hud_ammo = self.ammo,
            Err(error) => eprintln!("Weapon HUD exchange: {error}"),
        }
    }
    // Inventory callbacks see the final counts only after a successful transfer.
    pub fn sync_hud_ammo(&mut self) {
        let Some(scripts) = &self.settings.equipment else {
            return;
        };
        let before = std::mem::replace(&mut self.hud_ammo, self.ammo);
        for (index, amount) in self.ammo.into_iter().enumerate() {
            if amount != before[index] {
                if let Err(error) = scripts.weapons.inventory(
                    index,
                    amount,
                    self.hud_weapon,
                    self.status.health <= 0.,
                    &mut self.weapon_hud,
                ) {
                    eprintln!("Weapon HUD inventory: {error}");
                }
            }
        }
    }
    pub fn mortar_phases(&self) -> [f32; 2] {
        use crate::image_state::Sequence;
        if self.status.weapon != Weapon::Mortar {
            return [0.; 2];
        }
        match self.settings.graphs[Weapon::Mortar as usize].sequence(self.image) {
            (Sequence::Recoil, progress) => [progress, 0.],
            (Sequence::Reload, progress) => [0., progress],
            _ => [0.; 2],
        }
    }
    pub fn spatial_audio(&self, eye: V, yaw: f32) -> SpatialAudio {
        let (sin, cos) = yaw.sin_cos();
        let right = V(cos, -sin, 0.);
        let mut audio = SpatialAudio::default();
        if let Some(bank) = &self.settings.projectile_sounds {
            let mut nearest = [f32::INFINITY; Weapon::ALL.len()];
            for (index, shot) in self.shots.iter().enumerate() {
                let Some(shot) = shot else { continue };
                // TurretMissile has no looping sound.
                if self.tracking.turret[index].is_some() {
                    continue;
                }
                let i = if shot.weapon == Weapon::Missile {
                    6
                } else {
                    shot.weapon as usize
                };
                let offset = shot.position - eye;
                let distance = offset.length();
                if distance < nearest[i] {
                    nearest[i] = distance;
                    audio.gain[i] = bank.flight[i].gain(distance);
                    audio.pan[i] = stereo_pan(offset, right);
                }
            }
        }
        // Only gains are cleared on input. One-shot tails keep their source
        // position until a new audible hit or report takes over that voice.
        audio.gain[7..].copy_from_slice(&self.impact_gain);
        let pan = |p: Option<V>| p.map_or(0., |p| stereo_pan(p - eye, right));
        audio.pan[7..].copy_from_slice(&self.impact_positions.map(pan));
        audio.report_pan = self.report_positions.map(pan);
        audio.generator_gain = self.generators.gain;
        audio.generator_pan = pan(self.generators.origin);
        audio.sensor_gain = self.sensor_gain;
        audio.sensor_pan = pan(self.sensor_origin);
        audio
    }

    fn impact_sound(&mut self, weapon: Weapon, wet: bool, point: V, eye: V) {
        if let Some(bank) = &self.settings.projectile_sounds {
            let i = crate::settings::ProjectileSounds::impact_index(weapon, wet);
            let gain = bank.impacts[i].gain((point - eye).length());
            if gain > self.impact_gain[i] {
                self.impact_gain[i] = gain;
                self.impact_positions[i] = Some(point);
            }
        }
    }
    pub fn state_sound(&self) -> u32 {
        if self.unarmed || self.status.health <= 0. {
            return 0;
        }
        if self.elf.sound() != 0 {
            return self.elf.sound();
        }
        if self.beam.sound != 0 {
            return self.beam.sound;
        }
        self.settings.graphs[self.status.weapon as usize].sound(self.image)
    }
    pub(crate) fn weapon_pose(
        &self,
        animation: &crate::shape::launcher::Tracks,
        weapon: Weapon,
        image: crate::image_state::Cursor,
        mounted: bool,
    ) -> crate::shape::launcher::Pose {
        let graph = &self.settings.graphs[Weapon::Grenade as usize];
        match weapon {
            Weapon::Disc => {
                let state = self.settings.graphs[Weapon::Disc as usize].sequence(image);
                let mut disc = animation.disc.sample(state, image.loop_time, mounted);
                disc[1][7] = animation.lights.layer(self.time_ms);
                disc
            }
            Weapon::Grenade => animation.grenade.sample(graph.sequence(image), mounted),
            Weapon::Chain => animation.chain.sample(image.spin_time, mounted),
            _ => crate::shape::launcher::REST,
        }
    }
    pub fn launcher_poses(
        &self,
        animation: &crate::shape::launcher::Tracks,
        player_mounted: bool,
    ) -> [crate::shape::launcher::Pose; 13] {
        let mut out = [crate::shape::launcher::REST; 13];
        let pose = |weapon, image, mounted| self.weapon_pose(animation, weapon, image, mounted);
        out[0] = pose(self.status.weapon, self.image, player_mounted);
        for (dst, id) in out[1..].iter_mut().zip(self.range.live_ids()) {
            let (weapon, _) = self.range.equipment(id);
            if let Some(g) = self.gunners[id].filter(|_| self.range.armed) {
                *dst = pose(weapon, g.image, true);
            } else if weapon == Weapon::Disc {
                // Practice targets still carry a loaded weapon when return fire is off.
                let mut idle = self.settings.graphs[weapon as usize].start(true);
                idle.loop_time = f64::from(self.time_ms) * 0.001;
                *dst = pose(weapon, idle, true);
            }
        }
        out
    }
    pub fn carries(&self, weapon: Weapon) -> bool {
        self.weapons.contains(&weapon)
    }
    pub fn concealed(&self) -> bool {
        self.station_cloaked || self.cloak == Some(0)
    }
    pub fn resupply(&mut self) {
        self.supply(false)
    }
    pub fn supply(&mut self, field: bool) {
        match self.prepare_supply(field) {
            Ok(Some(order)) => self.commit_supply(order),
            Ok(None) => {
                self.ammo = self.settings.tuning.guns.map(|gun| gun.ammo);
                self.status.ammo = if self.unarmed {
                    0
                } else {
                    self.ammo[self.status.weapon as usize]
                };
                self.sync_hud_ammo();
            }
            Err(e) => eprintln!("Inventory exchange rejected: {e}"),
        }
    }
    pub(crate) fn initial_favourite(&mut self) -> Result<(), String> {
        let Some(shop) = &self.settings.purchases else {
            return Ok(());
        };
        let client = shop
            .validate(shop.initial, None, self.range.team(None))?
            .ok_or("missing initial favourite")?;
        self.queued_loadout = client.index;
        self.queued_repair = false;
        self.queued_client = Some(client);
        Ok(())
    }
    pub(crate) fn prepare_supply(&self, field: bool) -> Result<Option<Supply>, String> {
        let orders: &[_] = if field {
            &self.settings.field_orders[self.player_profile]
        } else {
            &self.settings.loadouts
        };
        if let Some(kit) = orders.get(self.queued_loadout) {
            let mut client = self
                .queued_client
                .clone()
                .filter(|c| c.index == self.queued_loadout);
            let receipt = if let Some(shop) = &self.settings.purchases {
                if client.is_none() {
                    client = shop.validate(self.queued_loadout, None, self.range.team(None))?;
                }
                client
                    .as_ref()
                    .map(|c| {
                        shop.run(
                            c,
                            field,
                            self.player_profile,
                            self.status.health,
                            self.queued_repair,
                            self.worn_pack,
                        )
                    })
                    .transpose()?
            } else {
                None
            };
            let (stock, inventory_panel) = if let Some(s) = &self.settings.equipment {
                let hand = &s.weapons.hand;
                if let Some(r) = &receipt {
                    let stock = crate::settings::pack_transfer::Stock {
                        items: hand.counts(&r.items),
                        mine: r.mine.clone(),
                    };
                    (stock, hand.purchase(&r.items)?)
                } else {
                    hand.spawn()?
                }
            } else {
                Default::default()
            };
            // Editing a favourite can change its armour without changing its tab.
            let kit = if let Some(result) = &receipt {
                if result.profile == kit.profile {
                    kit
                } else {
                    self.settings
                        .loadouts
                        .iter()
                        .find(|k| k.profile == result.profile)
                        .ok_or("unknown purchased armour")?
                }
            } else {
                kit
            };
            let (pack, ammo, weapons, health, weapon_events) = if let Some(result) = receipt {
                (
                    result.pack,
                    result.ammo,
                    result.weapons,
                    result.health,
                    Some(result.weapon_events),
                )
            } else {
                // Sandbox-only Practice and Motion Sensor orders have no client favourite.
                let repair = self.queued_repair && kit.allows_repair;
                let pack = if repair {
                    Some(crate::settings::Pack::Repair)
                } else {
                    kit.pack
                };
                (
                    pack,
                    if repair { kit.base_ammo } else { kit.ammo },
                    kit.weapons.clone(),
                    kit.armour.health * (self.status.health / self.settings.tuning.armour.health),
                    None,
                )
            };
            let charges = if let Some(kind) = pack.and_then(crate::settings::Pack::sensor) {
                let n = self.settings.sensor_packs[kind as usize]
                    .as_ref()
                    .map_or(0, |p| p.charges);
                if let Some(scripts) = &self.settings.equipment {
                    scripts.equip(kind, n)?
                } else {
                    n
                }
            } else {
                0
            };
            Ok(Some(Supply {
                stock,
                inventory_panel,
                weapon_events,
                armour: kit.armour,
                profile: kit.profile,
                field,
                health,
                pack,
                client,
                charges,
                ammo,
                weapons,
            }))
        } else {
            Ok(None)
        }
    }
    pub(crate) fn commit_supply(&mut self, order: Supply) {
        let Supply {
            stock,
            inventory_panel,
            weapon_events,
            armour,
            profile,
            field,
            health,
            pack,
            client,
            charges,
            ammo,
            weapons,
        } = order;
        self.stop_elf();
        self.stop_targeter();
        self.tracking.clear_lock();
        self.unmount_energy_pack();
        self.field_order = field;
        if let Some(kind) = pack {
            if let Err(e) = self.replace_charge(kind) {
                self.callback_error = true;
                eprintln!("Pack replacement failed {e}");
            }
        }
        self.worn_pack = pack;
        self.active_repair = pack == Some(crate::settings::Pack::Repair);
        self.ammo = ammo;
        self.weapons = weapons;
        self.status.health = health;
        self.damage_flash = 0.;
        self.active_client = client;
        self.sensor_charges = charges;
        if self.active_loadout != self.queued_loadout
            || self.player_profile != profile
            || self.unarmed
            || !self.carries(self.status.weapon)
        {
            self.settings.tuning.armour = armour;
            self.recharge = crate::settings::energy::Recharge::new(armour.recharge);
            self.player_profile = profile;
            self.active_loadout = self.queued_loadout;
            self.pending = None;
            if self.unarmed || !self.carries(self.status.weapon) {
                if self.image.spin > 0. {
                    self.status.events |= SPIN_DOWN;
                }
                self.status.cooldown = 0.;
                self.unarmed = self.weapons.is_empty();
                if let Some(&first) = self.weapons.first() {
                    self.status.weapon = first;
                    self.image = self.settings.graphs[first as usize].start(false);
                }
            }
        }
        self.mount_energy_pack();
        self.status.ammo = if self.unarmed {
            0
        } else {
            self.ammo[self.status.weapon as usize]
        };
        self.stock = stock;
        self.inventory_panel = inventory_panel;
        self.exchange_weapon_hud(weapon_events);
        self.sync_weapon_hud(self.hud_weapon.is_some());
    }
    pub fn input(&mut self, fire: bool) {
        self.elf.one_shot = 0;
        self.beam.sound = 0;
        self.status.events = 0;
        self.impact_gain.fill(0.);
        self.generators.gain = 0.;
        self.sensor_gain = 0.;
        self.range.shot_volume = [0.; REPORTS];
        self.hold(fire);
    }
    pub fn release_trigger(&mut self) {
        self.trigger = false;
    }
    pub fn hold(&mut self, fire: bool) {
        self.trigger |= fire;
    }
    pub fn select(&mut self, weapon: Weapon) {
        if !self.carries(weapon) || self.status.health <= 0. {
            return;
        }
        if self.unarmed {
            self.mount_weapon(weapon);
            return;
        }
        self.pending = (weapon != self.status.weapon).then_some(weapon);
        self.try_switch();
    }
    fn try_switch(&mut self) {
        let Some(weapon) = self.pending else {
            return;
        };
        if !self.settings.graphs[self.status.weapon as usize].can_change(self.image) {
            return;
        }
        self.mount_weapon(weapon);
    }
    pub(crate) fn role_weapons(
        &mut self,
        weapons: Vec<Weapon>,
        ammo: WeaponTable<u32>,
        mounted: Weapon,
    ) {
        self.weapons = weapons;
        self.ammo = ammo;
        if self.pending.is_some_and(|w| !self.carries(w)) {
            self.pending = None;
        }
        if self.unarmed || self.status.weapon != mounted {
            self.mount_weapon(mounted);
        }
        self.status.ammo = self.ammo[mounted as usize];
        self.exchange_weapon_hud(None);
    }
    fn mount_weapon(&mut self, weapon: Weapon) {
        self.unarmed = false;
        self.pending = None;
        if self.image.spin > 0. {
            self.status.events |= SPIN_DOWN
        }
        self.tracking.clear_lock();
        self.status.weapon = weapon;
        self.status.ammo = self.ammo[weapon as usize];
        self.status.cooldown = 0.;
        self.image = self.settings.graphs[weapon as usize].start(false);
        self.sync_weapon_hud(self.hud_weapon.is_some());
    }
    fn change_recharge(&mut self, mount: bool) {
        let Some(scripts) = &self.settings.energy_pack else {
            return;
        };
        let base = self.settings.tuning.armour.recharge;
        if let Err(e) = self.recharge.change(scripts, mount, base, self.energy) {
            eprintln!("energy pack callback: {e}");
            // A forced removal must never leave the player with a bonus.
            self.recharge = crate::settings::energy::Recharge::new(base);
        }
    }
    // Publish only after the complete image transition has succeeded.
    pub fn publish_pack_output(&mut self, output: crate::settings::equipment::PackOutput) {
        if output.is_empty() {
            return;
        }
        if let Some(scripts) = &self.settings.equipment {
            for command in output.commands {
                if command.eq_ignore_ascii_case("setRepairReticle")
                    || command.eq_ignore_ascii_case("removeReticle")
                {
                    if let Err(error) =
                        scripts
                            .weapons
                            .dispatch(&command, &[], &mut self.weapon_hud)
                    {
                        eprintln!("Repair HUD: {error}");
                    }
                    continue;
                }
                match scripts.icons.dispatch(&command, &[]) {
                    Ok(icon) => self.pack_icon = icon,
                    Err(error) => eprintln!("Pack HUD: {error}"),
                }
            }
            match scripts.client_notice(&output.messages) {
                Ok(notice) if notice != Default::default() => self.pack_notice = notice,
                Ok(_) => {}
                Err(error) => eprintln!("Pack feedback failed: {error}"),
            }
        }
    }
    pub fn sync_stock(&mut self, stock: crate::settings::pack_transfer::Stock) {
        if stock.items != self.stock.items {
            if let Some(s) = &self.settings.equipment {
                match s.weapons.hand.purchase(&stock.items) {
                    Ok(panel) => self.inventory_panel = panel,
                    Err(e) => eprintln!("Inventory HUD: {e}"),
                }
            }
        }
        self.stock = stock;
    }
    pub fn refresh_pack_icon(&mut self) {
        self.pack_icon = 0;
        if let Some(scripts) = &self.settings.equipment {
            match scripts.icons.select(self.worn_pack, &mut self.visibility) {
                Ok(icon) => self.pack_icon = icon,
                Err(error) => eprintln!("Pack selection: {error}"),
            }
        }
    }
    pub fn mount_energy_pack(&mut self) {
        self.refresh_pack_icon();
        let config = match self.worn_pack {
            Some(Pack::Energy) => return self.change_recharge(true),
            Some(Pack::Cloak) => self.settings.cloak.as_ref().map(|c| &c.active),
            Some(Pack::Jammer) => self.settings.jammer.as_ref().map(|j| &j.active),
            Some(Pack::Shield) => {
                self.mount_shield();
                return;
            }
            _ => return,
        };
        if let Some(config) = config {
            match crate::settings::equipment::Session::mount(config, self.player_profile) {
                Ok(mut image) => {
                    self.publish_pack_output(std::mem::take(&mut image.output));
                    self.pack_image = Some(image);
                }
                Err(e) => eprintln!("pack mount: {e}"),
            }
        }
    }
    pub fn unmount_energy_pack(&mut self) {
        if self.recharge.mounted() {
            self.change_recharge(false);
        }
        self.unmount_shield();
        self.advance_pack(0., Some(false));
        if let Some(image) = self.pack_image.take() {
            match image.unmount() {
                Ok(output) => self.publish_pack_output(output),
                Err(e) => eprintln!("pack unmount: {e}"),
            }
        }
        self.pack_icon = 0;
        self.jamming = false;
        self.cloak = None;
        self.recloak = Default::default();
    }
    pub fn pack_trigger(&self) -> bool {
        if let Some(image) = &self.pack_image {
            image.trigger()
        } else {
            self.shield.as_ref().is_some_and(|s| s.trigger())
        }
    }
    #[cfg(test)]
    pub fn toggle_energy_pack(&mut self) {
        if let Some(image) = &self.pack_image {
            self.advance_pack(0., Some(!image.trigger()));
        } else {
            self.toggle_shield();
        }
    }
    pub fn advance_pack(&mut self, dt: f32, trigger: Option<bool>) {
        let Some(image) = &mut self.pack_image else {
            self.update_shield(dt, trigger);
            return;
        };
        let jammer = self.worn_pack == Some(Pack::Jammer);
        let enabled = if jammer {
            self.jamming
        } else {
            self.cloak == Some(0)
        };
        match image.advance(
            dt,
            trigger.unwrap_or(image.trigger()),
            &mut self.energy,
            enabled,
            &mut self.recloak,
        ) {
            Ok(Some(on)) => {
                let output = std::mem::take(&mut image.output);
                self.publish_pack_output(output);
                if jammer {
                    self.jamming = on;
                } else {
                    self.cloak = if on {
                        Some(0)
                    } else {
                        self.recloak.events.remaining()
                    }
                }
            }
            Ok(None) => {}
            Err(e) => eprintln!("pack state: {e}"),
        }
    }
    pub fn shield_active(&self) -> bool {
        self.shield.as_ref().is_some_and(|s| s.active())
    }
    pub fn mount_shield(&mut self) {
        if let Some(config) = &self.settings.shield {
            match crate::settings::shield::Session::mount(config) {
                Ok(mut session) => {
                    self.publish_pack_output(std::mem::take(&mut session.output));
                    self.shield = Some(session);
                }
                Err(e) => eprintln!("shield mount: {e}"),
            }
        }
    }
    pub fn unmount_shield(&mut self) {
        if let (Some(mut state), Some(config)) = (self.shield.take(), &self.settings.shield) {
            match state.unmount(config) {
                Ok(()) => self.publish_pack_output(state.output),
                Err(e) => eprintln!("shield unmount: {e}"),
            }
        }
    }
    #[cfg(test)]
    pub fn toggle_shield(&mut self) {
        if let Some(state) = &self.shield {
            self.update_shield(0., Some(!state.trigger()));
        }
    }
    pub fn update_shield(&mut self, dt: f32, trigger: Option<bool>) {
        if let (Some(state), Some(config)) = (&mut self.shield, &self.settings.shield) {
            if let Err(e) = state.advance(
                config,
                dt,
                trigger.unwrap_or(state.trigger()),
                &mut self.energy,
            ) {
                eprintln!("shield state: {e}");
            } else if !state.output.is_empty() {
                let output = std::mem::take(&mut state.output);
                self.publish_pack_output(output);
            }
        }
    }
    /// Script failures never stop the match. A fault that repeats every tick is printed once.
    pub(crate) fn callback_failed(&mut self, context: &str, error: &str) {
        self.callback_error = true;
        let message = format!("{context}: {error}");
        if self.reported != message {
            eprintln!("{message}");
            self.reported = message;
        }
    }
    #[cfg(test)]
    pub(crate) fn arm(&mut self, weapon: Weapon) {
        self.weapons = vec![weapon];
        self.ammo[weapon as usize] = 50;
        // The rifle will not fire without an energy pack.
        self.worn_pack = Some(crate::settings::Pack::Energy);
        self.mount_energy_pack();
        self.energy = self.settings.tuning.armour.capacity;
        self.mount_weapon(weapon);
    }
    fn fire(&mut self, world: &World, dt: f32, eye: V, velocity: V, aim: V) {
        let trigger = std::mem::take(&mut self.trigger);
        if self.unarmed || self.status.health <= 0. {
            return;
        }
        let weapon = self.status.weapon;
        let i = weapon as usize;
        if weapon == Weapon::Targeter {
            let down = trigger && self.pending.is_none();
            if let Err(err) = self.step_targeter(world, dt, eye, aim, down) {
                if !self.callback_error {
                    eprintln!("Targeting laser: {err}");
                    self.callback_error = true;
                }
                self.stop_targeter();
                self.tracking.clear_lock();
            }
            self.try_switch();
            return;
        }
        if weapon == Weapon::Elf && self.settings.elf.is_some() {
            let down = trigger && self.pending.is_none();
            if let Err(err) = self.step_elf(world, dt, eye, aim, down) {
                if !self.callback_error {
                    eprintln!("ELF: {err}");
                    self.callback_error = true;
                }
                self.stop_elf();
            }
            self.try_switch();
            return;
        }
        let graph = &self.settings.graphs[i];
        let mut next = self.image;
        next.wet = self.water.submerged(eye);
        next.locked = self.tracking.locked.is_some();
        // A queued weapon change releases the old trigger, including when
        // an automatic weapon would otherwise loop back into Fire.
        let mut events = graph.advance(
            &mut next,
            dt,
            self.settings.callbacks[i].available(self.ammo[i], self.energy),
            trigger && self.pending.is_none(),
            self.pending.is_some(),
        );
        if events & FIRE != 0 {
            if matches!(weapon, Weapon::Rifle | Weapon::Lance) {
                let result = if weapon == Weapon::Lance {
                    self.fire_lance(world, eye, aim)
                } else {
                    self.fire_rifle(world, eye, aim)
                };
                match result {
                    Ok(true) => (),
                    Ok(false) => events &= !FIRE,
                    Err(e) => {
                        if !self.callback_error {
                            eprintln!("{weapon:?}: {e}");
                            self.callback_error = true;
                        }
                        return;
                    }
                }
            } else if !self.spawn(eye, velocity, aim, next) {
                return;
            }
        }
        self.image = next;
        self.status.events |= events;
        self.status.cooldown = self.settings.graphs[i].cooldown(self.image);
        self.try_switch();
    }
    fn spawn(&mut self, eye: V, velocity: V, aim: V, next: crate::image_state::Cursor) -> bool {
        let weapon = self.status.weapon;
        let i = weapon as usize;
        let input = crate::fire::Input {
            origin: eye,
            aim,
            ammo: self.ammo[i],
            seed: self.seed,
            time_ms: self.time_ms,
            previous: self.previous(self.last_shot, None),
            cloaked: self.cloak == Some(0),
            energy: self.energy,
        };
        let Some((slot, shot)) = self.launch(
            None,
            weapon,
            velocity,
            input,
            self.settings.graphs[i].current_script(next),
        ) else {
            return false;
        };
        if let Some(delay) = shot.recloak.events.remaining() {
            self.recloak = shot.recloak;
            self.cloak = Some(delay);
        }
        self.last_shot = Some(slot);
        self.light_start[i] = shot.light_start;
        self.seed = shot.seed;
        self.energy = shot.energy.min(self.settings.tuning.armour.capacity);
        self.ammo[i] = shot.ammo;
        self.status.ammo = shot.ammo;
        self.sync_hud_ammo();
        true
    }

    fn previous(&self, slot: Option<usize>, owner: Option<usize>) -> bool {
        slot.is_some_and(|i| self.shots[i].is_some_and(|s| s.owner == owner))
    }

    #[cfg(test)]
    pub(crate) fn test_incoming_disc(&mut self, position: V, velocity: V) {
        self.shots[0] = Some(Shot {
            position,
            velocity,
            owner: None,
            weapon: Weapon::Disc,
            life: 1.,
            reflected: false,
        });
    }

    fn launch(
        &mut self,
        owner: Option<usize>,
        weapon: Weapon,
        velocity: V,
        input: crate::fire::Input,
        script: Option<usize>,
    ) -> Option<(usize, crate::fire::Fired)> {
        let i = weapon as usize;
        let gun = self.settings.tuning.guns[i];
        // Reserve the last available slot for the player.
        if owner.is_some() && self.shots.iter().filter(|s| s.is_none()).take(2).count() < 2 {
            return None;
        }
        let slot = self.shots.iter().position(Option::is_none)?;
        let aim = input.aim;
        let mut context = crate::fire::FireContext {
            side: self.range.side,
            lock: self.tracking.locked,
            ..Default::default()
        };
        let callback = if weapon == Weapon::Missile {
            let seeker = self.settings.seeker.as_ref()?;
            if script == Some(seeker.wet_slot) {
                &seeker.wet
            } else {
                &self.settings.callbacks[i]
            }
        } else {
            &self.settings.callbacks[i]
        };
        let result = callback.invoke_with(input, &mut context);
        let shot = match result {
            Ok(Some(shot)) => shot,
            Ok(None) => return None,
            Err(err) => {
                if !self.callback_error {
                    eprintln!("{weapon:?} onFire: {err}");
                    self.callback_error = true;
                }
                return None;
            }
        };
        if weapon == Weapon::Chain {
            if let Some(c) = &self.settings.casing {
                self.casings
                    .eject(c, shot.origin, aim, velocity, owner.is_none());
            }
        }
        let wet = self.water.submerged(shot.origin);
        self.tracers[slot] = TracerSegment::default();
        self.tracking.turret[slot] = None;
        self.tracking.guidance[slot] = context.guidance;
        self.shots[slot] = Some(Shot {
            reflected: false,
            owner,
            weapon,
            position: shot.origin,
            velocity: shot.direction * if wet { gun.wet } else { gun.dry } + velocity * gun.inherit,
            life: gun.life,
        });
        if weapon == Weapon::Missile {
            if let Some(r) = &self.settings.seeker {
                for (cloud, t) in self.tracking.trails.iter_mut().zip(&r.trails) {
                    cloud.start(slot, t);
                }
            }
        }
        if weapon == Weapon::Grenade {
            if let Some(t) = &self.settings.trail {
                self.smoke.start(slot, t);
            }
        }
        if weapon == Weapon::Mortar {
            if let Some(t) = &self.settings.mortar_trail {
                self.mortar_smoke.start(slot, t);
            }
        }
        if wet || self.water.on_surface(shot.origin) {
            if let Some(entry) = self
                .settings
                .water_entry
                .as_ref()
                .and_then(|entries| entries.get(i))
            {
                self.splash[i].start(entry, slot);
            }
        }
        Some((slot, shot))
    }

    pub fn toggle_return_fire(&mut self) {
        self.range.armed = !self.range.armed;
        if !self.range.armed {
            self.range.shot_volume = [0.; REPORTS];
            self.range.clear_flashes();
            self.smoke.clear_incoming();
            for splash in &mut self.splash {
                splash.bubbles.clear_incoming();
            }
            for (i, s) in self.shots.iter_mut().enumerate() {
                if s.is_some_and(|s| s.owner.is_some()) {
                    *s = None;
                    self.status.effects[i] = [0.; 8];
                    self.tracers[i] = TracerSegment::default();
                }
            }
        }
    }
    pub(crate) fn runner_ammo(&self, i: usize) -> Option<u32> {
        self.gunners[i].map(|g| g.ammo)
    }
    pub(crate) fn set_runner_ammo(&mut self, i: usize, rounds: u32) {
        if let Some(gunner) = &mut self.gunners[i] {
            gunner.ammo = rounds;
        } else {
            self.range
                .change_weapon(i, (self.range.equipment(i).0, rounds));
        }
    }
    pub(crate) fn resupply_runner(&mut self, i: usize, armed: bool) {
        self.gunners[i] = None;
        self.range.disarmed[i] = !armed;
    }
    pub fn clear_targets(&mut self) {
        self.stop_elf();
        if self.range.armed {
            self.toggle_return_fire();
        }
        let rigs = self.range.rigs.take();
        let side = self.range.side;
        self.range = Default::default();
        self.range.side = side;
        self.range.rigs = rigs;
        self.tracking.clear_targets();
        self.gunners.fill(None);
    }

    // Field range is measured from the carrier to a friendly recipient,
    // never to the enemy sensor. The wearer always has line of sight to self.
    fn jams(&self, world: &World, carrier: V, recipient: V, same_group: bool) -> bool {
        if !self.jamming || !same_group {
            return false;
        }
        let delta = recipient - carrier;
        let distance = delta.length();
        self.settings.jammer.as_ref().is_some_and(|cfg| {
            distance <= cfg.radius && (distance == 0. || world.cast(carrier, delta).is_none())
        })
    }

    pub(crate) fn sensor_contact(
        &self,
        world: &World,
        point: V,
        speed: f32,
        cloaked: bool,
        jammed: bool,
    ) -> Detection {
        let mut result = Detection::default();
        for (positions, pack) in self.sensors.iter().zip(&self.settings.sensor_packs) {
            let Some(pack) = pack else { continue };
            if positions.iter().any(|s| {
                if !s.enabled() {
                    return false;
                }
                // Lift the ray off the mounting face to avoid self-intersection.
                let origin = s.point + s.normal * 0.1;
                let delta = point - origin;
                pack.detector
                    .detects(delta.length(), speed, cloaked, jammed)
                    && world.cast(origin, delta).is_none()
            }) {
                result.detected = true;
                result.ping |= pack.detector.pings;
            }
        }
        result
    }

    fn return_fire(&mut self, dt: f32, world: &World, center: V, eye: V, speed: f32) {
        if !self.range.armed {
            return;
        }
        let jammed = self.jams(world, center, center, true);
        // Ctrl-J temporarily assigns the deployed network to the practice
        // gunners. Without deployments keep the original per-gunner test.
        let remote = (self.range.motion_sensors && self.deployed_network).then(|| {
            self.sensor_contact(world, center, speed, self.concealed(), jammed)
                .detected
        });
        let player = (center, self.player_size() * 0.5);
        for i in 0..self.gunners.len() {
            use crate::targets::AimTarget;
            if self.range.disarmed[i] {
                continue;
            }
            let mine = matches!(self.range.aim_targets[i], AimTarget::Mine(_));
            let (victim, center, speed) = match self.range.aim_targets[i] {
                AimTarget::Mine(serial) => {
                    let Some((_, center)) = self.deployed_mines().find(|(id, _)| *id == serial)
                    else {
                        continue;
                    };
                    (None, center, 0.)
                }
                AimTarget::Hold => continue,
                AimTarget::Local if self.status.health <= 0. => continue,
                AimTarget::Local => (None, center, speed),
                AimTarget::Peer(j) => {
                    let Some(actor) = self.range.roster().nth(j) else {
                        continue;
                    };
                    if actor.death.is_some() {
                        continue;
                    }
                    (Some(j), actor.center, actor.velocity.length())
                }
            };
            if !mine && self.range.team(Some(i)) == self.range.team(victim) {
                continue;
            }
            let Some((kind, origin, velocity)) = self.range.shooter(i) else {
                continue;
            };
            let (weapon, bought) = self.range.equipment(i);
            // Beam weapons and seeker targeting need per-client state.
            if weapon as usize >= REPORTS {
                continue;
            }
            let graph = &self.settings.graphs[weapon as usize];
            let mut g = *self.gunners[i].get_or_insert_with(|| Gunner {
                image: graph.start(false),
                ammo: bought.unwrap_or(self.settings.damage.profiles[kind].ammo),
                seed: 12345 + 7919 * (i as u32 + 1),
                last_shot: None,
                light_start: 0.,
            });
            let energy = self.range.power(i).0.level;
            if !self.settings.callbacks[weapon as usize].available(g.ammo, energy) {
                graph.advance(&mut g.image, dt, false, false, false);
                self.gunners[i] = Some(g);
                continue;
            }
            let anchor = origin;
            let offset = center - anchor;
            let distance = offset.length();
            // A practice gunner uses PlayerSensor unless explicitly given a
            // motion sensor. Both still require a clear shot below.
            let blocker = (self.status.health > 0. && (mine || victim.is_some())).then_some(player);
            let detected = mine
                || remote.filter(|_| victim.is_none()).unwrap_or_else(|| {
                    let detector = if self.range.motion_sensors {
                        self.settings.sensor_packs[SensorKind::Motion as usize]
                            .as_ref()
                            .map(|p| &p.detector)
                    } else {
                        self.settings.jammer.as_ref().map(|cfg| &cfg.player)
                    };
                    let concealed = victim.is_none() && self.concealed();
                    detector.map_or(!concealed, |sensor| {
                        sensor.detects(distance, speed, concealed, victim.is_none() && jammed)
                    })
                });
            let clear = |range: &crate::targets::Range, start, delta| {
                range
                    .sweep(world, start, delta, Some(i), blocker)
                    .is_none_or(|hit| victim.is_some() && hit.target == victim)
            };
            let mut visible = detected
                && distance > 0.01
                && distance <= 180.
                && clear(&self.range, anchor, offset);
            let gun = self.settings.tuning.guns[weapon as usize];
            let launch_vector = |delta: V| -> Option<V> {
                if !weapon.ballistic() {
                    return Some(delta);
                }
                let gravity = self.settings.tuning.gravity;
                let v2 = gun.dry * gun.dry;
                let disc = v2 * v2
                    - gravity
                        * (gravity * (delta.0 * delta.0 + delta.1 * delta.1) + 2. * delta.2 * v2);
                if disc < 0. {
                    return None;
                }
                let time2 = 2. * delta.dot(delta) / (v2 - gravity * delta.2 + disc.sqrt());
                Some(delta + UP * (0.5 * gravity * time2))
            };
            let mut origin = anchor;
            let mut aim = offset;
            if visible {
                // The muzzle moves with pitch and yaw. Refine the pose from
                // the first estimate, then solve flight from the rendered tip.
                for pass in 0..2 {
                    let Some(vector) = launch_vector(center - origin) else {
                        visible = false;
                        break;
                    };
                    let Some((tip, aligned)) =
                        self.range
                            .track(i, vector, self.time_ms as f32 * 0.001, dt, pass == 1)
                    else {
                        break;
                    };
                    origin = tip;
                    if pass == 1 {
                        visible &= aligned;
                    }
                }
                if origin != anchor {
                    // Do not fire through a wall or past a point-blank player.
                    visible &= (center - origin).dot(offset) > 0.
                        && self
                            .range
                            .sweep(world, anchor, origin - anchor, Some(i), blocker)
                            .is_none()
                        && clear(&self.range, origin, center - origin);
                }
                match launch_vector(center - origin) {
                    Some(v) => aim = v,
                    None => visible = false,
                }
            }
            let events = graph.advance(&mut g.image, dt, true, visible, false);
            if visible && events & FIRE != 0 {
                let input = crate::fire::Input {
                    origin,
                    aim: aim * (1. / aim.length().max(1e-6)),
                    ammo: g.ammo,
                    seed: g.seed,
                    time_ms: self.time_ms,
                    previous: self.previous(g.last_shot, Some(i)),
                    cloaked: false,
                    energy,
                };
                let Some((slot, shot)) = self.launch(Some(i), weapon, velocity, input, None) else {
                    continue;
                };
                // Reuse the callback result without advancing the spread RNG.
                let angle = if self.settings.graphs[weapon as usize].random_flash {
                    (shot.seed as f32 / u32::MAX as f32) * std::f32::consts::TAU
                } else {
                    0.
                };
                if self.settings.callbacks[weapon as usize].uses_energy() {
                    self.range.power(i).0.level = shot.energy;
                }
                self.range.fired(i, weapon, shot.origin, angle);
                // Combine simultaneous reports of the same weapon, keeping the nearest.
                let volume = &mut self.range.shot_volume[weapon as usize];
                let sound_slot = self.settings.graphs[weapon as usize].sound(g.image);
                if let Some(profile) = sound_slot
                    .checked_sub(1)
                    .and_then(|idx| self.settings.sounds.get(idx as usize))
                {
                    let gain = 0.42 * profile.gain((shot.origin - eye).length());
                    if gain > *volume {
                        *volume = gain;
                        self.report_positions[weapon as usize] = Some(shot.origin);
                    }
                }
                g.last_shot = Some(slot);
                g.seed = shot.seed;
                g.ammo = shot.ammo;
                g.light_start = shot.light_start;
            }
            self.gunners[i] = Some(g);
        }
    }

    fn shell_segment(
        &mut self,
        weapon: Weapon,
        slot: usize,
        from: V,
        to: V,
        dt: f32,
        incoming: bool,
    ) {
        if dt <= 0. {
            return;
        }
        if self.water.submerged((from + to) * 0.5) {
            if let Some(entries) = &self.settings.water_entry {
                self.splash[weapon as usize].submerged(
                    &entries[weapon as usize],
                    slot,
                    from,
                    to,
                    dt,
                    incoming,
                );
            }
        } else {
            let (trail, smoke) = if weapon == Weapon::Mortar {
                (&self.settings.mortar_trail, &mut self.mortar_smoke)
            } else {
                (&self.settings.trail, &mut self.smoke)
            };
            if let Some(t) = trail {
                smoke.emit(t, slot, from, to, dt, incoming);
            }
        }
    }

    pub fn tick(&mut self, dt: f32, world: &World, eye: V, velocity: &mut V, aim: V) {
        self.generators.tick(self.settings.generator.as_ref(), dt);
        self.tick_actor(dt, world, eye, velocity, aim);
    }

    // The shared power grid recharges once per simulation step.
    pub(crate) fn tick_actor(&mut self, dt: f32, world: &World, eye: V, velocity: &mut V, aim: V) {
        let elapsed = (dt * 1000.).round() as u32;
        self.time_ms = self.time_ms.wrapping_add(elapsed);
        self.advance_beacons(elapsed);
        self.hit_frame = Some((eye - UP * self.eye_height(), aim));
        if let Err(e) = self.step_liquid(eye - UP * self.eye_height(), elapsed) {
            self.callback_error = true;
            eprintln!("Armour liquid callback failed {e}");
        }
        self.advance_kit(dt);
        self.advance_sensors(elapsed);
        if self.recloak.events.next().is_some() {
            for action in self.recloak.events.advance(elapsed) {
                if let Action::Cloak(enabled) = action {
                    self.cloak = enabled.then_some(0);
                    self.recloak.handle = None;
                }
            }
            if self.cloak.is_some_and(|ms| ms > 0) {
                self.cloak = self.recloak.events.remaining();
            }
        }
        if let Some(c) = &self.settings.casing {
            self.casings
                .tick(c, world, self.settings.tuning.gravity, dt);
        }
        if let Some(c) = &self.settings.debris {
            self.fragments
                .tick(c, world, self.settings.tuning.gravity, dt);
        }
        self.smoke.age(dt);
        self.mortar_smoke.age(dt);
        for cloud in &mut self.tracking.trails {
            cloud.age(dt);
        }
        for hits in &mut self.bullet_hits {
            hits.age(dt);
        }
        if let Some(config) = &self.settings.land_grenade {
            self.land_grenade
                .tick(config, world, self.settings.tuning.gravity, dt);
        }
        if let Some(entry) = &self.settings.water_entry {
            for (splash, config) in self.splash.iter_mut().zip(entry.iter()) {
                splash.age(dt, config);
            }
        }
        for burst in self
            .mortar_bursts
            .iter_mut()
            .chain(&mut self.submerged_grenade)
        {
            burst.age(dt);
        }
        let previous_wrecks = self.generators.destroyed;
        self.range.tick(world, dt);
        self.beam.age(dt);
        self.step_flares(world, dt, elapsed);
        self.step_grenades(world, eye, velocity, aim, dt, elapsed);
        if let Err(e) = self.step_charge(world, velocity, eye, dt, elapsed) {
            self.callback_error = true;
            eprintln!("Satchel callback failed {e}");
        }
        if let Err(e) = self
            .deploy_vehicles(world, elapsed)
            .and_then(|_| self.step_vehicles(elapsed))
            .and_then(|_| self.step_removals(world, eye, velocity, elapsed))
        {
            self.callback_error = true;
            eprintln!("Vehicle callback failed {e}");
        }
        let half = self.player_size() * 0.5;
        let center = eye + UP * (half.2 - self.eye_height());
        self.tracking.local_center = center;
        self.step_bolts(world, dt, eye, velocity);
        self.track_missiles(world, eye, aim, dt);
        self.fire(world, dt, eye, *velocity, aim);
        self.return_fire(dt, world, center, eye, velocity.length());
        self.range.track_repairs(dt, self.time_ms as f32 * 0.001);
        self.range.finish_tracking(dt, self.time_ms as f32 * 0.001);
        for effect in &mut self.status.effects[32..] {
            effect[3] = (effect[3] + dt).min(0.);
        }
        for i in 0..self.shots.len() {
            let Some(mut d) = self.shots[i] else {
                self.tracers[i].fade(dt);
                continue;
            };
            let mut impact = d.weapon == Weapon::Missile && self.guide(i, &mut d, dt, world);
            let mut impact_normal = UP;
            let mut cover_offset = V::default();
            let mut wet = false;
            if d.weapon.ballistic() {
                d.velocity.2 -= self.settings.tuning.gravity * dt;
            }
            let mut gun = self.settings.tuning.guns[d.weapon as usize];
            let turret = self.tracking.turret[i];
            if let Some(t) = turret {
                gun.life = t.life;
            }
            let mut remaining = if impact { 0. } else { dt.min(d.life) };
            // Bound work if a bolt gets trapped between overlapping faces.
            const MAX_REFLECTIONS_PER_STEP: usize = 8;
            let mut reflections = 0;
            let (from, delta, water, surface, solid) = loop {
                let from = d.position;
                let mut delta = d.velocity * remaining;
                let returning = d.weapon == Weapon::Blaster && d.reflected;
                let player = (self.status.health > 0. && (d.owner.is_some() || returning))
                    .then_some((center, half));
                let ignore = if returning { None } else { d.owner };
                let mut solid = self.sweep(world, d.position, delta, ignore, player);
                let water = self.water.crossing(d.position, delta).filter(|q| {
                    solid.as_ref().is_none_or(|hit| {
                        (*q - d.position).length() < (hit.point - d.position).length()
                    })
                });
                // Downward contact includes a disc skip. Ignore the departing tick
                // when a previous sweep ended exactly on the surface.
                if let (Some(q), Some(entries)) = (
                    water.filter(|q| from.2 > q.2 && delta.2 < 0.),
                    &self.settings.water_entry,
                ) {
                    let index = d.weapon as usize;
                    if let Some(entry) = entries.get(index) {
                        self.splash[index].enter(entry, q, i);
                    }
                }
                // Split the sweep at the surface so the underwater portion travels
                // at the new speed, including when a tick ends exactly on the plane.
                let surface = water.filter(|_| !d.weapon.ballistic());
                if let Some(q) = surface.filter(|_| !gun.explode_on_water && gun.wet > 0.) {
                    let ratio = if delta.2 < 0. {
                        gun.wet / gun.dry
                    } else {
                        gun.dry / gun.wet
                    };
                    if (d.position.2 - q.2) * delta.2 < 0. {
                        remaining -= (q - d.position).length() / d.velocity.length();
                        delta = (d.position + delta - q) * ratio;
                        d.velocity = d.velocity * ratio;
                        d.position = q;
                        solid = self.sweep(world, q, delta, ignore, player);
                    }
                }

                // Energy bolts reflect from scenery only. Use age at the contact,
                // including travel before a change of medium in this step.
                if let Some((hit, bounce)) = solid.as_ref().zip(gun.bounce).filter(|(hit, _)| {
                    d.weapon == Weapon::Blaster
                        && hit.seek_target().is_none()
                        && !hit.player
                        && hit.sensor.is_none()
                        && hit.camera.is_none()
                        && hit.item.is_none()
                        && hit.generator == 0
                        && !(surface.is_some() && gun.explode_on_water)
                }) {
                    let travel = (hit.point - d.position).length() / d.velocity.length();
                    let left = (remaining - travel).max(0.);
                    let age = gun.life - d.life + dt.min(d.life) - left;
                    if age < bounce.arming && reflections < MAX_REFLECTIONS_PER_STEP {
                        d.reflect(hit.point, hit.normal, bounce);
                        // Start a new streak at the wall instead of drawing through it.
                        self.tracers[i] = TracerSegment::default();
                        remaining = left;
                        reflections += 1;
                        continue;
                    }
                }
                break (from, delta, water, surface, solid);
            };
            d.life -= dt;
            if let Some(q) = surface.filter(|_| gun.explode_on_water) {
                if delta.2 < 0. && -delta.2 < delta.length() * gun.reflect_angle.to_radians().sin()
                {
                    d.velocity.2 = -d.velocity.2;
                    d.position = q + UP * 0.001;
                } else {
                    wet = true;
                    impact = true;
                    d.position = q;
                }
            } else if let Some(hit) = solid {
                let (point, n) = (hit.point, hit.normal);
                impact_normal = n;
                // Start the coverage ray on the incoming side of a wall.
                if hit.seek_target().is_none()
                    && hit.sensor.is_none()
                    && hit.camera.is_none()
                    && hit.item.is_none()
                    && !hit.player
                {
                    cover_offset = n * 0.01;
                }
                if matches!(d.weapon, Weapon::Chain | Weapon::Blaster) {
                    if let Some(config) = self
                        .settings
                        .bullet_impact
                        .as_ref()
                        .filter(|_| d.weapon == Weapon::Chain)
                    {
                        let medium = usize::from(self.water.submerged(point));
                        self.bullet_hits[medium].impact(
                            config,
                            point,
                            n,
                            hit.seek_target().is_none()
                                && hit.sensor.is_none()
                                && hit.camera.is_none()
                                && hit.item.is_none()
                                && !hit.player,
                        );
                    }
                    let bullet = Hit {
                        slot: d.weapon as usize,
                        owner: d.owner,
                        amount: if d.weapon == Weapon::Blaster {
                            self.settings.damage.blaster
                        } else {
                            self.settings.damage.bullet
                        },
                        point,
                        momentum: d.velocity,
                    };
                    self.direct_hit(world, &hit, bullet);
                }
                if let Some(bounce) = gun
                    .bounce
                    .filter(|b| d.weapon.ballistic() && d.life > gun.life - b.arming)
                {
                    d.reflect(point, n, bounce);
                } else {
                    impact = true;
                    d.position = point;
                }
            } else {
                d.position = d.position + delta;
            }
            if d.weapon == Weapon::Chain {
                self.tracers[i].advance(from, d.position, self.settings.tracer.length);
            } else if d.weapon == Weapon::Blaster {
                self.tracers[i].advance(from, d.position, self.settings.bolt_tracer.length);
                self.tracers[i].0[7] = 1.;
            }
            if d.weapon == Weapon::Missile && !self.water.submerged(d.position) {
                if let Some(r) = &self.settings.seeker {
                    let powered =
                        gun.life - d.life >= turret.map_or(r.flight.delay, |t| t.flight.delay);
                    for (n, (cloud, t)) in
                        self.tracking.trails.iter_mut().zip(&r.trails).enumerate()
                    {
                        if (n == 2) != powered {
                            cloud.emit(t, i, from, d.position, dt, false);
                        }
                    }
                }
            }
            let incoming = d.owner.is_some();
            if d.weapon.ballistic() {
                // Split at the swept intersection even if the shell hits the bed this tick.
                // An endpoint on the plane belongs to the arriving segment only.
                let mut start = from;
                let mut remaining = dt;
                if let Some(q) = water.filter(|q| from.2 != q.2) {
                    let elapsed = dt * ((q.2 - from.2) / delta.2).clamp(0., 1.);
                    self.shell_segment(d.weapon, i, from, q, elapsed, incoming);
                    start = q;
                    remaining -= elapsed;
                }
                self.shell_segment(d.weapon, i, start, d.position, remaining, incoming);
            }
            let V(x, y, z) = d.position;
            let V(a, b, c) = d.velocity;
            if !impact && d.life > 0. {
                self.shots[i] = Some(d);
                // The mesh phase is selected by the shoulder missile release
                // threshold. Normalize only the renderer's clock.
                let display = if let Some(t) = turret {
                    let player = self.settings.tuning.guns[Weapon::Missile as usize].life;
                    let elapsed = t.life - d.life;
                    let split = player - self.settings.seeker.as_ref().unwrap().flight.delay;
                    if elapsed < t.flight.delay {
                        player
                    } else {
                        split.min(d.life)
                    }
                } else {
                    d.life
                };
                self.status.effects[i] = [x, y, z, display, a, b, c, d.weapon as u32 as f32];
                continue;
            }
            self.shots[i] = None;
            self.tracking.turret[i] = None;
            let lock = self.tracking.guidance[i].take();
            self.status.effects[i] = [0.; 8];
            if !impact && !gun.explode_on_expiry {
                continue;
            }
            if let Some(crate::fire::Lock::Flare { index, .. }) = lock {
                self.tracking.flares.consume(index);
            }
            let deep = d.weapon == Weapon::Mortar
                && self.water.depth(d.position) > self.settings.tuning.mortar_depth;
            let wet_grenade = d.weapon == Weapon::Grenade && self.water.submerged(d.position);
            self.impact_sound(d.weapon, wet || wet_grenade || deep, d.position, eye);
            // Bullet emitters and marks have independent lifetimes. Keep the
            // eight explosion slots available even during sustained gunfire.
            if d.weapon == Weapon::Chain {
                self.status.events |= BULLET_HIT;
                continue;
            }
            let slot = self.status.effects[32..]
                .iter_mut()
                .max_by(|a, b| a[3].total_cmp(&b[3]))
                .unwrap();
            // Carry the medium on the impact itself so simultaneous shots
            // and weapon changes cannot change an existing explosion.
            let medium = usize::from(deep || wet_grenade);
            let duration = match d.weapon {
                Weapon::Chain => unreachable!(),
                Weapon::Mortar => self.settings.mortar_blast_duration[medium],
                Weapon::Disc
                | Weapon::Grenade
                | Weapon::Plasma
                | Weapon::Blaster
                | Weapon::Rifle
                | Weapon::Elf
                | Weapon::Lance
                | Weapon::Missile
                | Weapon::Targeter => 0.56,
            };
            *slot = [
                x,
                y,
                z,
                -duration,
                duration,
                medium as f32,
                0.,
                d.weapon as u32 as f32,
            ];
            if let Some(t) = turret {
                self.turret_blast(
                    world,
                    eye,
                    velocity,
                    (t.id, t.team, crate::settings::shield::TURRET_MISSILE),
                    d.position,
                    cover_offset,
                );
                continue;
            }
            let blast = match d.weapon {
                Weapon::Blaster
                | Weapon::Rifle
                | Weapon::Elf
                | Weapon::Lance
                | Weapon::Targeter => continue,
                Weapon::Missile => self.settings.seeker.as_ref().expect("loaded missile").blast,
                Weapon::Plasma => self.settings.tuning.plasma,
                Weapon::Chain => unreachable!(),
                Weapon::Disc => {
                    self.status.events |= if wet { WET_IMPACT } else { IMPACT };
                    self.settings.tuning.disc
                }
                Weapon::Mortar => {
                    self.status.events |= if deep { WET_MORTAR } else { MORTAR_HIT };
                    if let Some(bursts) = &self.settings.mortar_bursts {
                        for index in [2 * medium, 2 * medium + 1] {
                            self.mortar_bursts[index].burst(
                                &bursts[index],
                                d.position,
                                impact_normal,
                            );
                        }
                    }
                    self.settings.tuning.mortar
                }
                Weapon::Grenade => {
                    if wet_grenade {
                        self.status.events |= WET_GRENADE;
                        if let Some(bursts) = &self.settings.submerged_grenade {
                            for (cloud, config) in
                                self.submerged_grenade.iter_mut().zip(bursts.iter())
                            {
                                cloud.burst(config, d.position, impact_normal);
                            }
                        }
                    } else {
                        self.status.events |= GRENADE_HIT;
                        if let Some(config) = &self.settings.land_grenade {
                            self.land_grenade.spawn(config, d.position, impact_normal);
                        }
                    }
                    self.settings.tuning.grenade
                }
            };
            self.projectile_blast(
                world,
                eye,
                velocity,
                radius::Impact {
                    slot: d.weapon as usize,
                    owner: d.owner,
                    point: d.position,
                    cover_offset,
                    blast,
                },
            );
        }
        self.resolve_item_hits(world, eye, velocity);
        let destroyed = self.generators.destroyed & !previous_wrecks;
        for &(bit, point, _) in &world.generators {
            if destroyed & bit != 0 {
                self.generator_explosion(world, bit, point, eye);
            }
            if let Some(blast) = self.generators.take_blast(bit) {
                self.generator_blast(world, bit, point, eye, velocity, blast);
                self.resolve_item_hits(world, eye, velocity);
            }
        }
        self.turret_waves.retain_mut(|wave| {
            wave[3] += dt;
            wave[3] < self.settings.turret_wave.life
        });
        for i in 0..self.fixtures.len() {
            if let Some(blast) = self.fixtures[i].state.blast.take() {
                self.fixture_explosion(i);
                self.generator_blast(world, 0, self.fixtures[i].center, eye, velocity, blast);
                self.resolve_item_hits(world, eye, velocity);
            }
        }
        self.sensor_explosions(eye);
        if let Err(e) = self.camera_explosions(eye) {
            self.callback_error = true;
            eprintln!("Camera destruction failed {e}");
        }
        self.sync_client_tones();
    }

    fn direct_hit(&mut self, world: &World, hit: &crate::targets::Contact, bullet: Hit) {
        if let Some(i) = hit.fixture {
            self.hit_fixture(i, bullet);
        } else if let Some(i) = hit.item {
            self.hit_item(i, bullet);
        } else if let Some(i) = hit.camera {
            self.grenades.cameras[i].body.hit(bullet, self.time_ms);
        } else if let Some((k, i)) = hit.sensor {
            self.sensors[k][i].hit(bullet, self.time_ms);
        }
        if let Some(&(_, center, _)) = world.generators.iter().find(|g| g.0 == hit.generator) {
            self.generators.receive(
                &self.settings,
                hit.generator,
                center,
                bullet,
                self.range.team(bullet.owner),
                self.time_ms,
            );
        }
        if let Some(index) = hit.vehicle {
            self.hit_vehicle(index, bullet);
        }
        if let Some(index) = hit.target {
            self.range
                .hit(&self.settings.damage, index, bullet, self.time_ms);
        } else if hit.player {
            self.armour_hit(bullet, None);
        }
    }
    fn generator_explosion(&mut self, world: &World, bit: u8, point: V, eye: V) {
        let Some(g) = &self.settings.generator else {
            return;
        };
        if let Some(c) = &self.settings.debris {
            self.fragments.explode(c, bit, point);
        }
        let gain = g.sound.gain((point - eye).length());
        if gain > self.generators.gain {
            self.generators.gain = gain;
            self.generators.origin = Some(point);
        }
        // Keep sound and damage at the world-box centre. Bias the billboard
        // depth to the visible casing so the wreck cannot hide the flash.
        let front = world
            .cast_tagged(eye, point - eye)
            .filter(|h| h.2 == bit)
            .map_or(0., |(hit, _, _)| (point - hit).length() + 0.1);
        let slot = self.status.effects[32..]
            .iter_mut()
            .max_by(|a, b| a[3].total_cmp(&b[3]))
            .unwrap();
        *slot = [
            point.0,
            point.1,
            point.2,
            -0.56,
            0.56,
            0.,
            front,
            Weapon::Disc as u32 as f32,
        ];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const DT: f32 = 0.008;
    fn bolt(position: V, velocity: V, age: f32) -> Shot {
        Shot {
            reflected: false,
            owner: None,
            weapon: Weapon::Blaster,
            position,
            velocity,
            life: 3. - age,
        }
    }

    #[test]
    fn liquid_coverage_respects_surface_bottom_and_horizontal_limits() {
        let water = Water {
            x: -1.,
            y: -1.,
            width: 2.,
            height: 2.,
            z: 2.,
            bottom: Some(0.),
            ..Default::default()
        };
        assert_eq!(water.coverage(UP, 0.5), 1.);
        assert_eq!(water.coverage(UP * 2., 0.5), 0.5);
        assert_eq!(water.coverage(UP * 2.5, 0.5), 0.);
        assert_eq!(water.coverage(UP * (-0.25), 0.5), 0.25);
        assert_eq!(water.coverage(UP * (-1.), 0.5), 0.);
        assert_eq!(water.coverage(V(2., 0., 1.), 0.5), 0.);
    }

    #[test]
    fn bolt_uses_contact_age_and_restarts_its_trail_at_the_surface() {
        let mut world = World::empty();
        world.insert(V(-10., -10., 0.), V(0., 10., 0.), V(10., -10., 0.));
        let mut c = Combat::default();
        c.settings.bolt_tracer.length = 20.;
        // Both ticks straddle arming. Only the first contact occurs before it.
        for (slot, z) in [(0, 0.3), (1, 0.6)] {
            c.shots[slot] = Some(bolt(UP * z, V(50., 0., -100.), 0.496));
        }
        c.tick(DT, &world, UP * 10., &mut V::default(), UP);
        let shot = c.shots[0].unwrap();
        assert!((shot.velocity.2 - 99.8).abs() < 0.001);
        assert_eq!(shot.velocity.0, 50.);
        assert!((shot.position.0 - 0.4).abs() < 0.001);
        assert!((shot.position.2 - 0.501).abs() < 0.001);
        assert!(c.tracers[0].0[6] < 0.003);
        assert!(c.shots[1].is_none());
        assert_eq!(
            c.status.effects[32..].iter().filter(|e| e[3] < 0.).count(),
            1
        );
    }

    #[test]
    fn bolt_crosses_water_in_both_directions_around_a_bounce() {
        let mut world = World::empty();
        world.insert(V(-10., -10., 0.), V(0., 10., 0.), V(10., -10., 0.));
        let mut c = Combat {
            water: Water {
                x: -10.,
                y: -10.,
                width: 20.,
                height: 20.,
                z: 0.3,
                ..Default::default()
            },
            ..Default::default()
        };
        c.shots[0] = Some(bolt(UP * 0.5, UP * -200., 0.));
        c.tick(DT, &world, UP * 10., &mut V::default(), UP);
        let shot = c.shots[0].unwrap();
        assert!((shot.velocity.2 - 199.6).abs() < 0.001);
        assert!((shot.position.2 - 0.9).abs() < 0.005);
    }

    #[test]
    fn bolt_can_return_to_its_shooter_in_the_same_step() {
        let mut world = World::empty();
        world.insert(V(-10., 1., -10.), V(10., 1., -10.), V(0., 1., 10.));
        let mut c = Combat::default();
        let health = c.status.health;
        c.shots[0] = Some(bolt(UP, V(0., 200., 0.), 0.));
        c.tick(DT, &world, UP, &mut V::default(), UP);
        assert!(c.shots[0].is_none());
        assert!(c.status.health < health);
        assert!(c.tracers[0].0[1] < 0.9);
    }

    #[test]
    fn unarmed_bolt_damages_a_target_without_reflecting() {
        let mut world = World::empty();
        world.insert(V(-10., -10., 0.), V(10., -10., 0.), V(0., 10., 0.));
        let mut c = Combat::default();
        assert!(c
            .range
            .place(&world, &c.settings.damage, V(0., 2., 6.), UP * -1., 0));
        c.shots[0] = Some(bolt(UP, V(0., 200., 0.), 0.));
        c.tick(DT, &world, UP, &mut V::default(), UP);
        assert!(c.shots[0].is_none());
        assert!(c.range.damage_level(&c.settings.damage, 0).unwrap() > 0.);
    }

    #[test]
    fn linear_projectiles_obey_water_and_expiry_flags_independently() {
        let world = World::empty();
        for (water, expiry) in [(true, false), (false, true), (false, false)] {
            let mut c = Combat {
                water: Water {
                    x: -10.,
                    y: -10.,
                    width: 20.,
                    height: 20.,
                    z: 0.,
                    ..Default::default()
                },
                ..Default::default()
            };
            let gun = &mut c.settings.tuning.guns[Weapon::Plasma as usize];
            gun.explode_on_water = water;
            gun.explode_on_expiry = expiry;
            c.shots[0] = Some(Shot {
                reflected: false,
                owner: None,
                weapon: Weapon::Plasma,
                position: UP * 0.1,
                velocity: UP * -50.,
                life: DT * 2.,
            });
            for _ in 0..2 {
                c.tick(DT, &world, UP * 10., &mut V::default(), UP);
            }
            assert!(c.shots[0].is_none());
            let blast = c.status.effects[32..].iter().find(|e| e[3] < 0.);
            assert_eq!(blast.is_some(), water || expiry);
            if let Some(fx) = blast {
                assert!((fx[2] - if water { 0. } else { -0.7 }).abs() < 0.001);
            }
        }
    }
    #[test]
    #[ignore = "requires the local base game installer"]
    fn plasma_fires_from_a_favourite_and_stops_at_the_water_surface() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let water = Water {
            x: -10.,
            y: -10.,
            width: 20.,
            height: 20.,
            z: 0.,
            ..Default::default()
        };
        let world = World::empty();
        let mut c = Combat::new(water, settings);
        c.queued_loadout = 2;
        c.queued_repair = false;
        c.resupply();
        assert_eq!(c.status.weapon, Weapon::Plasma);
        assert_eq!(c.status.ammo, 20);
        let mut velocity = V(10., 0., 0.);
        for _ in 0..80 {
            c.input(true);
            c.tick(DT, &world, UP * 6., &mut velocity, UP * -1.);
            if c.status.events & FIRE != 0 {
                break;
            }
        }
        let shot = c.shots[0].unwrap();
        assert_eq!(shot.velocity, V(3., 0., -55.));
        assert_eq!(c.status.ammo, 19);
        assert_eq!(c.weapon_hud.text, "19");
        for _ in 0..16 {
            c.input(false);
            c.tick(DT, &world, UP * 6., &mut velocity, UP);
            if c.shots[0].is_none() {
                break;
            }
        }
        assert!(c.shots[0].is_none());
        let hit = c.status.effects[32..].iter().find(|fx| fx[3] < 0.).unwrap();
        assert_eq!(hit[7], Weapon::Plasma as u32 as f32);
        assert!(hit[2].abs() < 0.001);
        assert!(c.spatial_audio(UP, 0.).gain[14] > 0.);
        assert!(c.splash[Weapon::Plasma as usize]
            .frame(
                &c.settings.water_entry.as_ref().unwrap()[Weapon::Plasma as usize],
                water
            )
            .iter()
            .any(|batch| !batch.is_empty()));
        for _ in 0..120 {
            c.input(true);
            c.tick(DT, &world, UP * -1., &mut velocity, UP);
            assert_eq!(c.status.events & FIRE, 0);
        }
        assert_eq!(c.status.ammo, 19);
        assert!(c.settings.sounds[c.state_sound() as usize - 1]
            .path
            .ends_with("plasma_fizzle.wav"));
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn scripted_shield_absorbs_before_armour_scaling() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let mut c = Combat::new(Water::default(), settings);
        c.queued_loadout = 3;
        c.queued_repair = false;
        c.resupply();
        for profile in 0..3 {
            c.player_profile = profile;
            for source in 0..=crate::settings::shield::LAVA {
                let hit = Hit {
                    slot: source,
                    amount: 0.4,
                    owner: Some(0),
                    point: V::default(),
                    momentum: UP,
                };
                let p = c.settings.damage.profiles[profile];
                let scale = match source {
                    crate::settings::shield::EXPLOSION => p.explosion,
                    crate::settings::shield::MINE => p.mine,
                    crate::settings::shield::SATCHEL => p.satchel,
                    crate::settings::shield::GROUND => p.ground.unwrap_or(1.),
                    crate::settings::shield::CRASH => p.crash.unwrap_or(1.),
                    crate::settings::shield::LAVA => p.lava.unwrap_or(1.),
                    crate::settings::shield::SHRIKE => p.shrike.unwrap_or(1.),
                    crate::settings::shield::SENTRY => p.sentry.unwrap_or(1.),
                    crate::settings::shield::AA => p.aa.unwrap_or(1.),
                    crate::settings::shield::TURRET_PLASMA => p.turret_plasma.unwrap_or(1.),
                    crate::settings::shield::TURRET_MISSILE => p.turret_missile.unwrap_or(1.),
                    crate::settings::shield::TURRET_ELF => p.turret_elf.unwrap_or(1.),
                    crate::settings::shield::LANDSPIKE => p.landspike.unwrap_or(1.),
                    crate::settings::shield::SPIDER => p.spider.unwrap_or(1.),
                    _ => p.scale[source],
                };
                // A lethal satchel hit removes the previous case's shield pack.
                c.status.health = 1.;
                if c.shield.is_none() {
                    c.mount_shield();
                }
                c.energy = 45.;
                c.toggle_shield();
                assert!(c.shield_active());
                c.armour_hit(hit, None);
                if source == Weapon::Blaster as usize {
                    // Armor::damage explicitly excludes the blaster from shield absorption.
                    assert!((c.status.health - (1. - 0.4 * scale)).abs() < 0.001);
                    assert_eq!(c.energy, 45.);
                    c.toggle_shield();
                    continue;
                }
                assert_eq!(c.status.health, 1.);
                assert!((c.energy - 15.).abs() < 0.001);
                assert!(c.shield_active());
                c.armour_hit(hit, None);
                assert_eq!(c.energy, 0.);
                assert!(!c.shield_active());
                assert!((c.status.health - (1. - 0.2 * scale)).abs() < 0.001);
                c.armour_hit(hit, None);
                assert!((c.status.health - (1. - 0.6 * scale).max(0.)).abs() < 0.001);
            }
        }
    }

    #[test]
    fn pan_tracks_the_camera_right_axis_and_softens_near_the_listener() {
        let right = V(1., 0., 0.);
        assert_eq!(stereo_pan(V::default(), right), 0.);
        assert_eq!(stereo_pan(UP * 8., right), 0.);
        assert_eq!(stereo_pan(V(0., -5., 0.), right), 0.);
        assert_eq!(stereo_pan(V(-0.25, 0., 0.), right), -0.25);
        assert_eq!(stereo_pan(V(3., 0., 4.), right), 0.6);
        let mut c = Combat::default();
        c.report_positions[0] = Some(V(0., 8., 0.));
        let eye = V::default();
        assert_eq!(c.spatial_audio(eye, 0.).report_pan[0], 0.);
        let turn = std::f32::consts::FRAC_PI_2;
        assert_eq!(c.spatial_audio(eye, turn).report_pan[0], -1.);
        assert_eq!(c.spatial_audio(eye, -turn).report_pan[0], 1.);
    }

    #[test]
    fn simultaneous_projectiles_share_a_voice_and_impacts_expire_on_input() {
        use crate::settings::{ProjectileSounds, StateSound};
        let profile = |looping| StateSound {
            path: String::new(),
            weapon: Weapon::Disc,
            event: 0,
            looping,
            volume: 0.8,
            near: 2.,
            far: 10.,
        };
        let mut c = Combat::default();
        c.settings.projectile_sounds = Some(std::sync::Arc::new(ProjectileSounds {
            flight: std::array::from_fn(|_| profile(true)),
            impacts: std::array::from_fn(|_| profile(false)),
        }));
        let shot = |distance| {
            Some(Shot {
                reflected: false,
                weapon: Weapon::Disc,
                owner: None,
                position: V(distance, 0., 0.),
                velocity: V::default(),
                life: 1.,
            })
        };
        c.shots[0] = shot(6.);
        c.shots[1] = shot(-2.);
        let left = c.spatial_audio(V::default(), 0.);
        let right = c.spatial_audio(V::default(), std::f32::consts::PI);
        assert_eq!(left.gain, right.gain);
        assert_eq!(left.gain[0], 0.8);
        assert_eq!((left.pan[0], right.pan[0]), (-1., 1.));
        c.shots[1] = None;
        assert_eq!(c.spatial_audio(V::default(), 0.).gain[0], 0.4);
        assert_eq!(c.spatial_audio(V::default(), 0.).pan[0], 1.);
        assert_eq!(c.spatial_audio(V(-4., 0., 0.), 0.).gain[0], 0.);
        c.impact_sound(Weapon::Disc, true, V(1., 0., 0.), V::default());
        c.impact_sound(Weapon::Disc, true, V(-8., 0., 0.), V::default());
        c.impact_sound(Weapon::Chain, false, V(-6., 0., 0.), V::default());
        c.tick(DT, &World::empty(), UP, &mut V::default(), UP);
        let mix = c.spatial_audio(V::default(), 0.);
        assert_eq!((mix.pan[11], mix.pan[8]), (1., -1.));
        let gains = mix.gain;
        assert_eq!((gains[11], gains[8], gains[7]), (0.8, 0.4, 0.));
        c.input(false);
        assert_eq!(&c.spatial_audio(V::default(), 0.).gain[7..], &[0.; 11]);
        // A silent hit must leave the existing tail anchored to the first hit.
        c.impact_sound(Weapon::Disc, true, V(-20., 0., 0.), V::default());
        assert_eq!(
            c.spatial_audio(V::default(), std::f32::consts::PI).pan[11],
            -1.
        );
    }

    #[test]
    fn full_projectile_pool_preserves_ammo_and_cooldown() {
        let mut c = Combat::default();
        c.shots.fill(Some(Shot {
            reflected: false,
            owner: None,
            weapon: Weapon::Disc,
            position: UP,
            velocity: UP,
            life: 1.,
        }));
        let ammo = c.status.ammo;
        c.input(true);
        c.fire(&World::empty(), DT, UP, V::default(), UP);
        assert_eq!(c.status.ammo, ammo);
        assert_eq!(c.status.events, 0);
        assert_eq!(c.status.cooldown, 0.);
        c.shots[0] = None;
        c.input(true);
        c.fire(&World::empty(), DT, UP, V::default(), UP);
        assert_eq!(c.status.ammo, ammo - 1);
        assert_eq!(c.status.events, FIRE);
    }

    #[test]
    fn inherited_velocity_and_fire_cycle() {
        let world = World::empty();
        let mut c = Combat::default();
        let mut v = V(10., 0., 0.);
        c.input(true);
        c.tick(DT, &world, UP, &mut v, V(0., 1., 0.));
        assert_eq!(c.status.events, FIRE);
        assert_eq!(c.shots[0].unwrap().velocity, V(5., 90., 0.));
        let mut reloads = 0;
        for _ in 0..218 {
            c.input(true);
            c.tick(DT, &world, UP, &mut v, UP);
            if c.status.events & RELOAD != 0 {
                reloads += 1;
            }
        }
        assert_eq!(reloads, 1);
        assert_eq!(c.status.ammo, 14);
        c.input(true);
        c.tick(DT, &world, UP, &mut v, UP);
        assert_eq!(c.status.ammo, 13);
    }
    #[test]
    fn stops_at_empty_and_expires_old_discs() {
        let world = World::empty();
        let mut c = Combat::default();
        let mut empty = Vec::new();
        for tick in 0..4000 {
            c.input(true);
            c.tick(DT, &world, UP, &mut V::default(), UP);
            if c.status.events & EMPTY != 0 {
                empty.push(tick);
            }
        }
        assert_eq!(c.status.ammo, 0);
        assert_eq!(empty.len(), 6);
        assert!(empty.windows(2).all(|w| w[1] - w[0] == 125));
        assert!(c.shots.iter().all(Option::is_none));
    }
    #[test]
    fn shallow_water_skip_and_steep_impact() {
        let world = World::empty();
        let water = Water {
            x: -10.,
            y: -10.,
            width: 20.,
            height: 20.,
            z: 0.,
            ..Default::default()
        };
        let mut c = Combat::new(water, crate::settings::baseline());
        c.input(true);
        c.tick(DT, &world, UP * 0.02, &mut V::default(), V(0.995, 0., -0.1));
        assert!(c.shots[0].unwrap().velocity.2 > 0.);
        assert_eq!(c.status.events, FIRE);
        let mut c = Combat::new(water, crate::settings::baseline());
        c.input(true);
        c.tick(DT, &world, UP * 0.5, &mut V::default(), UP * (-1.));
        assert_eq!(c.status.events, FIRE | WET_IMPACT);
        assert!(c.shots[0].is_none());
        let mut c = Combat::new(water, crate::settings::baseline());
        c.input(true);
        c.tick(DT, &world, UP * (-1.), &mut V::default(), UP);
        assert_eq!(c.shots[0].unwrap().velocity.2, 50.);
    }

    #[test]
    fn swept_hit_picks_nearest_wall() {
        let mut w = World::empty();
        for x in [4., 2.] {
            w.insert(V(x, -2., 0.), V(x, 2., 0.), V(x, 0., 3.));
        }
        assert_eq!(w.cast(UP, V(8., 0., 0.)), Some(V(2., 0., 1.)));
        assert!(w.cast(UP, V(-8., 0., 0.)).is_none());
    }
    #[test]
    fn weapon_slots_do_not_depend_on_ammo_or_catalogue_order() {
        for (index, weapon) in Weapon::ALL.into_iter().enumerate() {
            assert_eq!(weapon as usize, index);
            assert_eq!(
                Weapon::from_item(&weapon.item().to_ascii_lowercase()),
                Some(weapon)
            );
        }
        let mut combat = Combat {
            weapons: vec![Weapon::Grenade, Weapon::Disc],
            ..Default::default()
        };
        combat.ammo[Weapon::Grenade as usize] = 0;
        assert!(combat.ammo[Weapon::Chain as usize] > 0);
        combat.select(Weapon::Chain);
        assert_eq!(combat.status.weapon, Weapon::Disc);
        combat.select(Weapon::Grenade);
        assert_eq!(combat.status.weapon, Weapon::Grenade);
        assert_eq!(combat.status.ammo, 0);
    }

    #[test]
    fn empty_slot_cannot_fire_and_can_remount_the_previous_image() {
        let mut c = Combat::default();
        let w = c.status.weapon;
        let ammo = c.ammo;
        c.weapons.clear();
        c.unarmed = true;
        c.sync_weapon_hud(true);
        c.input(true);
        c.tick(DT, &World::empty(), UP, &mut V::default(), UP);
        assert_eq!(c.ammo, ammo);
        assert_eq!(c.status.events, 0);
        assert!(c.hud_weapon.is_none());
        c.select(w);
        assert!(c.unarmed);
        c.weapons.push(w);
        c.select(w);
        c.sync_weapon_hud(true);
        assert_eq!(c.hud_weapon, Some(w));
        assert!(!c.unarmed);
    }
    #[test]
    fn switch_waits_for_reload_and_preserves_rounds_and_flying_shots() {
        check_switch(Combat::default());
    }
    fn check_switch(mut c: Combat) {
        let w = World::empty();
        c.input(true);
        c.tick(DT, &w, UP, &mut V::default(), UP);
        c.select(Weapon::Grenade);
        let scripted = c.settings.equipment.is_some();
        if scripted {
            assert_eq!(c.weapon_hud.icon(), Some(5));
            assert_eq!(c.weapon_hud.text, "14");
        }
        for tick in 1..=219 {
            assert_eq!(c.weapon_hud.reticle, scripted.then_some(0));
            assert_eq!(c.status.weapon, Weapon::Disc);
            assert_eq!(c.status.ammo, 14);
            c.input(true);
            c.tick(DT, &w, UP, &mut V::default(), UP);
            assert_eq!(c.status.events & RELOAD != 0, tick == 157);
        }
        assert_eq!(c.status.weapon, Weapon::Grenade);
        assert_eq!(c.weapon_hud.reticle, scripted.then_some(9));
        if scripted {
            assert_eq!(c.weapon_hud.icon(), Some(7));
            assert_eq!(c.weapon_hud.text, "10");
        }
        assert_eq!(c.status.ammo, 10);
        for _ in 0..62 {
            c.input(true);
            c.tick(DT, &w, UP, &mut V::default(), UP);
            assert_eq!(c.status.ammo, 10);
        }
        c.input(true);
        c.tick(DT, &w, UP, &mut V::default(), UP);
        assert_eq!(c.status.ammo, 9);
        assert_eq!(c.shots[0].unwrap().weapon, Weapon::Disc);
        assert_eq!(c.shots[1].unwrap().weapon, Weapon::Grenade);
        c.select(Weapon::Disc);
        assert_eq!(c.status.ammo, 9);
        assert_eq!(c.status.cooldown, 0.9);
        for _ in 0..113 {
            assert_eq!(c.status.weapon, Weapon::Grenade);
            c.input(false);
            c.tick(DT, &w, UP, &mut V::default(), UP);
        }
        assert_eq!(c.status.weapon, Weapon::Disc);
        assert_eq!(c.status.ammo, 14);
        assert_eq!(c.status.cooldown, 0.);
    }

    #[test]
    fn tracer_grows_from_launch_then_caps_at_the_configured_distance() {
        let mut t = TracerSegment::default();
        t.advance(UP * 20., UP * 18., 5.);
        assert_eq!(t.0[6], 20.);
        t.advance(UP * 18., UP * 11., 5.);
        assert_eq!(t.0[6], 16.);
        t.advance(UP * 11., UP * 10.5, 5.);
        assert_eq!(t.0[6], 15.5);
        t.fade(0.04);
        assert_eq!(t.0[3], 0.);
        t.advance(UP * 30., UP * 29., 5.);
        assert_eq!(t.0[6], 30.);
    }

    #[test]
    fn bullet_crosses_water_once_then_stops_at_thin_wall() {
        let mut w = World::empty();
        w.insert(V(-3., -3., -1.), V(3., -3., -1.), V(0., 3., -1.));
        let mut c = Combat::new(
            Water {
                x: -5.,
                y: -5.,
                width: 10.,
                height: 10.,
                z: 0.,
                ..Default::default()
            },
            crate::settings::baseline(),
        );
        c.settings.tracer.length = 15.;
        c.shots[0] = Some(Shot {
            reflected: false,
            owner: None,
            weapon: Weapon::Chain,
            position: UP * (425. * DT),
            velocity: UP * -425.,
            life: 3.,
        });
        for _ in 0..2 {
            c.tick(DT, &w, UP, &mut V::default(), UP);
        }
        assert_eq!(c.shots[0].unwrap().velocity.2, -100.);
        c.tick(DT, &w, UP, &mut V::default(), UP);
        assert!(c.shots[0].is_none());
        assert_eq!(c.status.events, BULLET_HIT);
        let segment = c.tracers[0].0;
        assert!((segment[2] + 1.).abs() < 0.001);
        assert!((segment[6] - 425. * DT).abs() < 0.001);
        assert_eq!(segment[3], 1.);
        for _ in 0..4 {
            c.tick(DT, &w, UP, &mut V::default(), UP);
        }
        assert_eq!(c.tracers[0].0[3], 0.);
        assert_eq!(c.status.health, crate::settings::BASELINE.armour.health);
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn bullet_marks_only_attach_to_static_surfaces() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let config = settings.bullet_impact.as_ref().unwrap();
        assert_eq!(config.decals.len(), 6);
        for (i, d) in config.decals.iter().enumerate() {
            assert_eq!(d.texture, format!("special/bullethole{}", i + 1));
            assert_eq!(d.size, [0.05; 2]);
        }
        let mut world = World::empty();
        world.insert(V(-10., -10., 0.), V(10., -10., 0.), V(0., 15., 0.));
        for (wet, target) in [(false, false), (true, false), (false, true)] {
            let water = if wet {
                Water {
                    x: -10.,
                    y: -10.,
                    z: 4.,
                    width: 20.,
                    height: 20.,
                    ..Default::default()
                }
            } else {
                Water::default()
            };
            let mut c = Combat::new(water, settings.clone());
            if target {
                assert!(c
                    .range
                    .place(&world, &c.settings.damage, V(0., 5., 7.), UP * -1., 0));
            }
            c.shots[0] = Some(Shot {
                reflected: false,
                owner: None,
                weapon: Weapon::Chain,
                position: V(0., 5., 3.),
                velocity: UP * if wet { -100. } else { -425. },
                life: 2.,
            });
            let tick = |c: &mut Combat| c.tick(DT, &world, UP * 10., &mut V::default(), UP);
            for _ in 0..5 {
                tick(&mut c);
                if c.shots[0].is_none() {
                    break;
                }
            }
            assert_eq!(c.status.events, BULLET_HIT);
            assert!(c.status.effects[32..].iter().all(|e| e[3] == 0.));
            assert_eq!(c.range.frame().last_damage > 0., target);
            for _ in 0..13 {
                tick(&mut c);
            }
            let [marks, smoke, sparks] = c.bullet_hits[wet as usize].frame(config, water, wet);
            assert_eq!(marks.len(), usize::from(!target));
            assert!((5..=7).contains(&smoke.len()));
            assert_eq!(sparks.len(), 25);
            assert!(c.bullet_hits[(!wet) as usize]
                .frame(config, water, !wet)
                .iter()
                .all(|batch| batch.is_empty()));
        }
    }

    #[test]
    fn chain_winds_up_fires_repeatedly_and_coasts_down() {
        let w = World::empty();
        let mut c = Combat::default();
        c.select(Weapon::Chain);
        let mut v = V(5., 0., 0.);
        for i in 1..=144 {
            c.input(true);
            c.tick(DT, &w, UP, &mut v, UP);
            assert_eq!(c.status.events & SPIN_UP != 0, i == 63);
            assert_eq!(c.status.events & FIRE != 0, i == 125 || i == 144);
        }
        let relative = c.shots[0].unwrap().velocity - v;
        assert!((relative.length() - 425.).abs() < 0.001);
        assert!(relative.2 > 424.98);
        assert_eq!(c.status.ammo, 98);
        for tick in 1..=19 {
            c.input(false);
            c.tick(DT, &w, UP, &mut v, UP);
            assert_eq!(c.status.events, if tick == 19 { SPIN_DOWN } else { 0 });
        }
        assert!(c.image.spin > 0. && c.image.spin < 1.);
        for _ in 0..126 {
            c.tick(DT, &w, UP, &mut v, UP);
        }
        assert_eq!(c.image.spin, 0.);
        // Half a second accelerating, two rounds at speed (including 2 ms tick rounding) and a second coasting.
        assert!(
            (c.image.spin_time - 1.052).abs() < 0.00001,
            "{}",
            c.image.spin_time
        );
        let stopped = c.image.spin_time;
        c.tick(DT, &w, UP, &mut v, UP);
        assert_eq!(stopped, c.image.spin_time);
        assert_eq!(c.status.ammo, 98);
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn original_tables_switch_spin_and_empty() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        check_switch(Combat::new(Water::default(), settings.clone()));
        let mut c = Combat::new(Water::default(), settings);
        c.select(Weapon::Chain);
        let step = |c: &mut Combat, down| {
            c.input(down);
            c.fire(&World::empty(), DT, UP, V::default(), UP);
            c.status.events
        };
        for i in 1..=80 {
            assert_eq!(step(&mut c, true), if i == 63 { SPIN_UP } else { 0 });
        }
        assert_eq!(step(&mut c, false), SPIN_DOWN);
        // TriggerUp interrupts spinup, but WaitForTimeout locks spindown.
        for _ in 0..123 {
            assert_eq!(step(&mut c, true), 0);
        }
        assert_eq!(step(&mut c, true), SPIN_UP);
        c.ammo[1] = 1;
        c.status.ammo = 1;
        for _ in 0..62 {
            assert_eq!(step(&mut c, true), 0);
        }
        assert_eq!(step(&mut c, true), FIRE);
        assert_eq!(c.status.ammo, 0);
        assert_eq!(c.weapon_hud.text, "0");
        assert!(c.weapon_hud.list().any(|entry| entry == (2, 0)));
        for _ in 0..18 {
            assert_eq!(step(&mut c, true), 0);
        }
        assert_eq!(step(&mut c, true), SPIN_DOWN);
        for _ in 0..62 {
            assert_eq!(step(&mut c, true), 0);
        }
        assert_eq!(step(&mut c, true), EMPTY);
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn simultaneous_weapon_entries_keep_their_own_emitters() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let entries = settings.water_entry.clone().unwrap();
        let water = Water {
            x: -100.,
            y: -100.,
            z: 0.,
            width: 200.,
            height: 200.,
            ..Default::default()
        };
        let mut c = Combat::new(water, settings);
        let mut world = World::empty();
        let tick =
            |c: &mut Combat, world: &World| c.tick(DT, world, UP * 30., &mut V::default(), UP);
        // All three arrive on the first tick. The bullet lands exactly on the plane.
        for (i, (weapon, v)) in [
            (Weapon::Disc, V(80., 0., -10.)),
            (Weapon::Chain, UP * -425.),
            (Weapon::Grenade, UP * -20.),
        ]
        .into_iter()
        .enumerate()
        {
            c.shots[i] = Some(Shot {
                reflected: false,
                weapon,
                owner: None,
                position: UP * (-v.2 * DT),
                velocity: v,
                life: 3.,
            });
        }
        for _ in 0..37 {
            tick(&mut c, &world);
        }
        assert!(c.shots[0].unwrap().velocity.2 > 0.);
        assert_eq!(c.shots[1].unwrap().velocity.2, -100.);
        let [b, d, r, m] = c.splash[0].frame(&entries[0], water);
        assert_eq!((b.len(), d.len(), r.len(), m.len()), (0, 100, 1, 50));
        assert_eq!(r[0][10], 15.);
        let [b, d, r, m] = c.splash[1].frame(&entries[1], water);
        assert_eq!((b.len(), d.len(), r.len(), m.len()), (0, 25, 3, 0));
        assert_eq!(r[0][10], 10.);
        let [b, d, r, m] = c.splash[2].frame(&entries[2], water);
        assert_eq!((d.len(), r.len(), m.len()), (25, 5, 0));
        assert!(b.len() > 50 && b.iter().all(|p| p[2] < 0. && p[3] == 0.5));
        assert_eq!(r[0][10], 15.);
        // After one submerged second the shell continues without new bubbles.
        for _ in 37..160 {
            tick(&mut c, &world);
        }
        let [b, _, _, _] = c.splash[2].frame(&entries[2], water);
        assert!(!b.is_empty() && b.iter().all(|p| p[2] > -31.));
        assert!(c.shots[2].unwrap().position.2 < -40.);
        for _ in 160..410 {
            tick(&mut c, &world);
        }
        for (cloud, entry) in c.splash.iter_mut().zip(entries.iter()) {
            assert!(cloud.frame(entry, water).iter().all(|p| p.is_empty()));
        }
        // A solid hit in front of the water must suppress the splash.
        world.insert(V(-3., -3., 1.), V(3., -3., 1.), V(0., 3., 1.));
        c.shots[1] = Some(Shot {
            reflected: false,
            weapon: Weapon::Chain,
            owner: None,
            position: UP * 2.,
            velocity: UP * -425.,
            life: 3.,
        });
        tick(&mut c, &world);
        assert!(c.shots[1].is_none());
        assert!(c.splash[1].frame(&entries[1], water)[2].is_empty());
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn grenade_impact_uses_surface_and_clips_each_submerged_emitter() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let config = settings.submerged_grenade.as_ref().unwrap();
        let land = settings.land_grenade.as_ref().unwrap();
        assert_eq!(land.debris.count, 8);
        assert_eq!(land.bursts[2].particles.texture, "special/bigspark");
        assert_eq!(config[1].particles.texture, "special/smoke/smoke_001");
        assert_eq!(config[2].particles.texture, "special/underwaterspark");
        assert!(config[2].oriented);
        let mut world = World::empty();
        world.insert(V(-20., -20., 0.), V(20., -20., 0.), V(0., 20., 0.));
        for depth in [-1., 0.5, 20.] {
            let water = Water {
                x: -20.,
                y: -20.,
                width: 40.,
                height: 40.,
                z: depth,
                ..Default::default()
            };
            let mut c = Combat::new(water, settings.clone());
            c.shots[0] = Some(Shot {
                reflected: false,
                owner: None,
                weapon: Weapon::Grenade,
                position: UP * 0.04,
                velocity: UP * -10.,
                life: 2.,
            });
            let tick = |c: &mut Combat| c.tick(DT, &world, UP * 30., &mut V::default(), UP);
            tick(&mut c);
            assert_eq!(
                c.status.events,
                if depth > 0. { WET_GRENADE } else { GRENADE_HIT }
            );
            let gain = c.spatial_audio(UP * 30., 0.).gain;
            let (active, silent) = if depth > 0. { (12, 9) } else { (9, 12) };
            assert!((gain[active] - 120. / 130.).abs() < 1e-4);
            assert_eq!(gain[silent], 0.);
            let impact = c.status.effects[32..].iter().find(|e| e[3] < 0.).unwrap();
            assert_eq!(impact[5], if depth > 0. { 1. } else { 0. });
            // At 104 ms all sparks have spawned and even the shortest still lives.
            for _ in 0..13 {
                tick(&mut c);
            }
            let [dust, smoke, trails, sparks] = c.land_grenade.frame(land);
            if depth < 0. {
                assert_eq!((dust.len(), smoke.len(), sparks.len()), (20, 20, 50));
                // Eight trails with periods from 6 to 8 ms.
                assert!((96..=136).contains(&trails.len()));
            } else {
                assert!([dust, smoke, trails, sparks].iter().all(|p| p.is_empty()));
            }
            for (i, cloud) in c.submerged_grenade.iter_mut().enumerate() {
                let particles = cloud.wet_frame(&config[i], water);
                assert!(particles.iter().all(|p| p[2] < depth));
                if depth > 10. {
                    assert_eq!(particles.len(), [6, 6, 50, 20][i]);
                } else if depth > 0. && i == 3 {
                    // The three-unit bubble offset is already above this water.
                    assert!(particles.is_empty());
                }
                if depth < 0. {
                    assert!(cloud.burst_frame(&config[i]).is_empty());
                }
            }
            for _ in 0..280 {
                tick(&mut c);
            }
            assert!(c.land_grenade.frame(land).iter().all(|p| p.is_empty()));
            for (cloud, burst) in c.submerged_grenade.iter_mut().zip(config.iter()) {
                assert!(cloud.burst_frame(burst).is_empty());
            }
        }
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn mortar_impact_selects_land_or_deep_water_particles() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let config = settings.mortar_bursts.as_ref().unwrap();
        assert_eq!(config[0].particles.sizes, [5., 6., 10., 12.]);
        assert_eq!(config[1].particles.texture, "special/crescent3");
        let mut w = World::empty();
        w.insert(V(-20., -20., 0.), V(0., 20., 0.), V(20., -20., 0.));
        for deep in [false, true] {
            let water = if deep {
                Water {
                    x: -20.,
                    y: -20.,
                    width: 40.,
                    height: 40.,
                    z: 15.,
                    ..Default::default()
                }
            } else {
                Water::default()
            };
            let mut c = Combat::new(water, settings.clone());
            c.shots[0] = Some(Shot {
                reflected: false,
                owner: None,
                weapon: Weapon::Mortar,
                position: UP * 0.04,
                velocity: UP * -10.,
                life: 2.,
            });
            let tick = |c: &mut Combat| {
                c.input(false);
                c.tick(DT, &w, UP * 30., &mut V::default(), UP);
            };
            tick(&mut c);
            assert_eq!(c.status.events, if deep { WET_MORTAR } else { MORTAR_HIT });
            let gains = c.spatial_audio(UP * 30., 0.).gain;
            assert_eq!(
                (gains[10], gains[13]),
                if deep { (0., 1.) } else { (1., 0.) }
            );
            for i in 1..=380 {
                tick(&mut c);
                assert_eq!(c.status.events, 0);
                let [smoke, arcs, bubbles, sparks] = &mut c.mortar_bursts;
                let smoke = smoke.burst_frame(&config[0]);
                let arcs = arcs.burst_frame(&config[1]);
                let bubbles = bubbles.burst_frame(&config[2]);
                let sparks = sparks.burst_frame(&config[3]);
                if !deep {
                    assert!(bubbles.is_empty() && sparks.is_empty());
                }
                if deep && i == 14 {
                    assert_eq!((bubbles.len(), sparks.len()), (22, 50));
                }
                if deep && i == 113 {
                    assert!(bubbles.len() > 170 && sparks.len() < 5);
                }
                if i == 380 {
                    assert!(bubbles.is_empty() && sparks.is_empty());
                }
                if deep || i >= 290 {
                    assert!(smoke.is_empty() && arcs.is_empty());
                } else if i == 64 {
                    assert_eq!((smoke.len(), arcs.len()), (50, 8));
                    assert!(smoke.iter().all(|p| p[2] >= 0. && p[7] > 0. && p[7] <= 0.5));
                    assert!(arcs.iter().all(|p| p[2] > 0. && p[11] == 1.));
                } else if i == 125 {
                    assert!(arcs.is_empty() && !smoke.is_empty());
                    assert!(c.status.effects[32..].iter().all(|e| e[3] == 0.));
                }
            }
        }
    }

    #[test]
    fn mortar_bounces_until_armed_then_hits_on_contact() {
        let mut w = World::empty();
        w.insert(V(-10., -10., 0.), V(0., 10., 0.), V(10., -10., 0.));
        let mut c = Combat::default();
        c.select(Weapon::Mortar);
        for _ in 0..65 {
            c.input(true);
            c.tick(DT, &w, UP, &mut V::default(), UP * -1.);
        }
        let shot = c.shots[0].unwrap();
        assert!((9.2..9.7).contains(&shot.velocity.2));
        assert_eq!(c.status.ammo, 9);
        for tick in 0..260 {
            c.input(false);
            c.tick(DT, &w, UP * 30., &mut V::default(), UP);
            if c.status.events & MORTAR_HIT != 0 {
                assert!((246..=250).contains(&tick));
                assert!(c.shots[0].is_none());
                assert_eq!(
                    c.status.effects[32..]
                        .iter()
                        .filter(|e| e[3] < 0. && e[7] == 3.)
                        .count(),
                    1
                );
                let index = c.status.effects[32..]
                    .iter()
                    .position(|e| e[3] < 0.)
                    .unwrap()
                    + 32;
                assert_eq!(&c.status.effects[index][3..5], &[-0.9, 0.9]);
                for elapsed in 1..=113 {
                    c.input(false);
                    c.tick(DT, &w, UP * 30., &mut V::default(), UP);
                    assert_eq!(c.status.effects[index][3] < 0., elapsed <= 112);
                    assert_eq!(c.status.events & MORTAR_HIT, 0);
                }
                return;
            }
        }
        panic!("mortar failed to detonate");
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn mortar_script_repeats_and_keeps_flying_after_switch() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let mut c = Combat::new(Water::default(), settings);
        let w = World::empty();
        c.select(Weapon::Mortar);
        assert_eq!(c.weapon_hud.reticle, Some(11));
        let mut fires = Vec::new();
        let mut reloads = Vec::new();
        for tick in 1..=414 {
            c.input(true);
            c.tick(DT, &w, UP, &mut V(10., 0., 0.), V(0., 1., 0.));
            if tick == 288 {
                let [recoil, reload] = c.mortar_phases();
                assert_eq!(recoil, 0.);
                assert!((reload - 0.5).abs() < 0.01);
            }
            if c.status.events & FIRE != 0 {
                fires.push(tick);
            }
            if c.status.events & RELOAD != 0 {
                reloads.push(tick);
            }
        }
        assert!((0.009..0.012).contains(&c.mortar_phases()[0]));
        assert_eq!(fires, [63, 413]);
        assert_eq!(reloads, [163]);
        let shot = c.shots[1].unwrap();
        assert_eq!(shot.weapon, Weapon::Mortar);
        assert!((shot.velocity - V(5., 63.7, -0.32)).length() < 1e-5);
        assert_eq!(c.status.ammo, 8);
        let t = c.settings.mortar_trail.as_ref().unwrap();
        assert!(c.mortar_smoke.frame(t).len() > 80);
        assert!(c.smoke.frame(c.settings.trail.as_ref().unwrap()).is_empty());
        c.select(Weapon::Disc);
        for _ in 0..350 {
            c.input(false);
            c.tick(DT, &w, UP, &mut V::default(), UP);
        }
        assert_eq!(c.status.weapon, Weapon::Disc);
        assert_eq!(c.status.ammo, 15);
        assert!(c.shots[1].is_some());
        c.select(Weapon::Mortar);
        assert_eq!(c.status.ammo, 8);
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn disc_jump_trace() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let mut w = World::empty();
        w.insert(V(-20., -20., 0.), V(20., -20., 0.), V(0., 20., 0.));
        // Impact ticks and velocities recorded before migrating self-blasts.
        // Remaining health follows the stock RadiusExplosion falloff.
        for (angle, impact_tick, expected, health) in [
            (0f32, 2, V(0., 0., 16.462963), 0.2274667),
            (0.5, 3, V(-10.452022, 0., 11.283151), 0.2519654),
            (1., 5, V(-10.310805, 0., 3.9043932), 0.35051352),
            (1.25, 8, V(-3.866494, 0., 0.75766313), 0.5108428),
        ] {
            let mut c = Combat::new(Default::default(), settings.clone());
            let mut v = V::default();
            for tick in 0..=impact_tick {
                c.input(tick == 0);
                c.tick(
                    DT,
                    &w,
                    UP * crate::movement::EYE,
                    &mut v,
                    V(angle.sin(), 0., -angle.cos()),
                );
                assert_eq!(c.status.events & IMPACT != 0, tick == impact_tick);
            }
            assert!((v - expected).length() < 0.00001);
            assert!((c.status.health - health).abs() < 0.00001);
        }
    }

    #[test]
    fn grenades_bounce_before_arming_then_explode_even_after_switch() {
        let mut w = World::empty();
        // Reversed winding exercises two-sided surface normals.
        w.insert(V(-10., -10., 0.), V(0., 10., 0.), V(10., -10., 0.));
        let mut c = Combat::default();
        c.select(Weapon::Grenade);
        let mut v = V::default();
        for _ in 0..63 {
            c.input(true);
            c.tick(DT, &w, UP, &mut v, UP * -1.);
        }
        c.select(Weapon::Chain);
        for _ in 0..2 {
            c.input(false);
            c.tick(DT, &w, UP, &mut v, UP);
        }
        let rebound = c.shots[0].unwrap();
        assert!((16.0..17.0).contains(&rebound.velocity.2));
        for _ in 0..250 {
            c.input(false);
            c.tick(DT, &w, UP * 2., &mut v, UP);
            if c.status.events & GRENADE_HIT != 0 {
                break;
            }
        }
        assert_eq!(c.status.events, GRENADE_HIT);
        assert!(c.shots[0].is_none());
        assert!(c.status.health < crate::settings::BASELINE.armour.health && v.2 > 0.);
        assert_eq!(c.status.ammo, 100);
    }
}

#[cfg(test)]
mod target_tests {
    use super::*;
    fn practice(settings: Settings, kinds: &[usize], distance: f32) -> (Combat, World) {
        let mut w = World::empty();
        w.insert(V(-120., -20., 0.), V(120., -20., 0.), V(0., 160., 0.));
        let mut c = Combat::new(Water::default(), settings);
        for (i, &kind) in kinds.iter().enumerate() {
            let x = (i as f32 - (kinds.len() - 1) as f32 * 0.5) * 10.;
            assert!(c
                .range
                .place(&w, &c.settings.damage, V(x, distance, 8.), UP * -1., kind));
        }
        (c, w)
    }

    fn advance(c: &mut Combat, w: &World, ticks: usize) {
        for _ in 0..ticks {
            c.tick(0.008, w, UP * crate::movement::EYE, &mut V::default(), UP);
        }
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn casings_follow_successful_chaingun_shots_without_altering_spread() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let config = settings.casing.clone().unwrap();
        assert_eq!(config.mesh.names, ["skins/weapon_chaingun_ammocasing"]);
        assert_eq!(config.mesh.vertices.len(), 48);
        assert_eq!((config.speed, config.bounces, config.life), (3., 3, 3.));
        let mut disabled = settings.clone();
        disabled.casing = None;
        let (mut a, w) = practice(settings, &[], 0.);
        let mut b = Combat::new(Water::default(), disabled);
        for c in [&mut a, &mut b] {
            c.ammo[Weapon::Chain as usize] = 3;
            c.select(Weapon::Chain);
        }
        let mut fired = 0;
        let mut empty = false;
        for _ in 0..300 {
            for c in [&mut a, &mut b] {
                c.input(true);
                c.tick(
                    0.008,
                    &w,
                    UP * crate::movement::EYE,
                    &mut V::default(),
                    V(0., 1., 0.),
                );
            }
            fired += usize::from(a.status.events & FIRE != 0);
            empty |= a.status.events & EMPTY != 0;
            assert_eq!(a.casings.frame(&config).len(), fired);
            assert_eq!(a.status.effects, b.status.effects);
            assert_eq!(a.status.ammo, b.status.ammo);
            assert_eq!(a.seed, b.seed);
        }
        assert_eq!(fired, 3);
        assert!(empty);
        assert!(b.casings.frame(&config).is_empty());
        advance(&mut a, &w, 150);
        let landed = a.casings.frame(&config);
        assert_eq!(landed.len(), 3);
        for pose in landed {
            assert!((pose[2] - config.radius).abs() < 0.001);
            assert!(pose[10].abs() < 0.001);
        }
        assert!(landed[0][3] < 1.);
        advance(&mut a, &w, 100);
        assert!(a.casings.frame(&config).is_empty());
    }

    #[test]
    fn muzzle_flash_starts_only_on_a_shot_and_expires_between_rounds() {
        for (i, ticks) in [13, 8].into_iter().enumerate() {
            let (mut c, w) = practice(crate::settings::baseline(), &[i], 60.);
            c.toggle_return_fire();
            for _ in 0..160 {
                advance(&mut c, &w, 1);
                if c.shots.iter().any(Option::is_some) {
                    break;
                }
                assert_eq!(c.range.frame().muzzles[0], [0.; 8]);
            }
            let flash = c.range.frame().muzzles[0];
            assert_eq!(flash[3], 1.);
            assert_eq!(flash[4], i as f32);
            assert_eq!(flash[7], 4.);
            advance(&mut c, &w, ticks - 1);
            let strength = c.range.frame().muzzles[0][3];
            assert!(strength > 0. && strength < 0.15);
            advance(&mut c, &w, 1);
            assert_eq!(c.range.frame().muzzles[0], [0.; 8]);
        }
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn grenade_smoke_preserves_trajectory_and_expires_after_impact() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let mut no_smoke = settings.clone();
        no_smoke.trail = None;
        let (mut a, w) = practice(settings, &[], 0.);
        let mut b = Combat::new(Water::default(), no_smoke);
        for c in [&mut a, &mut b] {
            c.select(Weapon::Grenade);
            advance(c, &w, 70);
            c.input(true);
        }
        let mut impact = false;
        for tick in 0..600 {
            for c in [&mut a, &mut b] {
                c.tick(
                    0.008,
                    &w,
                    UP * crate::movement::EYE,
                    &mut V::default(),
                    V(0., 1., 0.),
                );
            }
            assert_eq!(a.status.effects, b.status.effects);
            assert_eq!(a.seed, b.seed);
            if tick == 50 {
                assert!(
                    (18..=42).contains(&a.smoke.frame(a.settings.trail.as_ref().unwrap()).len())
                );
            }
            if a.status.events & GRENADE_HIT != 0 {
                impact = true;
                break;
            }
        }
        assert!(impact);
        advance(&mut a, &w, 120);
        assert!(a.smoke.frame(a.settings.trail.as_ref().unwrap()).is_empty());
    }

    #[test]
    #[ignore = "requires the local installer"]
    fn weapon_audio_follows_ready_fire_reload_switch_and_death() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let sounds = settings.sounds.clone();
        let (mut c, w) = practice(settings, &[], 0.);
        let check = |c: &Combat, file: &str, looping: bool| {
            let sound = &sounds[c.state_sound() as usize - 1];
            assert_eq!(sound.path, format!("audio/fx/weapons/{file}.wav"));
            assert_eq!(sound.looping, looping);
            assert_eq!(sound.volume, 1.);
        };
        check(&c, "spinfusor_idle", true);
        c.input(true);
        advance(&mut c, &w, 1);
        check(&c, "spinfusor_fire", false);
        advance(&mut c, &w, 157);
        check(&c, "spinfusor_reload", false);
        advance(&mut c, &w, 63);
        check(&c, "spinfusor_idle", true);
        c.select(Weapon::Chain);
        check(&c, "chaingun_activate", false);
        advance(&mut c, &w, 65);
        assert_eq!(c.state_sound(), 0);
        for _ in 0..85 {
            c.input(true);
            advance(&mut c, &w, 1);
        }
        check(&c, "chaingun_fire", true);
        advance(&mut c, &w, 21);
        check(&c, "chaingun_spindown", false);
        c.select(Weapon::Disc);
        advance(&mut c, &w, 1);
        check(&c, "blaster_activate", false);
        advance(&mut c, &w, 64);
        check(&c, "spinfusor_idle", true);
        c.damage(100.);
        assert_eq!(c.state_sound(), 0);
    }

    #[test]
    #[ignore = "requires the local installer"]
    fn launcher_pose_follows_shooter_state_and_live_target_order() {
        use crate::shape::launcher::REST;
        let (inv, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let anim = inv.arsenal().unwrap().animation;
        let (mut disc, world) = practice(settings.clone(), &[], 0.);
        advance(&mut disc, &world, 8);
        let ready = disc.launcher_poses(&anim, false)[0];
        assert!(ready[0][2].abs() > 0.3);
        let mounted = disc.launcher_poses(&anim, true)[0];
        let state = disc.settings.graphs[Weapon::Disc as usize].sequence(disc.image);
        assert_eq!(
            mounted[0],
            anim.disc.sample(state, disc.image.loop_time, true)[0]
        );
        assert_ne!(mounted[0], ready[0]);
        assert_eq!(mounted[1], ready[1]);
        disc.input(true);
        advance(&mut disc, &world, 1);
        assert_eq!(disc.launcher_poses(&anim, false)[0][0][7], -1.);
        advance(&mut disc, &world, 187);
        let reload = disc.launcher_poses(&anim, false)[0];
        assert_eq!(reload[0][7], 0.);
        let mounted_reload = disc.launcher_poses(&anim, true)[0];
        assert_ne!(mounted_reload[0], reload[0]);
        assert_eq!(mounted_reload[0][7], 0.);
        assert!((reload[0][2].abs() - 0.707).abs() < 0.02);
        advance(&mut disc, &world, 32);
        assert!(disc.launcher_poses(&anim, false)[0][0][2].abs() < 0.1);
        disc.ammo[0] = 1;
        disc.status.ammo = 1;
        disc.input(true);
        advance(&mut disc, &world, 240);
        assert_eq!(disc.status.ammo, 0);
        assert_eq!(disc.launcher_poses(&anim, false)[0][0][7], -1.);
        let (mut chain, world) = practice(settings.clone(), &[1], 60.);
        chain.select(Weapon::Chain);
        chain.toggle_return_fire();
        for _ in 0..101 {
            chain.input(true);
            advance(&mut chain, &world, 1);
        }
        let turning = chain.launcher_poses(&anim, false);
        assert!(turning[0][0][1].abs() > 0.01);
        assert!(turning[1][0][1].abs() > 0.01);
        assert_eq!(turning[2], REST);
        let (mut c, w) = practice(settings, &[0, 2], 60.);
        c.select(Weapon::Grenade);
        advance(&mut c, &w, 70);
        let idle = c.launcher_poses(&anim, false);
        assert_eq!(idle[0], REST);
        assert_ne!(idle[1], REST);
        assert_eq!(idle[2], REST);
        c.input(true);
        advance(&mut c, &w, 6);
        let fire = c.launcher_poses(&anim, false);
        assert!(fire[0][1][5] < -0.09);
        assert_eq!(fire[2], REST);
        assert_eq!(c.status.ammo, 9);
        advance(&mut c, &w, 75);
        let reload = c.launcher_poses(&anim, false);
        assert!((reload[0][2][7] - 7.).abs() < 0.3);
        assert_eq!(c.status.ammo, 9);
        advance(&mut c, &w, 40);
        assert_eq!(c.launcher_poses(&anim, false)[0], REST);
        c.toggle_return_fire();
        advance(&mut c, &w, 68);
        let poses = c.launcher_poses(&anim, false);
        assert_eq!(poses[1][0][7], -1.);
        assert!(poses[2][1][5] < -0.08);
        for _ in 0..12 {
            c.range.bullet(&c.settings.damage, 0);
        }
        assert_eq!(c.launcher_poses(&anim, false)[1], poses[2]);
        c.toggle_return_fire();
        assert_eq!(c.launcher_poses(&anim, false)[1], REST);
    }

    #[test]
    fn grenade_launch_has_no_muzzle_flash() {
        let (mut c, w) = practice(crate::settings::baseline(), &[2], 60.);
        c.toggle_return_fire();
        for tick in 0..90 {
            advance(&mut c, &w, 1);
            assert_eq!(Weapon::Grenade.muzzle_flash(tick as f32 * 0.008), 0.);
            assert_eq!(c.range.frame().muzzles[0], [0.; 8]);
        }
        assert!(c
            .shots
            .iter()
            .flatten()
            .any(|s| s.weapon == Weapon::Grenade));
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn deployed_sensors_use_their_own_sightline_and_range() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let cfg = settings.sensor_packs[SensorKind::Motion as usize]
            .as_ref()
            .unwrap();
        assert_eq!(
            (cfg.charges, cfg.limit, cfg.reach, cfg.clearance),
            (2, 15, 5., 0.5)
        );
        let hull = cfg.hull.clone();
        let (mut c, mut w) = practice(settings, &[0], 75.);
        c.deployed_network = true;
        c.sensors[SensorKind::Motion as usize].push(sensors::Sensor::new(
            V(10., 0., 0.),
            UP,
            hull.clone(),
        ));
        assert!(c.sensor_contact(&w, UP, 3., true, false).detected);
        assert!(!c.sensor_contact(&w, UP, 3., false, true).detected);
        assert!(!c.sensor_contact(&w, UP, 0., false, false).detected);
        assert!(
            !c.sensor_contact(&w, V(0., 75., 1.), 3., false, false)
                .detected
        );
        w.insert(V(5., -3., 0.), V(5., 3., 0.), V(5., 0., 5.));
        assert!(!c.sensor_contact(&w, UP, 3., false, false).detected);
        c.range.motion_sensors = true;
        c.toggle_return_fire();
        let ammo = c.settings.damage.profiles[0].ammo;
        for _ in 0..200 {
            c.tick(0.008, &w, UP * crate::movement::EYE, &mut V(3., 0., 0.), UP);
        }
        assert_eq!(c.gunners[0].unwrap().ammo, ammo);
        c.sensors[SensorKind::Motion as usize].push(sensors::Sensor::new(
            V(-10., 0., 0.),
            UP,
            hull,
        ));
        for _ in 0..200 {
            c.tick(0.008, &w, UP * crate::movement::EYE, &mut V(3., 0., 0.), UP);
        }
        assert!(c.gunners[0].unwrap().ammo < ammo);
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn jammer_blocks_tracking_and_motion_detects_moving_cloaked_players() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let (mut c, mut w) = practice(settings, &[0], 45.);
        let cfg = &c.settings.sensor_packs[SensorKind::Motion as usize]
            .as_ref()
            .unwrap()
            .detector;
        assert!(cfg.detects(60., 2., true, false));
        assert!(!cfg.detects(60.01, 3., false, false));
        assert!(!cfg.detects(40., 1.99, false, false));
        assert!(!cfg.detects(40., 3., false, true));
        let ammo = c.settings.damage.profiles[0].ammo;
        c.toggle_return_fire();
        c.jamming = true;
        advance(&mut c, &w, 300);
        assert_eq!(c.gunners[0].unwrap().ammo, ammo);
        c.jamming = false;
        c.cloak = Some(0);
        c.range.motion_sensors = true;
        advance(&mut c, &w, 200);
        assert_eq!(c.gunners[0].unwrap().ammo, ammo);
        for _ in 0..150 {
            c.tick(0.008, &w, UP * crate::movement::EYE, &mut V(3., 0., 0.), UP);
            if c.gunners[0].unwrap().ammo < ammo {
                break;
            }
        }
        assert_eq!(c.gunners[0].unwrap().ammo, ammo - 1);
        c.cloak = None;
        c.jamming = true;
        advance(&mut c, &w, 100);
        assert!(c.status.health < 0.66);
        let from = UP;
        let to = V(30., 0., 1.);
        assert!(c.jams(&w, from, to, true));
        assert!(!c.jams(&w, from, to, false));
        assert!(!c.jams(&w, from, V(30.01, 0., 1.), true));
        w.insert(V(10., -5., 0.), V(10., 5., 0.), V(10., 0., 4.));
        assert!(!c.jams(&w, from, to, true));
    }

    #[test]
    fn cloak_breaks_target_lock_but_does_not_remove_incoming_shots() {
        let (mut c, w) = practice(crate::settings::baseline(), &[0], 60.);
        c.toggle_return_fire();
        c.cloak = Some(0);
        advance(&mut c, &w, 300);
        assert_eq!(c.gunners[0].unwrap().ammo, 10);
        assert!(c.shots.iter().all(Option::is_none));
        c.cloak = Some(500);
        for _ in 0..62 {
            advance(&mut c, &w, 1);
            if c.shots.iter().any(Option::is_some) {
                break;
            }
        }
        assert!(c.shots.iter().flatten().any(|s| s.owner == Some(0)));
        c.cloak = Some(0);
        advance(&mut c, &w, 100);
        assert!(c.status.health < 0.66);
        assert_eq!(c.gunners[0].unwrap().ammo, 9);
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn damage_reveal_only_on_surviving_hits_above_the_script_threshold() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        for remove in [false, true] {
            let (mut c, w) = practice(settings.clone(), &[], 0.);
            c.worn_pack = Some(Pack::Cloak);
            c.mount_energy_pack();
            c.toggle_energy_pack();
            assert!(c.concealed());
            c.damage(0.11);
            assert_eq!(c.cloak, Some(500));
            let before = c.energy;
            c.advance_pack(0.25, None);
            assert_eq!(c.energy, before - 3.);
            assert!(!c.concealed());
            if remove {
                c.unmount_energy_pack();
                c.worn_pack = None;
            } else {
                c.energy = 3.;
                c.advance_pack(0.008, None);
                assert!(!c.pack_image.as_ref().unwrap().trigger());
            }
            assert!(c.recloak.events.next().is_none() && c.recloak.handle.is_none());
            advance(&mut c, &w, 70);
            assert_eq!(c.cloak, None);
        }
        // A rejected activation clears the trigger on the same step.
        let mut heavy = Combat::new(Water::default(), settings.clone());
        heavy.player_profile = 2;
        heavy.worn_pack = Some(Pack::Cloak);
        heavy.mount_energy_pack();
        let before = heavy.energy;
        heavy.toggle_energy_pack();
        heavy.advance_pack(0.25, None);
        assert!(!heavy.pack_image.as_ref().unwrap().trigger());
        assert_eq!((heavy.cloak, heavy.energy), (None, before));
        assert_eq!(
            heavy.pack_notice.line,
            "Cloaking available for light armors only."
        );

        let (mut c, w) = practice(settings, &[], 0.);
        c.cloak = Some(0);
        c.damage(0.1);
        assert_eq!(c.cloak, Some(0));
        c.damage(0.11);
        assert_eq!(c.cloak, Some(500));
        advance(&mut c, &w, 62);
        assert_eq!(c.cloak, Some(4));
        c.damage(0.11);
        advance(&mut c, &w, 1);
        assert_eq!(c.cloak, Some(0));
        c.damage(1.);
        assert_eq!(c.cloak, None);
    }

    #[test]
    fn return_fire_is_optional_and_cancels_only_incoming_shots() {
        let (mut c, w) = practice(crate::settings::baseline(), &[0, 0], 90.);
        advance(&mut c, &w, 250);
        assert!(c.shots.iter().all(Option::is_none));
        c.toggle_return_fire();
        advance(&mut c, &w, 80);
        for i in 0..2 {
            assert!(c.shots.iter().flatten().any(|s| s.owner == Some(i)));
            assert_eq!(c.gunners[i].unwrap().ammo, 9);
        }
        assert_eq!(c.status.events & FIRE, 0);
        assert_eq!(c.status.ammo, 15);
        c.input(true);
        advance(&mut c, &w, 1);
        c.toggle_return_fire();
        assert_eq!(c.shots.iter().flatten().count(), 1);
        assert_eq!(c.status.ammo, 14);
        assert_eq!(
            c.status.effects[..32].iter().filter(|s| s[3] > 0.).count(),
            1
        );
        advance(&mut c, &w, 200);
        assert_eq!(c.status.health, 0.66);
        c.clear_targets();
        assert!(c.gunners.iter().all(Option::is_none));
    }

    #[test]
    fn moving_shooter_keeps_its_ammo_and_inherits_velocity() {
        let (mut c, w) = practice(crate::settings::baseline(), &[0], 90.);
        c.range.cycle_motion();
        c.toggle_return_fire();
        advance(&mut c, &w, 80);
        let shot = c.shots.iter().flatten().next().unwrap();
        let (_, origin, v) = c.range.shooter(0).unwrap();
        assert!((v.length() - 2.5).abs() < 0.001);
        // At 90 units the lead from the lane offset is approximately
        // 1.25 units/s opposite the shooter's inherited half velocity.
        assert!(origin.0.abs() > 1.);
        assert!(shot.velocity.0.abs() < 0.05);
        c.toggle_return_fire();
        c.toggle_return_fire();
        advance(&mut c, &w, 20);
        assert_eq!(c.gunners[0].unwrap().ammo, 9);
        assert!(c.shots.iter().all(Option::is_none));
    }

    #[test]
    fn cover_and_dead_targets_prevent_return_fire() {
        let (mut c, mut w) = practice(crate::settings::baseline(), &[1], 15.);
        c.toggle_return_fire();
        w.insert(V(-10., 5., 0.), V(10., 5., 0.), V(0., 5., 10.));
        advance(&mut c, &w, 300);
        assert_eq!(c.gunners[0].unwrap().ammo, 10);
        for _ in 0..4 {
            c.range.bullet(&c.settings.damage, 0);
        }
        assert_eq!(c.range.frame().count, 0);
        advance(&mut c, &World::empty(), 300);
        assert_eq!(c.gunners[0].unwrap().ammo, 10);
    }

    #[test]
    fn target_shots_hit_cover_before_the_player() {
        let (mut c, mut w) = practice(crate::settings::baseline(), &[0], 60.);
        c.toggle_return_fire();
        advance(&mut c, &w, 80);
        assert!(c.shots.iter().flatten().any(|s| s.owner == Some(0)));
        w.insert(V(-10., 2., 0.), V(10., 2., 0.), V(0., 2., 10.));
        advance(&mut c, &w, 100);
        assert_eq!(c.status.health, 0.66);
        assert_ne!(c.status.events & IMPACT, 0);
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn all_three_scripted_target_weapons_damage_the_player() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        for (i, distance) in [30., 20., 60.].into_iter().enumerate() {
            let (mut c, w) = practice(settings.clone(), &[i], distance);
            let initial = c.status;
            c.toggle_return_fire();
            for _ in 0..350 {
                advance(&mut c, &w, 1);
                if c.status.health < initial.health {
                    break;
                }
            }
            assert!(c.status.health < initial.health, "weapon {i}");
            if i == 0 {
                assert!((initial.health - c.status.health - 0.5).abs() < 0.001);
            }
            let gun = c.gunners[0].unwrap();
            assert!(gun.ammo < settings.damage.profiles[i].ammo);
            assert_eq!(c.status.ammo, initial.ammo);
            assert_eq!(c.status.events & FIRE, 0);
            assert_eq!(c.range.frame().instances[0][3], 1.);
        }
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn equipped_practice_projectiles() {
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        for (armour, weapon, ammo) in [
            (2, Weapon::Mortar, 2),
            (1, Weapon::Plasma, 3),
            (0, Weapon::Blaster, 0),
        ] {
            let (mut c, world) = practice(settings.clone(), &[armour], 50.);
            c.range
                .equip_runner(0, armour, Some((weapon, ammo)), None, &settings)
                .unwrap();
            c.resupply_runner(0, true);
            c.toggle_return_fire();
            let before = c.range.power(0).0.level;
            for _ in 0..600 {
                advance(&mut c, &world, 1);
                if c.shots.iter().any(Option::is_some) {
                    break;
                }
            }
            let shot = c
                .shots
                .iter()
                .flatten()
                .next()
                .unwrap_or_else(|| panic!("no shot for {weapon:?}"));
            assert_eq!(shot.weapon, weapon);
            assert_eq!(shot.owner, Some(0));
            if weapon == Weapon::Blaster {
                assert!(c.range.power(0).0.level < before);
            } else {
                assert_eq!(c.gunners[0].unwrap().ammo, ammo - 1);
            }
            if weapon.ballistic() {
                assert!(shot.velocity.2 > 0.);
            }
            assert!(c.range.shot_volume[weapon as usize] > 0., "{weapon:?}");
            assert!(
                settings
                    .sounds
                    .iter()
                    .any(|s| s.weapon == weapon && s.event == FIRE),
                "{weapon:?}"
            );
            let turn = std::f32::consts::FRAC_PI_2;
            assert!(c.spatial_audio(V::default(), turn).report_pan[weapon as usize] < -0.99);
            assert!(c.spatial_audio(V::default(), -turn).report_pan[weapon as usize] > 0.99);
        }
    }
    #[test]
    #[ignore = "requires the local base game installer"]
    fn moving_shots_leave_the_rendered_muzzle_and_respect_partial_cover() {
        let (inv, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let arsenal = inv.arsenal().unwrap();
        let mut models = inv.armour(&settings).unwrap();
        for (a, gun) in models.iter_mut().zip(TARGET_WEAPONS) {
            a.equip(&arsenal, gun);
            a.append_player_weapons(&arsenal);
        }
        let rigs = std::sync::Arc::new(models.map(|model| model.aim));
        // A light runner can buy the chaingun. The new cursor must use the
        // purchased rounds and the grip on this armour, even after firing a disc.
        let (mut runner, world) = practice(settings.clone(), &[0], 50.);
        runner.range.rigs = Some(rigs.clone());
        runner.toggle_return_fire();
        advance(&mut runner, &world, 1);
        assert!(runner.gunners[0].is_some());
        runner
            .range
            .equip_runner(0, 0, Some((Weapon::Chain, 3)), None, &settings)
            .unwrap();
        runner.resupply_runner(0, true);
        for _ in 0..180 {
            advance(&mut runner, &world, 1);
            if runner.gunners[0].is_some_and(|g| g.ammo < 3) {
                break;
            }
        }
        assert_eq!(runner.gunners[0].unwrap().ammo, 2);
        let shot = runner
            .shots
            .iter()
            .flatten()
            .find(|s| s.weapon == Weapon::Chain)
            .unwrap();
        let frame = runner.range.frame();
        let [x, y, z, _, _, _, h, _, _, cos, sin, _] = frame.instances[0];
        let [a, b, d] = rigs[0].player_tip(&frame.poses[0], Weapon::Chain.model_slot());
        let rendered = V(x + cos * a - sin * b, y + sin * a + cos * b, z - h + d);
        assert!((rendered - (shot.position - shot.velocity * 0.008)).length() < 0.0001);
        for i in 0..3 {
            let (mut c, w) = practice(settings.clone(), &[i], 50.);
            c.range.rigs = Some(rigs.clone());
            c.range.cycle_motion();
            c.toggle_return_fire();
            let mut fired = false;
            for _ in 0..180 {
                advance(&mut c, &w, 1);
                if let Some(shot) = c.shots.iter().flatten().next() {
                    let frame = c.range.frame();
                    let [x, y, z, _, _, _, h, _, _, cos, sin, _] = frame.instances[0];
                    assert!(frame.travel[0] > 0.);
                    assert!(sin.abs() > 0.85, "feet should face along the lane");
                    let [a, b, d] = rigs[i].muzzle_point(&frame.poses[0]);
                    let rendered = V(x + cos * a - sin * b, y + sin * a + cos * b, z - h + d);
                    let launch = shot.position - shot.velocity * 0.008;
                    let cases = c.casings.frame(settings.casing.as_ref().unwrap());
                    assert_eq!(cases.len(), usize::from(i == Weapon::Chain as usize));
                    if let [case] = cases {
                        let offset = V(case[0], case[1], case[2]) - launch;
                        let [x, y, z] = settings.casing.as_ref().unwrap().offset;
                        assert!((offset.length() - V(x, y, z).length()).abs() < 0.001);
                    }
                    assert!((rendered - launch).length() < 0.0001);
                    if shot.weapon == Weapon::Grenade {
                        assert_eq!(frame.muzzles[0], [0.; 8]);
                    } else {
                        let [fx, fy, fz, strength, _, angle, ..] = frame.muzzles[0];
                        assert!((rendered - V(fx, fy, fz)).length() < 0.0001);
                        assert_eq!(strength, 1.);
                        assert_eq!(angle != 0., i == Weapon::Chain as usize);
                    }
                    fired = true;
                    break;
                }
            }
            assert!(fired, "target {i}");
            let mut cover = World::empty();
            cover.insert(V(-20., 20., 0.), V(20., 20., 0.), V(0., 20., 10.));
            let before = c.range.frame().instances[0];
            advance(&mut c, &cover, 1);
            let after = c.range.frame();
            assert_ne!(after.poses[0].count, 0);
            assert!((after.instances[0][9] - before[9]).abs() < 0.032);
            if TARGET_WEAPONS[i] == Weapon::Grenade {
                assert_eq!(after.muzzles[0], [0.; 8]);
            } else {
                let [x, y, z, _, _, _, h, _, _, cos, sin, _] = after.instances[0];
                let [a, b, d] = rigs[i].muzzle_point(&after.poses[0]);
                let tip = V(x + cos * a - sin * b, y + sin * a + cos * b, z - h + d);
                let [fx, fy, fz, strength, ..] = after.muzzles[0];
                assert!((tip - V(fx, fy, fz)).length() < 0.0001);
                assert!(strength > 0. && strength < 1.);
            }
            c.toggle_return_fire();
            assert_eq!(c.range.frame().muzzles[0], [0.; 8]);
            advance(&mut c, &w, 1);
            assert_ne!(c.range.frame().poses[0].count, 0);
            advance(&mut c, &w, 110);
            assert_eq!(c.range.frame().poses[0].count, 0);
        }
        let (mut c, mut w) = practice(settings.clone(), &[0], 30.);
        c.range.rigs = Some(rigs);
        c.toggle_return_fire();
        // A sliver of wall beside the chest ray cuts through the weapon.
        w.insert(V(-0.8, 29., 0.), V(-0.03, 29., 0.), V(-0.03, 29., 5.));
        advance(&mut c, &w, 160);
        assert_ne!(c.range.frame().poses[0].count, 0);
        assert_eq!(c.gunners[0].unwrap().ammo, settings.damage.profiles[0].ammo);
    }

    #[test]
    fn blast_on_a_wall_does_not_leak_through_it() {
        let mut w = World::empty();
        w.insert(V(-10., -10., 0.), V(10., -10., 0.), V(0., 15., 0.));
        w.insert(V(-5., 4., 0.), V(5., 4., 0.), V(0., 4., 6.));
        let mut c = Combat::default();
        for y in [3., 5.] {
            assert!(c
                .range
                .place(&w, &c.settings.damage, V(0., y, 7.), UP * -1., 0));
        }
        c.shots[0] = Some(Shot {
            reflected: false,
            owner: None,
            weapon: Weapon::Disc,
            life: 3.,
            position: V(0., 3.6, 1.),
            velocity: V(0., 90., 0.),
        });
        c.tick(0.008, &w, UP, &mut V::default(), UP);
        let frame = c.range.frame();
        assert_eq!(frame.instances[0][3], 0.5);
        assert_eq!(frame.instances[1][3], 1.);
    }

    #[test]
    fn bullets_discs_and_grenades_hit_the_same_volume() {
        let mut w = World::empty();
        w.insert(V(-10., -10., 0.), V(10., -10., 0.), V(0., 15., 0.));
        for (weapon, life, damage) in [
            (Weapon::Chain, 2., 0.25),
            (Weapon::Disc, 4., 0.5),
            (Weapon::Grenade, 8., 0.4),
            (Weapon::Grenade, 10., 0.),
        ] {
            let mut c = Combat::default();
            assert!(c
                .range
                .place(&w, &c.settings.damage, V(0., 5., 7.), UP * -1., 0));
            c.shots[0] = Some(Shot {
                reflected: false,
                owner: None,
                weapon,
                life,
                position: V(0., 4.4, 1.),
                velocity: V(0., if weapon == Weapon::Chain { 425. } else { 47. }, 0.),
            });
            c.tick(0.008, &w, UP, &mut V::default(), UP);
            assert_eq!(c.range.frame().last_damage, damage);
            if damage == 0. {
                assert!(c.shots[0].unwrap().velocity.1 < 0.)
            } else {
                assert!(c.shots[0].is_none());
            }
        }
    }
}

#[test]
fn distinct_water_surfaces() {
    let mut env = crate::Environment {
        water: [0., 0., 4., 1.],
        extent: [5., 5., 0., 0.],
        ..Default::default()
    };
    env.pools[0] = [[10., 0., 2., 1.], [5., 5., 0., 0.], [1., 0., 0., 0.]];
    let w = Water::from_environment(env);
    assert_eq!(w.depth(V(12., 2., 1.5)), 0.5);
    assert_eq!(w.coverage(V(12., 2., 1.), 0.5), 0.5);
    assert_eq!(w.coverage(V(12., 2., 0.), 0.5), 0.);
    assert_eq!(w.depth(V(7., 2., 1.)), 0.);
    let start = V(-4., 2., 5.);
    let delta = V(24., 0., -4.);
    assert_eq!(w.crossing(start, delta), Some(V(2., 2., 4.)));
    assert_eq!(w.crossing(start + delta, delta * -1.), Some(V(14., 2., 2.)));
    assert!(w.crossing(V(7., 2., 10.), V(0., 0., -15.)).is_none());
}

#[test]
#[ignore = "requires local installer"]
fn sanctuary_water_blocks() {
    let inv = crate::Inventory::load(std::path::Path::new(crate::INSTALLER)).unwrap();
    let sky = inv.sky("sanctuary").unwrap();
    let mut water = Water::from_environment(sky.settings);
    water.bottom = sky.liquid_bottom;
    assert_eq!(water.volumes().count(), 10);
    for [x, y, z, w, h, bottom] in water.volumes() {
        let p = V(x + 0.5 * w, y + 0.5 * h, z);
        assert!(water.on_surface(p), "{p:?}");
        assert_eq!(water.crossing(p + V(0., 0., 2.), V(0., 0., -4.)), Some(p));
        assert_eq!(water.coverage(p, 0.5), 0.5);
        assert_eq!(water.coverage(V(p.0, p.1, bottom - 1.), 0.5), 0.);
        assert_eq!(water.depth(p - V(0., 0., 2.)), 2.);
    }
}
