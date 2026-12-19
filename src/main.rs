use std::{env, ffi::CString, io, path::Path};
use tribes::{
    combat::Weapon,
    movement::{DeployError, Input, Simulation},
    Inventory, INSTALLER,
};

#[repr(C)]
struct PlayerFrame {
    eye: [f32; 3],
    speed: f32,
    energy: f32,
    grounded: i32,
    jetting: i32,
    pitch: f32,
    health: f32,
    cooldown: f32,
    respawn: f32,
    ammo: u32,
    events: u32,
    weapon: u32,
    cycle: f32,
    flash_strength: f32,
    effects: [tribes::combat::Effect; 40],
    fragments: *const f32,
    fragment_count: usize,
    casing_instances: *const f32,
    casing_count: usize,
    tracers: [[f32; 8]; 32],
    targets: tribes::TargetFrame,
    smoke: [*const f32; 20 + 5 * 4],
    smoke_count: [usize; 20 + 5 * 4],
    launcher_poses: [[[f32; 8]; 3]; 13],
    mortar_phases: [f32; 2],
    state_sound: u32,
    audio: tribes::combat::SpatialAudio,
    ground_audio: tribes::movement::GroundAudio,
    emitters: *const tribes::EmitterFrame,
    disabled_generators: u32,
    destroyed_generators: u32,
    generator: [f32; 3],
    repair: tribes::movement::RepairFrame,
    repair_motion: [f32; 2],
    station_pose: [[f32; 4]; 5],
    station_fx: *const f32,
    station_count: usize,
    active_repair: u32,
    queued_repair: u32,
    active_loadout: u32,
    queued_loadout: u32,
    station_status: u32,
    station_activated: u32,
    generator_damage_frames: u32,
    generator_hum: [[f32; 2]; 8],
    chase: tribes::movement::ChaseView,
    jamming: u32,
    cloak_active: u32,
    cloaked: u32,
    shield_active: u32,
    shield_flash: f32,
    worn_pack: u32,
    picked_up_pack: u32,
    drop_kind: [u32; 16],
    dropped_count: u32,
    drops: [[f32; 4]; 16],
    deployed_network: u32,
    armour_order: u32,
    sensor_status: [f32; 3],
    sensor_count: [u32; 3],
    ping: u32,
    charges: u32,
    contacts: u32,
    sensors: [[[f32; 12]; 32]; 3],
    deploy_error: *const std::ffi::c_char,
}

// The AppKit view calls this synchronously on its main thread. The simulation
// lives on main's stack until show_terrain returns.
unsafe extern "C" fn move_player(
    sim: *mut std::ffi::c_void,
    out: *mut PlayerFrame,
    seconds: f64,
    yaw: f32,
    forward: f32,
    right: f32,
    buttons: u32,
) -> i32 {
    let sim = unsafe { &mut *sim.cast::<Simulation>() };
    let out = unsafe { &mut *out };
    if buttons & 4 != 0 && !sim.place(out.eye) {
        return 0;
    }
    if buttons & 8 != 0 {
        sim.restore_generators();
        sim.reset();
    }
    if buttons & 32768 != 0 {
        sim.throw_pack(yaw, out.pitch);
    }

    let target = (buttons >> 7) & 3;
    match buttons & (2048 | 1024) {
        3072 => sim.toggle_motion_sensors(),
        2048 => sim.toggle_return_fire(),
        1024 => sim.cycle_target_motion(),
        _ => {}
    }
    if buttons & 512 != 0 {
        sim.clear_targets();
    }
    if target > 0 && !sim.place_target(yaw, out.pitch, target as usize - 1) {
        return 0;
    }
    if buttons >> 24 != 0 {
        // In the station menu the repair key modifies the order.
        let index = (buttons >> 24) as usize - 1;
        sim.order_loadout(index, index == 0 || buttons & 8192 != 0);
    } else if buttons & 8192 != 0 {
        if sim.worn_pack() == Some(tribes::settings::Pack::Inventory)
            || sim
                .worn_pack()
                .and_then(tribes::settings::Pack::sensor)
                .is_some()
        {
            let result = if sim.worn_pack() == Some(tribes::settings::Pack::Inventory) {
                sim.deploy_station(yaw, out.pitch)
            } else {
                sim.deploy_sensor(yaw, out.pitch)
            };
            if let Err(reason) = result {
                out.deploy_error = match reason {
                    DeployError::Limit => c"Deployment limit reached".as_ptr(),
                    DeployError::OutOfReach => c"Aim at a nearby surface".as_ptr(),
                    DeployError::Unavailable => c"Cannot deploy now".as_ptr(),
                    DeployError::Obstructed => c"Choose a clear surface".as_ptr(),
                };
            }
        } else {
            sim.toggle_pack();
        }
    }
    sim.set_station_outage((buttons >> 16) as u8);
    let state = sim.advance(
        seconds,
        Input {
            yaw,
            pitch: out.pitch,
            select: match buttons & (4096 | 96) {
                4096 => Some(Weapon::Mortar),
                32 => Some(Weapon::Disc),
                64 => Some(Weapon::Chain),
                96 => Some(Weapon::Grenade),
                _ => None,
            },
            fire: buttons & 16 != 0,
            forward,
            right,
            jump: buttons & 1 != 0,
            jet: buttons & 2 != 0,
        },
    );
    if buttons & 16384 != 0 {
        out.chase = sim.chase_view(&state, yaw, out.pitch);
    }
    let (active, queued) = sim.loadout_indices();
    // The native view reserves zero for the absence of a transferable pack.
    let (active_cloak, concealed) = sim.cloak_status();
    out.jamming = sim.jamming().into();
    out.cloak_active = active_cloak.into();
    out.cloaked = concealed.into();
    let (active_shield, flash) = sim.shield_status();
    out.shield_active = active_shield.into();
    out.shield_flash = flash;
    out.worn_pack = sim.worn_pack().map_or(0, |kind| kind as u32 + 1);
    out.picked_up_pack = sim.picked_up_pack().into();
    out.deployed_network = sim.deployed_network().into();
    out.armour_order = sim.armour_order() as u32;
    out.sensor_status = sim.sensor_status(yaw, out.pitch);
    out.ping = sim.sensor_ping().into();
    out.charges = sim.sensor_charges();
    out.contacts = sim.sensor_contacts() as u32;
    use tribes::settings::SensorKind;
    for kind in [SensorKind::Motion, SensorKind::Pulse] {
        let sensors = sim.sensors(kind);
        out.sensor_count[kind as usize] = sensors.len() as u32;
        for (slot, sensor) in out.sensors[kind as usize].iter_mut().zip(sensors) {
            *slot = sensor;
        }
    }
    out.dropped_count = 0;
    for (i, (kind, pack)) in sim.dropped_packs().enumerate() {
        out.drop_kind[i] = kind as u32 + 1;
        out.drops[i] = pack;
        out.dropped_count += 1;
    }
    let (current_repair, next_repair) = sim.repair_orders();
    out.active_repair = current_repair.into();
    out.queued_repair = next_repair.into();
    out.active_loadout = active as u32;
    out.queued_loadout = queued as u32;
    let (pose, fx) = sim.station_frame();
    out.station_pose = pose;
    out.station_fx = fx.as_ptr().cast();
    out.station_count = fx.len();
    let (service, activated) = sim.station_status();
    out.station_status = service;
    out.station_activated = if activated && sim.field_active() {
        2
    } else {
        activated.into()
    };
    let stations = sim.field_stations();
    out.sensor_count[2] = stations.len() as u32;
    for (slot, p) in out.sensors[2].iter_mut().zip(stations) {
        *slot = p;
    }
    let fragments = sim.generator_fragments();
    out.fragments = fragments.as_ptr().cast();
    out.fragment_count = fragments.len();
    let casings = sim.casings();
    out.casing_instances = casings.as_ptr().cast();
    out.casing_count = casings.len();
    out.tracers = sim.tracers();
    out.targets = sim.targets();
    out.destroyed_generators = sim.destroyed_generators();
    (out.disabled_generators, out.generator) = sim.generator_status();
    out.launcher_poses = sim.launcher_poses(&out.chase);
    out.mortar_phases = sim.mortar_phases();
    out.state_sound = sim.state_sound();
    out.audio = sim.spatial_audio(state.eye, yaw);
    out.generator_damage_frames = sim.generator_damage_frames();
    out.generator_hum = sim.generator_hum(state.eye, yaw);
    out.ground_audio = sim.ground_audio();
    out.emitters = sim.emitter_frames().as_ptr();
    // AppKit copies the instances to Metal before the next synchronous update.
    let smoke = sim.grenade_smoke();
    out.smoke[0] = smoke.as_ptr().cast();
    out.smoke_count[0] = smoke.len();
    let smoke = sim.mortar_smoke();
    out.smoke[1] = smoke.as_ptr().cast();
    out.smoke_count[1] = smoke.len();
    for (i, cloud) in sim.mortar_bursts().into_iter().enumerate() {
        out.smoke[i + 2] = cloud.as_ptr().cast();
        out.smoke_count[i + 2] = cloud.len();
    }
    for (i, cloud) in sim.submerged_grenade().into_iter().enumerate() {
        out.smoke[6 + i] = cloud.as_ptr().cast();
        out.smoke_count[6 + i] = cloud.len();
    }
    for (i, cloud) in sim.land_grenade().into_iter().enumerate() {
        out.smoke[10 + i] = cloud.as_ptr().cast();
        out.smoke_count[10 + i] = cloud.len();
    }
    for wet in [false, true] {
        for (i, cloud) in sim.bullet_hits(wet).into_iter().enumerate() {
            let index = 14 + 3 * usize::from(wet) + i;
            out.smoke[index] = cloud.as_ptr().cast();
            out.smoke_count[index] = cloud.len();
        }
    }
    for weapon in [Weapon::Disc, Weapon::Chain, Weapon::Grenade, Weapon::Mortar] {
        for (i, cloud) in sim.splash(weapon).into_iter().enumerate() {
            let index = 20 + 4 * weapon as usize + i;
            out.smoke[index] = cloud.as_ptr().cast();
            out.smoke_count[index] = cloud.len();
        }
    }
    for (i, cloud) in sim.player_splash().into_iter().enumerate() {
        out.smoke[36 + i] = cloud.as_ptr().cast();
        out.smoke_count[36 + i] = cloud.len();
    }
    let combat = state.combat;
    out.health = combat.health / sim.max_health();
    out.ammo = combat.ammo;
    out.events = combat.events;
    out.cooldown = combat.cooldown;
    out.respawn = combat.respawn;
    out.weapon = combat.weapon as u32;
    out.cycle = sim.weapon_cycle();
    out.flash_strength = combat.weapon.muzzle_flash(out.cycle - out.cooldown);
    out.repair_motion = sim.repair_motion();
    out.repair = sim.repair_frame().unwrap_or_default();
    if sim.repair_frame().is_some() {
        out.weapon = 4;
        out.flash_strength = 0.;
        out.state_sound = 0;
    }
    out.effects = combat.effects;
    out.eye = state.eye;
    out.speed = state.velocity[0].hypot(state.velocity[1]);
    out.energy = state.energy / sim.max_energy();
    out.grounded = state.grounded.into();
    out.jetting = state.jetting.into();
    1
}

#[repr(C)]
struct Asset {
    bytes: *const u8,
    len: usize,
    volume: f32,
    looping: u32,
    event: u32,
    weapon: u32,
}

#[repr(C)]
struct ArmourBuffers {
    vertices: *const f32,
    count: usize,
    poses: *const f32,
    nodes: usize,
    frames: usize,
    pixels: *const u8,
    duration: f32,
    stride: f32,
    root_frames: usize,
    body_count: usize,
    target_count: usize,
}

#[repr(C)]
struct ShellBuffers {
    grenade: *const f32,
    grenade_count: usize,
    rotation: *const f32,
    key_count: usize,
    grenade_pixels: *const u8,
    layer_count: usize,
    spin_duration: f32,
}
#[repr(C)]
struct LoadoutInfo {
    name: *const std::ffi::c_char,
    armour: *const std::ffi::c_char,
    omitted: *const std::ffi::c_char,
    ammo: [u32; 4],
    base_ammo: [u32; 4],
    allows_repair: u32,
    pack_kind: u32,
    pack_name: *const std::ffi::c_char,
    pack: [u32; 2],
}
#[repr(C)]
struct Buildings {
    loadouts: *const LoadoutInfo,
    loadout_count: usize,
    vertices: *const f32,
    count: usize,
    structures: usize,
    pixels: *const u8,
    layers: usize,
    lightmaps: *const u8,
    lightmap_count: usize,
    generators: *const [f32; 4],
    generator_count: usize,
    power_keys: *const f32,
    power_key_count: usize,
    power_lights: *const f32,
    power_light_count: usize,
    marks: *const f32,
    mark_count: usize,
    station_lights: *const u8,
    station_light_count: usize,
    power_duration: f32,
    alarm_modes: u32,
    holes: *const u8,
    environment: *const tribes::Environment,
    sky: *const u8,
    sky_layers: usize,
    armour: [ArmourBuffers; 3],
    weapon: *const f32,
    weapon_starts: [usize; 6],
    repair_params: [f32; 8],
    weapon_pixels: *const u8,
    weapon_layers: usize,
    repair_pack: [u32; 2],
    sensor_model: [[u32; 2]; 3],
    loader: *const f32,
    loader_count: usize,
    shells: [ShellBuffers; 2],
    grenade_life: f32,
    debris_vertices: *const f32,
    debris_vertex_count: usize,
    debris_pixels: *const u8,
    debris_layers: usize,
    debris_pieces: usize,
    casing_vertices: *const f32,
    casing_vertex_count: usize,
    casing_pixels: *const u8,
    tracer: tribes::settings::Tracer,
    tracer_pixels: *const u8,
    wave: [tribes::settings::Wave; 2],
    start_eye: [f32; 3],
    start_yaw: f32,
    assets: *const Asset,
    asset_count: usize,
    ambient_count: usize,
    emitter_count: usize,
    water_effect: f32,
    indoor_audio: u32,
    rain_count: u32,
    rain_params: [[f32; 4]; 4],
    rain_pixels: *const u8,
    roofs: *const f32,
    simulation: *mut std::ffi::c_void,
    update: unsafe extern "C" fn(
        *mut std::ffi::c_void,
        *mut PlayerFrame,
        f64,
        f32,
        f32,
        f32,
        u32,
    ) -> i32,
}

extern "C" {
    fn show_terrain(
        buildings: *const Buildings,
        heights: *const f32,
        weights: *const u8,
        tiles: *const u8,
        landmarks: *const f32,
        count: usize,
        origin: *const f32,
        spacing: f32,
        shader: *const std::ffi::c_char,
        title: *const std::ffi::c_char,
    ) -> i32;
}

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let (map, deep_water) = match args.as_slice() {
        [cmd] if cmd == "inventory" => (None, false),
        [cmd] if cmd == "view" => (Some("raindance"), false),
        [cmd, map] if cmd == "view" => (Some(map.as_str()), false),
        [cmd, map, flag] if cmd == "view" && map == "raindance" && flag == "--deep-water" => {
            (Some(map.as_str()), true)
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                concat!(
                    "usage: tribes inventory | tribes view [raindance|titan|archipelago|dangerouscrossing]",
                    " | tribes view raindance --deep-water"
                ),
            ))
        }
    };
    let (inv, settings) = if map.is_some() {
        let (inv, settings) = Inventory::load_game(Path::new(INSTALLER))?;
        (inv, Some(settings))
    } else {
        (Inventory::load(Path::new(INSTALLER))?, None)
    };
    println!(
        "{} streams, {} archives, {} entries",
        inv.streams, inv.archives, inv.entries
    );
    if let (Some(map), Some(settings)) = (map, settings) {
        let t = inv.terrain(map)?;
        let mut sky = inv.sky(map)?;
        if deep_water {
            // The normal river is shallower than MortarShot.depthTolerance.
            sky.settings.water[2] += 16.;
            println!("Deep-water preview. Raindance river raised 16 units in memory.");
        }
        println!(
            "{} sky layers, fog {}–{}, water opacity {}",
            sky.paths.len(),
            sky.settings.fog[3],
            sky.settings.direction[3],
            sky.settings.water[3]
        );
        let tiles = inv.tiles(&t.materials)?;
        println!(
            "Layers {:?}, detail {}, {} landmarks",
            t.materials.names,
            t.materials.detail,
            t.landmarks.len()
        );
        let mut mesh = inv.interiors(&t.instances)?;
        let (pads, plants): (Vec<_>, Vec<_>) = t
            .shapes
            .iter()
            .partition(|s| s.file.starts_with("vehicle_pad"));
        inv.append_shapes(&mut mesh, pads)?;
        inv.append_generators(&mut mesh, &t, &settings)?;
        inv.append_stations(&mut mesh, &t, &settings)?;
        let structures = mesh.vertices.len();
        let rain = inv.rain(&t, &settings, &mesh)?;
        let grenade = inv.grenade_model(&settings)?;
        let mortar = inv.mortar_model(&settings)?;
        let (debris, debris_pieces) = settings.debris_mesh()?;
        let casing = settings.casing_mesh()?;
        let tracer = settings.tracer;
        let tracer_pixels = inv.tracer_tiles(&settings)?;
        let wave = settings.mortar_wave;
        let mut armour = inv.armour(&settings)?;
        let mut clips = tribes::player_assets(&inv, &settings)?;
        let sounds = settings.sounds.clone();
        let water_effect = settings.water_effect(&sky);
        let alarm_modes = settings.alarm_modes;
        let mut arsenal = inv.arsenal()?;
        let repair_params = inv.append_repair(&mut arsenal, &settings)?;
        for (target, gun) in armour.iter_mut().zip(tribes::combat::TARGET_WEAPONS) {
            target.equip(&arsenal, gun);
            target.append_player_weapons(&arsenal);
        }
        let packs = inv.append_packs(&mut armour, &mut arsenal, &settings)?;
        // The backing strings live through the synchronous AppKit event loop.
        let labels: Vec<_> = settings
            .loadouts()
            .iter()
            .map(|kit| {
                [&kit.name, &kit.class, &kit.omitted, &kit.pack_name]
                    .map(|s| CString::new(s.as_str()).expect("validated loadout label"))
            })
            .collect();
        let loadouts: Vec<_> = settings
            .loadouts()
            .iter()
            .zip(&labels)
            .zip(packs.kits.iter().copied())
            .map(|((kit, text), pack)| LoadoutInfo {
                pack,
                pack_name: text[3].as_ptr(),
                name: text[0].as_ptr(),
                armour: text[1].as_ptr(),
                omitted: text[2].as_ptr(),
                ammo: kit.ammo,
                base_ammo: kit.base_ammo,
                allows_repair: kit.allows_repair.into(),
                pack_kind: kit.pack.map_or(0, |p| p as u32 + 1),
            })
            .collect();
        let mut simulation = Simulation::new(&t, &mesh, settings);
        inv.append_shapes(&mut mesh, plants)?;
        println!(
            "{} interiors, {} static shapes, {} triangles, {} textures",
            t.instances.len(),
            t.shapes.len(),
            mesh.vertices.len() / 3,
            mesh.names.len()
        );
        simulation.set_sensor_animation(&packs);
        simulation.set_target_armour(&armour);
        simulation.set_launcher_animation(&arsenal);
        let weapon = arsenal.mesh;
        let mut weapon_starts = [0; 6];
        weapon_starts[..5].copy_from_slice(&arsenal.starts);
        weapon_starts[5] = weapon.vertices.len();
        simulation.set_water(sky.settings);
        // Keep image-state sound indices independent of mission ambience.
        let asset_count = clips.len();
        for path in simulation.ambient_paths() {
            clips.push(inv.asset(path)?);
        }
        for path in simulation.emitter_paths() {
            clips.push(inv.asset(path)?);
        }
        let media = clips
            .into_iter()
            .map(tribes::audio::playable)
            .collect::<io::Result<Vec<_>>>()?;
        let assets: Vec<_> = media
            .iter()
            .enumerate()
            .map(|(i, data)| {
                let sound = i
                    .checked_sub(asset_count - sounds.len())
                    .and_then(|idx| sounds.get(idx));
                Asset {
                    bytes: data.as_ptr(),
                    len: data.len(),
                    volume: sound.map_or(1., |s| s.volume),
                    looping: sound.is_some_and(|s| s.looping).into(),
                    event: sound.map_or(0, |s| s.event),
                    weapon: sound.map_or(0, |s| s.weapon as u32),
                }
            })
            .collect();
        let buildings = Buildings {
            loadouts: loadouts.as_ptr(),
            loadout_count: loadouts.len(),
            armour: armour.each_ref().map(|a| ArmourBuffers {
                vertices: a.vertices.as_ptr().cast(),
                count: a.vertices.len(),
                poses: a.poses.as_ptr().cast(),
                nodes: a.nodes,
                frames: a.poses.len() / a.nodes,
                pixels: a.pixels.as_ptr(),
                duration: a.duration,
                stride: a.stride,
                root_frames: a.root_frames,
                body_count: a.vertices.iter().take_while(|v| v[10] == 0.).count(),
                target_count: a.vertices.len() - weapon.vertices.len() - packs.vertex_count,
            }),
            weapon: weapon.vertices.as_ptr().cast(),
            weapon_starts,
            repair_params,
            weapon_pixels: weapon.tiles.as_ptr(),
            weapon_layers: weapon.tiles.len() / (256 * 256 * 4),
            repair_pack: packs.repair,
            sensor_model: packs.sensors,
            loader: arsenal.loader.as_ptr().cast(),
            loader_count: arsenal.loader.len(),
            shells: [&grenade, &mortar].map(|grenade| ShellBuffers {
                grenade: grenade.vertices.as_ptr().cast(),
                grenade_count: grenade.vertices.len(),
                rotation: grenade.rotation.as_ptr().cast(),
                key_count: grenade.rotation.len(),
                grenade_pixels: grenade.pixels.as_ptr(),
                layer_count: grenade.pixels.len() / (256 * 256 * 4),
                spin_duration: grenade.duration,
            }),
            grenade_life: tribes::combat::GRENADE_LIFE,
            debris_vertices: debris.vertices.as_ptr().cast(),
            debris_vertex_count: debris.vertices.len(),
            debris_pixels: debris.tiles.as_ptr(),
            debris_layers: debris.names.len(),
            debris_pieces,
            casing_vertices: casing.vertices.as_ptr().cast(),
            casing_vertex_count: casing.vertices.len(),
            casing_pixels: casing.tiles.as_ptr(),
            tracer,
            tracer_pixels: tracer_pixels.as_ptr(),
            wave,
            start_eye: t.start_eye,
            start_yaw: t.start_yaw,
            assets: assets.as_ptr(),
            asset_count,
            ambient_count: simulation.ambient_paths().len(),
            emitter_count: simulation.emitter_frames().len(),
            water_effect,
            indoor_audio: simulation.has_rooms().into(),
            rain_count: rain.as_ref().map_or(0, |r| r.count),
            rain_params: rain.as_ref().map_or_default(|r| r.params),
            rain_pixels: rain
                .as_ref()
                .map_or(std::ptr::null(), |r| r.pixels.as_ptr()),
            roofs: rain.as_ref().map_or(std::ptr::null(), |r| r.roofs.as_ptr()),
            vertices: mesh.vertices.as_ptr().cast(),
            count: mesh.vertices.len(),
            structures,
            pixels: mesh.tiles.as_ptr(),
            layers: mesh.names.len(),
            generators: t.generators.as_ptr(),
            generator_count: t.generators.len(),
            power_keys: mesh.power_keys.as_ptr().cast(),
            power_key_count: mesh.power_keys.len(),
            power_lights: mesh.power_lights.as_ptr().cast(),
            power_light_count: mesh.power_lights.len(),
            marks: mesh.generator_marks.as_ptr().cast(),
            mark_count: mesh.generator_marks.len(),
            station_lights: mesh.station_lights.as_ptr(),
            station_light_count: mesh.station_lights.len(),
            power_duration: mesh.power_duration,
            alarm_modes,
            lightmaps: mesh.lightmaps.as_ptr(),
            lightmap_count: mesh.lightmaps.len() / (256 * 256 * 4),
            holes: t.holes.as_ptr(),
            environment: &sky.settings,
            sky: sky.pixels.as_ptr(),
            sky_layers: sky.paths.len(),
            simulation: std::ptr::from_mut(&mut simulation).cast(),
            update: move_player,
        };
        let shader = CString::new(include_str!("../native/terrain.metal")).unwrap();
        let title = CString::new(format!(
            "Tribes  •  {map}    |    P player · WASD · Q/E · drag to look · L labels · B buildings · I lighting · O power · V plants · G fog · F uncap · R reset · Esc exit"
        ))
        .unwrap();
        // The native view copies all 256² samples and the origin on the main thread.
        assert_eq!(t.heights.len(), 65536);
        assert_eq!(t.materials.weights.len(), 65536);
        let result = unsafe {
            show_terrain(
                &buildings,
                t.heights.as_ptr(),
                t.materials.weights.as_ptr().cast(),
                tiles.as_ptr(),
                t.landmarks.as_ptr().cast(),
                t.landmarks.len(),
                t.origin.as_ptr(),
                t.spacing,
                shader.as_ptr(),
                title.as_ptr(),
            )
        };
        match result {
            0 => (),
            1 => return Err(io::Error::other("No Metal device available. Run the viewer in a macOS desktop session with GPU access.")),
            _ => return Err(io::Error::other("Metal pipeline initialization failed. Check the shader diagnostics above.")),
        }
    } else {
        for (extension, count) in inv.counts {
            println!("{extension:>8} {count:5}");
        }
    }
    Ok(())
}
