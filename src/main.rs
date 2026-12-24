use std::{env, ffi::CString, io, path::Path};
use tribes::{
    combat::Weapon,
    movement::{CtfTeam, DeployError, Input, Simulation},
    Inventory, INSTALLER,
};

mod duel;
use std::ffi::c_void;
use tribes::script::ctf::voice::{Response, VoiceMenu};
use tribes::script::inventory::{Input as MenuInput, Screen};

// Synchronous AppKit events on the same thread as move_player. Copy into
// AppKit's bitmap before returning so redraws cannot retain borrowed pixels.
unsafe extern "C" fn inventory_event(
    menu: *mut c_void,
    desktop: *mut c_void,
    kind: u32,
    x: i32,
    y: i32,
    pixels: *mut u8,
    audio: *mut u32,
) -> i32 {
    let menu = unsafe { &mut *menu.cast::<Screen>() };
    let desktop = unsafe { &mut *desktop.cast::<Desktop>() };
    let point = [x as usize, y as usize];
    let event = match kind {
        0 => MenuInput::Open(
            x as usize,
            match desktop {
                Desktop::Single(s) => s.inventory_team(),
                Desktop::Pair(_) => 1,
            },
        ),
        1 => MenuInput::Hover(point),
        2 => MenuInput::Click(point),
        3 => MenuInput::Move(x as isize),
        4 => MenuInput::Scroll(x as isize),
        5 => MenuInput::Key(char::from_u32(x as u32).unwrap_or_default()),
        6 => MenuInput::Accept,
        7 => MenuInput::Escape,
        8 => MenuInput::Dismiss,
        _ => return -1,
    };
    let before = menu.revision();
    let result = menu.input(event);
    unsafe {
        *audio = menu.take_audio();
    }
    match result {
        Ok(true) => {
            if kind != 8 {
                if let Desktop::Single(sim) = desktop {
                    sim.queue_inventory(menu);
                }
            }
            return menu.index() as i32;
        }
        Ok(false) => {}
        Err(e) => {
            eprintln!("Inventory: {e}");
            return -1;
        }
    }
    if kind == 0 || before != menu.revision() {
        unsafe {
            std::ptr::copy_nonoverlapping(menu.pixels().as_ptr(), pixels, menu.pixels().len());
        }
        return 0;
    }
    -2
}

enum Desktop {
    Single(Box<Simulation>),
    Pair(Box<duel::Pair>),
}
#[repr(C)]
struct PlayerFrame {
    eye: [f32; 3],
    pilot: u32,
    pilot_look: [f32; 2],
    pilot_right: [f32; 3],
    remote: u32,
    remote_view: [f32; 6],
    look: [f32; 2],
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
    unarmed: u32,
    cycle: f32,
    flash_strength: f32,
    effects: [tribes::combat::Effect; 40],
    fragments: *const f32,
    fragment_count: usize,
    casing_instances: *const f32,
    casing_count: usize,
    tracers: [[f32; 8]; 51],
    targets: tribes::TargetFrame,
    smoke: [*const f32; 20 + 8 * 4 + 4 + 7 + 2 + 2 + 2],
    smoke_count: [usize; 20 + 8 * 4 + 4 + 7 + 2 + 2 + 2],
    launcher_poses: [[[f32; 8]; 3]; 13],
    mortar_phases: [f32; 2],
    state_sound: u32,
    weapon_key: u32,
    elf_sound: u32,
    elf_energy: f32,
    target_range: f32,
    missile_status: u32,
    client_tones: u32,
    flare_audio: [f32; 4],
    flare_voice: u32,
    deployment: [[f32; 8]; 120],
    nexus_layers: [u32; 4],
    hidden_pickups: [u32; 8],
    vehicle_voices: [u32; 4],
    vehicle_mix: [[f32; 2]; 4],
    flight_voices: [u32; 5],
    flight_mix: [[f32; 2]; 5],
    whiteout: f32,
    damage_flash: f32,
    flash_voice: u32,
    flash_audio: [f32; 2],
    hand_count: u32,
    hand_items: [[f32; 8]; 32],
    concussion_count: u32,
    concussion_waves: [[f32; 4]; 32],
    turret_count: u32,
    turret_waves: [[f32; 4]; 32],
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
    station_light_words: u32,
    station_lights: [u32; 512],
    joint_damage: [u8; 120],
    pad_damage: [u8; 4096],
    alarm_words: u32,
    interior_alarms: [u32; 256],
    generator_damage_frames: u32,
    generator_hum: [[f32; 2]; 8],
    chase: tribes::movement::ChaseView,
    jamming: u32,
    cloak_active: u32,
    cloaked: u32,
    shield_active: u32,
    shield_flash: f32,
    worn_pack: u32,
    pack_icon: u32,

    weapon_panel: tribes::movement::WeaponPanel,
    inventory_panel: tribes::movement::WeaponPanel,
    backpack_panel: tribes::movement::BackpackPanel,
    aim_rect: [u32; 4],
    aim_pixels: *const u8,
    deploy_indicator: [f32; 6],
    pack_down: u32,
    picked_up_pack: u32,
    throw_sound: u32,
    drop_kind: [u32; 32],
    dropped_count: u32,
    drops: [[f32; 4]; 32],
    drop_yaw: [f32; 32],
    deployed_network: u32,
    armour_order: u32,
    sensor_status: [f32; 3],
    camera_voice: u32,
    camera_audio: [f32; 2],
    camera_count: u32,
    cameras: [[f32; 12]; 64],
    satchel_linked: u32,
    satchel: [f32; 12],
    mine_count: u32,
    mines: [[f32; 12]; 32],
    beacon_count: u32,
    beacons: [[f32; 12]; 64],
    beacon_hud: [u32; 64],
    sentry_count: [u32; 4],
    sentry_pose: [[[f32; 8]; 128]; 4],
    sentries: [[[f32; 12]; 64]; 4],
    sensor_count: [u32; 3],
    ping: u32,
    charges: u32,
    contacts: u32,
    sensors: [[[f32; 12]; 32]; 3],
    ctf_voice: *const u8,
    ctf_voice_len: usize,
    ctf_mix: [f32; 2],
    hud_sound: *const u8,
    hud_sound_len: usize,
    hud_line: [u8; 256],
    chat_action: u32,
    chat_key: u32,
    team_chat_key: u32,
    chat_editing: u32,
    viewport_width: u32,
    chat_rect: [u32; 4],
    chat_pixels: *const u8,
    flag_gauge: [f32; 5],
    spawn_look: [f32; 2],
    cluster_rect: [u32; 4],
    cluster_pixels: *const u8,
    clock_rect: [u32; 4],
    clock_pixels: *const u8,
    objective_rect: [u32; 4],
    objective_pixels: *const u8,
    score_pixels: *const u8,
    continue_button: [u32; 4],
    button_sound: *const u8,
    button_sound_len: usize,
    button_volume: f32,
    debrief_click: [u32; 3],
    message_key: [u16; 16],
    debrief_scroll: [i32; 3],
    objectives: [tribes::script::ctf::Objective; 4],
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
    menu_open: u32,
) -> i32 {
    let out = unsafe { &mut *out };
    let sim = match unsafe { &mut *sim.cast::<Desktop>() } {
        Desktop::Single(sim) => sim,
        Desktop::Pair(pair) => {
            return pair.update(
                out,
                seconds,
                Input {
                    yaw,
                    pitch: out.pitch,
                    forward,
                    right,
                    ..Default::default()
                },
                buttons,
            )
        }
    };
    if buttons & 4 != 0 && !sim.place(out.eye) {
        return 0;
    }
    if buttons & 8 != 0 {
        sim.restore_generators();
        sim.reset();
    }
    let mut buttons = buttons;
    if sim.pilot_view().is_some() {
        sim.pilot_look(out.look);
        out.look = [0.; 2];
        out.weapon_key = 0;
        buttons &= !(32768 | 8192);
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
    if target > 0
        && !sim.place_practice_actor(yaw, out.pitch, target as usize - 1, buttons & 32 != 0)
    {
        return 0;
    }
    if out.pack_down == 0 && (buttons & 8192 == 0 || buttons >> 24 != 0) {
        sim.cancel_deployment();
    }
    let mut unavailable = false;
    if buttons >> 24 != 0 {
        // In the station menu the repair key modifies the order.
        let index = (buttons >> 24) as usize - 1;
        sim.order_loadout(index, index == 0 || buttons & 8192 != 0);
    } else if buttons & 8192 != 0 {
        unavailable =
            sim.pack_key(out.pack_down != 0, yaw, out.pitch) == Err(DeployError::Unavailable);
    }
    sim.set_station_outage((buttons >> 16) as u8);
    if let Err(e) = sim.set_hud_menu(menu_open != 0) {
        eprintln!("HUD menu: {e}");
    }
    let [cx, cy, action] = out.debrief_click;
    if cx > 0 && cy > 0 {
        let point = [cx as usize - 1, cy as usize - 1];
        if action == 2 {
            sim.debrief_hover(point);
        } else if let Err(e) = sim.debrief_pointer(point, action == 1) {
            eprintln!("Debrief click failed {e}");
        }
    }
    if out.message_key[0] != 0 {
        let units = out
            .message_key
            .split(|u| *u == 0)
            .next()
            .unwrap_or_default();
        if let Err(e) = sim.message_key(&String::from_utf16_lossy(units)) {
            eprintln!("Message input failed {e}");
        }
    }
    if sim.match_closed() {
        return 3;
    }
    let [x, y, rows] = out.debrief_scroll;
    if rows != 0 && x >= 0 && y >= 0 {
        if let Err(e) = sim.scroll_debrief([x as usize, y as usize], rows as isize) {
            eprintln!("Debrief scroll failed {e}");
        }
    }
    if out.weapon_key == 31 {
        if let Err(e) = sim.beacon_key(yaw, out.pitch) {
            eprintln!("Beacon failed {e}")
        }
    }
    if out.weapon_key == 27 {
        if let Err(e) = sim.request_ctf_respawn() {
            eprintln!("Match respawn request failed {e}");
        }
    }
    if out.weapon_key == 26 {
        if let Err(e) = sim.use_repair_kit() {
            eprintln!("Repair kit failed {e}");
        }
    }
    if out.weapon_key == 23 {
        if let Err(e) = sim.toggle_score() {
            eprintln!("Score screen failed {e}")
        }
    }
    if matches!(out.weapon_key, 21 | 22) {
        if let Err(e) = sim.flag_key(out.weapon_key == 21, yaw, out.pitch) {
            eprintln!("Flag key failed {e}");
        }
    }
    if matches!(out.weapon_key, 19 | 20) {
        if let Err(e) = sim.mine_key(out.weapon_key == 19, yaw, out.pitch) {
            eprintln!("Mine key failed {e}")
        }
    }
    if matches!(out.weapon_key, 15 | 16) {
        if let Err(e) = sim.grenade_key(out.weapon_key == 15, yaw, out.pitch) {
            eprintln!("Grenade key failed {e}");
        }
    }
    if out.weapon_key == 14 {
        if let Err(e) = sim.throw_target_flare() {
            eprintln!("Practice flare failed {e}");
        }
    }
    if out.weapon_key == 13 {
        sim.toggle_target_jets();
    }
    if matches!(out.weapon_key, 17 | 18) {
        if let Err(e) = sim.camera_command(out.weapon_key == 18) {
            eprintln!("Camera control failed {e}");
            return 0;
        }
    }
    let selection = if sim.scripted_weapon_slots() && matches!(out.weapon_key, 1..=6 | 11 | 24 | 25)
    {
        sim.ctf_weapon_key(out.weapon_key).unwrap_or_else(|err| {
            eprintln!("Weapon selection failed {err}");
            None
        })
    } else {
        match out.weapon_key {
            1 => Some(Weapon::Disc),
            2 => Some(Weapon::Chain),
            3 => Some(Weapon::Grenade),
            4 => Some(Weapon::Mortar),
            6 => Some(Weapon::Plasma),
            7 => Some(Weapon::Blaster),
            8 => Some(Weapon::Rifle),
            9 => Some(Weapon::Elf),
            10 => Some(Weapon::Lance),
            11 => Some(Weapon::Targeter),
            12 => Some(Weapon::Missile),
            _ => None,
        }
    };
    let state = sim.advance(
        seconds,
        Input {
            yaw,
            pitch: out.pitch,
            select: selection,
            fire: buttons & 16 != 0,
            forward,
            right,
            jump: buttons & 1 != 0,
            jet: buttons & 2 != 0,
        },
    );
    render_player(sim, out, state, seconds, yaw, buttons, unavailable)
}
fn render_player(
    sim: &mut Simulation,
    out: &mut PlayerFrame,
    state: tribes::movement::State,
    seconds: f64,
    yaw: f32,
    buttons: u32,
    unavailable: bool,
) -> i32 {
    (out.remote, out.remote_view) = sim
        .remote_view(seconds, out.look, state.eye)
        .unwrap_or_default();
    out.ctf_voice = std::ptr::null();
    out.ctf_voice_len = 0;
    if let Some((clip, mix)) = sim.ctf_voice(state.eye, yaw) {
        out.ctf_voice = clip.as_ptr();
        out.ctf_voice_len = clip.len();
        out.ctf_mix = mix;
    }
    if let Some((clip, volume)) = sim.debrief_sound() {
        out.button_sound = clip.as_ptr();
        out.button_sound_len = clip.len();
        out.button_volume = volume;
    }
    let (line, sound) = sim.take_hud_notice();
    // The shared bank owns the selected clip throughout the view loop.
    if let Some(clip) = sound {
        out.hud_sound = clip.as_ptr();
        out.hud_sound_len = clip.len();
    }
    if out.chat_action != 0 {
        if let Err(err) = sim.chat_action((out.chat_action - 1) as usize) {
            eprintln!("Chat control failed {err}");
        }
    }
    let (chat_key, editing) = sim.chat_input();
    out.chat_key = chat_key.into();
    out.team_chat_key = sim.team_chat_key().into();
    out.chat_editing = editing.into();
    out.chat_pixels = std::ptr::null();
    if let Some((rect, pixels)) = sim.chat_panel(out.viewport_width) {
        out.chat_rect = rect;
        out.chat_pixels = pixels.as_ptr();
    }
    // Only engine failures without a script message need a local hint.
    let text = if line.is_empty() && unavailable {
        "Cannot deploy now"
    } else if out.viewport_width != 0 {
        ""
    } else {
        &line
    };
    let n = text.floor_char_boundary((out.hud_line.len() - 1).min(text.len()));
    out.hud_line[..n].copy_from_slice(&text.as_bytes()[..n]);
    out.hud_line[n] = 0;
    if let Some(look) = sim.pilot_view() {
        out.pilot = 1;
        out.pilot_look = look;
        out.pilot_right = sim.pilot_right();
    } else if buttons & 16384 != 0 || out.remote != 0 || state.combat.health <= 0. {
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
    out.pack_icon = sim.pack_icon();
    let close_inventory = sim.take_close_inventory();
    out.aim_pixels = std::ptr::null();
    if let Some((rect, pixels)) = sim.aim_panel() {
        out.aim_rect = rect;
        out.aim_pixels = pixels.as_ptr();
    }
    out.weapon_panel = sim.weapon_panel();
    out.inventory_panel = sim.inventory_panel();
    out.backpack_panel = sim.backpack_panel();
    out.worn_pack = sim.worn_pack().map_or(0, |kind| kind as u32 + 1);
    out.deploy_indicator = sim.deployment_indicator();
    out.picked_up_pack = sim.picked_up_pack().into();
    out.throw_sound = sim.take_throw_sound().into();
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
    for (i, (kind, pack, yaw)) in sim.dropped_packs().enumerate() {
        out.drop_kind[i] = kind as u32 + 1;
        out.drops[i] = pack;
        out.drop_yaw[i] = yaw;
        out.dropped_count += 1;
    }
    // Zero denotes no pack, followed by pack IDs and then weapon model slots.
    let first_weapon = tribes::settings::Pack::SpiderClamp as u32 + 2;
    for (weapon, drop, yaw) in sim.dropped_weapons() {
        let i = out.dropped_count as usize;
        out.drop_kind[i] = first_weapon + weapon.model_slot() as u32;
        out.drops[i] = drop;
        out.drop_yaw[i] = yaw;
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
    let lights = sim.station_lights();
    out.station_light_words = lights.len() as u32;
    sim.fixture_damage(
        &mut out.joint_damage,
        &mut out.pad_damage[..lights.len() * 16],
    );
    out.station_lights[..lights.len()].copy_from_slice(lights);
    sim.station_wrecks(&mut out.station_lights[lights.len()..2 * lights.len()]);
    let alarms = sim.interior_alarms();
    out.alarm_words = alarms.len() as u32;
    out.interior_alarms[..alarms.len()].copy_from_slice(alarms);
    (out.camera_voice, out.camera_audio) = sim.camera_audio(state.eye, yaw);
    out.satchel_linked = sim.satchel_linked().into();
    out.satchel = sim.satchel_instance().unwrap_or_default();
    out.mine_count = 0;
    for (slot, p) in out.mines.iter_mut().zip(sim.mine_instances()) {
        *slot = p;
        out.mine_count += 1;
    }
    out.camera_count = 0;
    for (slot, p) in out.cameras.iter_mut().zip(sim.camera_instances()) {
        *slot = p;
        out.camera_count += 1;
    }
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
    (out.elf_sound, out.elf_energy) = sim.elf_target();
    let (jets, searching, locked) = sim.missile_status();
    out.damage_flash = sim.damage_flash();
    (out.whiteout, out.flash_voice, out.flash_audio) = sim.whiteout_frame(state.eye, yaw);
    out.flag_gauge = sim.flag_gauge();
    out.sentry_count = sim.deployable_turrets(None, &mut out.sentries, &mut out.sentry_pose);
    out.beacon_count = sim.beacon_instances(None, &mut out.beacons, &mut out.beacon_hud);
    out.objectives = sim.objectives();
    out.continue_button = sim.continue_button().unwrap_or_default();
    out.score_pixels = sim.score_pixels().map_or(std::ptr::null(), |v| v.as_ptr());
    out.clock_pixels = std::ptr::null();
    if let Some((rect, pixels)) = sim.clock_panel() {
        out.clock_rect = rect;
        out.clock_pixels = pixels.as_ptr();
    }
    out.objective_pixels = std::ptr::null();
    out.objective_rect = [0; 4];
    if let Some((rect, pixels)) = sim.objective_panel() {
        out.objective_rect = rect;
        out.objective_pixels = pixels.as_ptr();
    }
    if let Some(angle) = sim.take_spawn_yaw() {
        out.spawn_look = [angle, 1.];
    }
    out.nexus_layers = sim.nexus_layers();
    out.hidden_pickups = sim.pickup_visibility();
    sim.scene_pose(&mut out.deployment, &out.chase);
    let ([engine, boost], [engine_mix, boost_mix]) = sim.flight_audio(state.eye, yaw);
    let (bolt, bolt_mix) = sim.bolt_audio(state.eye, yaw);
    let ([beam, zap], [beam_mix, zap_mix]) = sim.beam_audio(state.eye, yaw);
    out.flight_voices = [engine, boost, bolt, beam, zap];
    out.flight_mix = [engine_mix, boost_mix, bolt_mix, beam_mix, zap_mix];
    (out.vehicle_voices, out.vehicle_mix) = sim.vehicle_audio(state.eye, yaw);
    (out.flare_voice, out.flare_audio) = sim.flare_audio(state.eye, yaw);
    out.client_tones = sim.client_tone_mask();
    out.missile_status = u32::from(jets) | (u32::from(searching) << 1) | (u32::from(locked) << 2);
    out.target_range = sim.designation().map_or(-1., |(_, p)| {
        p.into_iter()
            .zip(state.eye)
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f32>()
            .sqrt()
    });
    out.audio = sim.spatial_audio(state.eye, yaw);
    out.generator_damage_frames = sim.generator_damage_frames();
    out.generator_hum = sim.generator_hum(state.eye, yaw);
    out.ground_audio = sim.ground_audio();
    out.emitters = sim.scene_emitter_frames().as_ptr();
    // AppKit copies the instances to Metal before the next synchronous update.
    let smoke = sim.grenade_smoke();
    out.smoke[0] = smoke.as_ptr().cast();
    out.smoke_count[0] = smoke.len();
    let smoke = sim.mortar_smoke();
    out.smoke[1] = smoke.as_ptr().cast();
    out.smoke_count[1] = smoke.len();
    for (i, cloud) in sim.bolt_hits().into_iter().enumerate() {
        out.smoke[65 + i] = cloud.as_ptr().cast();
        out.smoke_count[65 + i] = cloud.len();
    }
    for (i, cloud) in sim.vehicle_smoke().into_iter().enumerate() {
        out.smoke[63 + i] = cloud.as_ptr().cast();
        out.smoke_count[63 + i] = cloud.len();
    }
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
    for weapon in Weapon::ALL.into_iter().take(7) {
        for (i, cloud) in sim.splash(weapon).into_iter().enumerate() {
            let index = 20 + 4 * weapon as usize + i;
            out.smoke[index] = cloud.as_ptr().cast();
            out.smoke_count[index] = cloud.len();
        }
    }
    for (i, cloud) in sim.player_splash().into_iter().enumerate() {
        out.smoke[48 + i] = cloud.as_ptr().cast();
        out.smoke_count[48 + i] = cloud.len();
    }
    out.hand_count = 0;
    let waves = sim.turret_waves();
    out.turret_count = waves.len() as u32;
    out.turret_waves[..waves.len()].copy_from_slice(waves);
    let waves = sim.concussion_waves();
    out.concussion_count = waves.len() as u32;
    out.concussion_waves[..waves.len()].copy_from_slice(waves);
    for (slot, item) in out.hand_items.iter_mut().zip(sim.hand_grenades()) {
        *slot = item;
        out.hand_count += 1;
    }
    for (i, cloud) in sim.hand_grenade_bursts().into_iter().enumerate() {
        out.smoke[56 + i] = cloud.as_ptr().cast();
        out.smoke_count[56 + i] = cloud.len();
    }
    for (i, cloud) in sim.nexus_sparks().into_iter().enumerate() {
        out.smoke[67 + i] = cloud.as_ptr().cast();
        out.smoke_count[67 + i] = cloud.len();
    }
    let sparks = sim.flare_sparks();
    out.smoke[55] = sparks.as_ptr().cast();
    out.smoke_count[55] = sparks.len();
    for (i, cloud) in sim.missile_trails().into_iter().enumerate() {
        out.smoke[52 + i] = cloud.as_ptr().cast();
        out.smoke_count[52 + i] = cloud.len();
    }
    let combat = state.combat;
    out.health = combat.health / sim.max_health();
    out.ammo = combat.ammo;
    out.events = combat.events;
    // The installed game mode delivers the selected voice through target
    // audio. Keep the fixed preview sound only in standalone fixtures.
    if sim.match_voices() {
        out.events &= !tribes::combat::DEATH;
    }
    out.cooldown = combat.cooldown;
    out.respawn = combat.respawn;
    out.weapon = combat.weapon.model_slot() as u32;
    out.cycle = sim.weapon_cycle();
    out.flash_strength = combat.weapon.muzzle_flash(out.cycle - out.cooldown);
    out.unarmed = (sim.unarmed() || combat.health <= 0.) as u32;
    if out.unarmed != 0 {
        out.flash_strength = 0.;
    }
    out.repair_motion = sim.repair_motion();
    out.repair = sim.repair_frame().unwrap_or_default();
    if sim.repair_frame().is_some() {
        out.weapon = 4;
        out.flash_strength = 0.;
        out.state_sound = 0;
    }
    out.effects = combat.effects;
    out.eye = state.eye;
    (out.speed, out.energy) = sim.pilot_status().unwrap_or_else(|| {
        (
            state.velocity[0].hypot(state.velocity[1]),
            state.energy / sim.max_energy(),
        )
    });
    out.cluster_pixels = std::ptr::null();
    if let Some((rect, pixels)) = sim.cluster_panel(yaw, out.health, out.energy, out.ping != 0) {
        out.cluster_rect = rect;
        out.cluster_pixels = pixels.as_ptr();
    }
    out.grounded = state.grounded.into();
    out.jetting = state.jetting.into();
    if close_inventory {
        2
    } else {
        1
    }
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
    marker_head: [f32; 2],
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
    pack_kind: u32,
    pack: [u32; 2],
}
#[repr(C)]
struct RadioResult {
    data: *const u8,
    len: usize,
    rect: [usize; 4],
}

// AppKit copies the returned bitmap or WAV before the next synchronous key event.
unsafe extern "C" fn radio_input(
    desktop: *mut c_void,
    context: *mut c_void,
    page: u32,
    key: u8,
    out: &mut RadioResult,
) -> u32 {
    let menu = unsafe { &mut *context.cast::<VoiceMenu>() };
    let (page, bytes) = match menu.press(page, key) {
        Response::Menu(id, rect, pixels) => {
            out.rect = rect;
            (id, pixels)
        }
        Response::Play(wav) => (0, wav),
        Response::Close => return 0,
    };
    out.data = bytes.as_ptr();
    out.len = bytes.len();
    if page == 0 {
        let result = match unsafe { &mut *desktop.cast::<Desktop>() } {
            Desktop::Single(sim) => sim.voice_caption(menu),
            Desktop::Pair(pair) => pair.voice_caption(menu),
        };
        if let Err(e) = result {
            eprintln!("Voice caption failed {e}");
        }
    }
    page
}

#[repr(C)]
struct Buildings {
    loadouts: *const LoadoutInfo,
    loadout_count: usize,
    inventory: *mut c_void,
    inventory_event:
        unsafe extern "C" fn(*mut c_void, *mut c_void, u32, i32, i32, *mut u8, *mut u32) -> i32,
    menu_sounds: *const Asset,
    vertices: *const f32,
    count: usize,
    structures: usize,
    pixels: *const u8,
    layers: usize,
    lightmaps: *const u8,
    lightmap_count: usize,
    fields: *const f32,
    field_count: usize,
    field_pixels: *const u8,
    field_layers: usize,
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
    station_power: *const [u32; 8],
    station_power_count: usize,
    power_duration: f32,
    alarm_modes: u32,
    holes: *const u8,
    environment: *const tribes::Environment,
    sky: *const u8,
    sky_layers: usize,
    armour: [ArmourBuffers; 3],
    weapon: *const f32,
    weapon_starts: [usize; 13],
    repair_params: [f32; 8],
    weapon_pixels: *const u8,
    weapon_layers: usize,
    repair_pack: [u32; 2],
    turret_packs: [[u32; 2]; 2],
    sensor_model: [[u32; 2]; 11],
    loader: *const f32,
    loader_count: usize,
    missile_vertices: *const f32,
    missile_count: usize,
    missile_split: [usize; 2],
    missile_pixels: *const u8,
    missile_layers: usize,
    missile_release: f32,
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
    tracer: [tribes::settings::Tracer; 12],
    tracer_pixels: *const u8,
    wave: [tribes::settings::Wave; 4],
    start_eye: [f32; 3],
    start_yaw: f32,
    replay: *const f32,
    replay_count: usize,
    replay_step: f32,
    replay_height: f32,
    recording: *const c_void,
    replay_audio: unsafe extern "C" fn(
        *mut c_void,
        *const c_void,
        f64,
        f32,
        f32,
        &mut PlayerFrame,
        &mut ReplayMix,
    ) -> u32,
    actors: unsafe extern "C" fn(
        *mut c_void,
        *const c_void,
        f32,
        &mut [tribes::network::recording::Actor; 12],
        &mut tribes::combat::replay::WeaponFrame,
        &mut ReplayStation,
        &mut PlayerFrame,
    ) -> u32,
    start_ctf: u32,
    radio_key: u32,
    font: *const tribes::settings::CounterFont,
    atlas: *const u8,
    atlas_len: usize,
    assets: *const Asset,
    asset_count: usize,
    ambient_count: usize,
    emitter_count: usize,
    water_effect: f32,
    marker: tribes::script::ctf::PlayerMarker,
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
        u32,
    ) -> i32,
    radio: *mut c_void,
    radio_input: unsafe extern "C" fn(*mut c_void, *mut c_void, u32, u8, &mut RadioResult) -> u32,
}

extern "C" {
    fn show_terrain(
        buildings: *const Buildings,
        heights: *const f32,
        weights: *const u8,
        tiles: *const u8,
        tile_count: usize,
        landmarks: *const f32,
        count: usize,
        origin: *const f32,
        spacing: f32,
        shader: *const std::ffi::c_char,
        title: *const std::ffi::c_char,
    ) -> i32;
}

#[derive(Default, Debug)]
struct CtfOptions {
    team: CtfTeam,
    solo: bool,
    endpoint: Option<duel::Endpoint>,
}
impl CtfOptions {
    fn parse(args: &[String]) -> io::Result<(&str, Self)> {
        let error = || {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "usage: tribes ctf [map] [--team 1|2] [--solo] | tribes ctf [map] --host-local PORT | tribes ctf [map] --join-local PORT",
            )
        };
        let mut map = None;
        let mut team = None;
        let mut solo = false;
        let mut endpoint = None;
        let mut args = args.iter().map(String::as_str);
        while let Some(arg) = args.next() {
            match arg {
                "--host-local" | "--join-local"
                    if endpoint.is_none() && team.is_none() && !solo =>
                {
                    let port = args
                        .next()
                        .and_then(|s| s.parse::<u16>().ok())
                        .filter(|p| *p > 0)
                        .ok_or_else(error)?;
                    endpoint = Some(duel::Endpoint {
                        join: arg == "--join-local",
                        port,
                    });
                }
                "--solo" if !solo && endpoint.is_none() => solo = true,
                "--team" if team.is_none() && endpoint.is_none() => {
                    team = Some(match args.next() {
                        Some("1") => CtfTeam::One,
                        Some("2") => CtfTeam::Two,
                        _ => return Err(error()),
                    })
                }
                name if !name.starts_with('-') && map.is_none() => map = Some(name),
                _ => return Err(error()),
            }
        }
        Ok((
            map.unwrap_or("dangerouscrossing"),
            Self {
                endpoint,
                team: team.unwrap_or_default(),
                solo,
            },
        ))
    }
}
/// Play with the new engine. The options are the original's.
fn play_game(options: &[String]) -> io::Result<()> {
    use tribes::engine::{boot, draw, install, play::Play};
    let game = install::game_data(Path::new(INSTALLER), Path::new("cache"))?;
    let user = Path::new("user");
    prepare_player(&game, user)?;
    let mut args = vec!["-nologin"];
    if !options.iter().any(|option| option == "-mission") {
        args.extend(["-host", "-mission", "Katabatic", "CTF"]);
    } else if !options.iter().any(|option| option == "-host") {
        args.push("-host");
    }
    args.extend(options.iter().map(String::as_str));
    let mut vm = boot::boot(&game, user, &args)?;
    vm.echo = true;
    draw::run("Tribes 2", &mut Play::new(vm))
}
/// The original asks these questions on screens that are not drawn yet.
fn prepare_player(game: &Path, user: &Path) -> io::Result<()> {
    use std::io::Write;
    let file = user.join("base/prefs/clientPrefs.cs");
    let mut prefs = std::fs::read_to_string(&file).unwrap_or_default();
    let accepted = prefs.lines().any(|line| {
        let line = line.replace(['"', ' ', ';'], "").to_ascii_lowercase();
        line == "$pref::acceptedeula=1" || line == "$pref::acceptedeula=true"
    });
    if accepted {
        return Ok(());
    }
    let licence = std::fs::read(game.join("base/EULA.txt"))?;
    println!("{}", String::from_utf8_lossy(&licence));
    print!("Do you accept this licence? Type yes to continue: ");
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    if !answer.trim().eq_ignore_ascii_case("yes") {
        return Err(io::Error::other("the licence was not accepted"));
    }
    prefs.push_str("\n$pref::AcceptedEULA = \"1\";\n$pref::SkipIntro = \"1\";\n");
    if !prefs.contains("$pref::Player0") {
        prefs.push_str("$pref::Player0 = \"Player\\tHuman Male\\tbeagle\\tMale1\\t1\";\n");
    }
    std::fs::create_dir_all(file.parent().expect("a folder"))?;
    std::fs::write(file, prefs)
}
/// Start the new engine as a dedicated server without graphics, let a few
/// seconds pass and list the engine calls that are still missing.
fn check_server(options: &[String]) -> io::Result<()> {
    use tribes::engine::{boot, install};
    let game = install::game_data(Path::new(INSTALLER), Path::new("cache"))?;
    let mut args = vec!["-dedicated", "-nologin"];
    args.extend(options.iter().map(String::as_str));
    let mut vm = boot::boot(&game, Path::new("user"), &args)?;
    boot::run(&mut vm, 5_000);
    println!(
        "{} {} with {}: {}, {} objects",
        vm.global("CurrentMission"),
        vm.global("CurrentMissionType"),
        vm.files.mods(),
        if &*vm.global("missionRunning") == "1" {
            "running"
        } else {
            "not running"
        },
        vm.host.ids().count(),
    );
    println!("Calls so far to engine functions that are still to be written:");
    for (name, count, original) in vm.coverage() {
        let note = if original {
            ""
        } else {
            "  (not in the original either)"
        };
        println!("{count:6} {name}{note}");
    }
    Ok(())
}
fn hunters_options(args: &[String]) -> io::Result<(&str, tribes::script::hunters::HostOptions)> {
    let mut host = tribes::script::hunters::HostOptions::default();
    let mut map = None;
    let mut options = args.iter().map(String::as_str);
    while let Some(arg) = options.next() {
        match arg {
            "--bots" if host.bots.is_none() => {
                let max = tribes::script::hunters::MAX_BOTS;
                let count = options
                    .next()
                    .and_then(|arg| arg.parse::<usize>().ok())
                    .filter(|n| (1..=max).contains(n))
                    .ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidInput,
                            format!("expected --bots followed by a number from 1 to {max}"),
                        )
                    })?;
                host.bots = Some(count);
            }
            "--greed" if !host.greed => host.greed = true,
            "--hoard" if !host.hoard => host.hoard = true,
            name if map.is_none() && !name.starts_with('-') => map = Some(name),
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "usage: tribes hunters [map] [--bots N] [--greed] [--hoard]",
                ))
            }
        }
    }
    Ok((map.unwrap_or("dusttodust"), host))
}
#[test]
fn hunters_host_flags() {
    let parse = |args: &[&str]| {
        hunters_options(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
            .map(|(map, host)| (map.to_owned(), host))
    };
    let (map, host) = parse(&["--greed", "escalade", "--hoard"]).unwrap();
    assert!(host.greed && host.hoard);
    assert_eq!(map, "escalade");
    let (map, host) = parse(&[]).unwrap();
    assert_eq!(map, "dusttodust");
    assert!(!host.greed && !host.hoard && host.bots.is_none());
    let (map, opts) = parse(&["--bots", "4", "escalade", "--hoard"]).unwrap();
    assert_eq!(map, "escalade");
    assert_eq!(opts.bots, Some(4));
    assert!(opts.hoard);
    for args in [
        &["--hoard", "--hoard"][..],
        &["--other"],
        &["--bots"],
        &["--bots", "0"],
        &["--bots", "13"],
        &["--bots", "two"],
        &["--bots", "1", "--bots", "2"],
        &["talus", "fracas"],
    ] {
        assert!(parse(args).is_err());
    }
}
#[repr(C)]
struct ReplayStation {
    pose: [[f32; 4]; 5],
    fx: *const f32,
    count: usize,
    sound: u32,
    unarmed: u32,
}

#[repr(C)]
struct ReplayCall {
    bytes: *const u8,
    len: usize,
    sender: u32,
    pitch: f32,
}
#[repr(C)]
struct ReplayMessage {
    bytes: *const u8,
    len: usize,
}
#[repr(C)]
struct ReplayMix {
    previous: usize,
    calls: [ReplayCall; 8],
    messages: [ReplayMessage; 8],
    shots: [tribes::network::recording::Report; 12],
    step: tribes::network::recording::Report,
    deploy: [tribes::network::recording::Report; 5],
}

unsafe extern "C" fn replay_audio(
    desktop: *mut c_void,
    data: *const c_void,
    tick: f64,
    elapsed: f32,
    yaw: f32,
    out: &mut PlayerFrame,
    mix: &mut ReplayMix,
) -> u32 {
    // Same synchronous lifetime as move_player. Emitter data remains
    // borrowed only until the next frame on the AppKit thread.
    let Desktop::Single(sim) = (unsafe { &mut *desktop.cast::<Desktop>() }) else {
        return 0;
    };
    let rec = unsafe { &*data.cast::<tribes::network::recording::Recording>() };
    let tick = tick as usize;
    let Some(&[x, y, z, _, _, _, body]) = rec.frames().get(tick) else {
        return 0;
    };
    for (slot, call) in mix
        .calls
        .iter_mut()
        .zip(rec.calls_between(mix.previous, tick))
    {
        *slot = ReplayCall {
            bytes: call.audio.as_ptr(),
            len: call.audio.len(),
            sender: call.sender,
            pitch: call.pitch,
        };
    }
    mix.shots = rec.shot_mix(tick, out.eye, yaw);
    mix.deploy = sim.recorded_deployment_audio(rec, mix.previous, tick, out.eye, yaw);
    // A drop and the next pickup or return can share a network tick.
    for (slot, clip) in mix
        .messages
        .iter_mut()
        .zip(sim.recorded_messages(rec, mix.previous, tick))
    {
        *slot = ReplayMessage {
            bytes: clip.as_ptr(),
            len: clip.len(),
        };
    }
    mix.step = sim.remote_step(rec, tick, out.eye, yaw);
    let (ground, contact) =
        sim.replay_listener(out.eye, [x, y, z], yaw, elapsed, rec.equipment_frame(tick));
    out.ground_audio = ground;
    out.generator_hum = sim.generator_hum(out.eye, yaw);
    for (i, hum) in out.generator_hum.iter_mut().enumerate() {
        if out.disabled_generators & (1 << i) != 0 {
            hum[0] = 0.;
        }
    }
    out.emitters = sim.scene_emitter_frames().as_ptr();
    let (speed, ski, jet) = rec.movement_audio(tick);
    out.speed = speed;
    out.grounded = (contact && body > 0.).into();
    out.jetting = jet.into();
    ski.into()
}

unsafe extern "C" fn replay_actors(
    desktop: *mut c_void,
    data: *const c_void,
    tick: f32,
    out: &mut [tribes::network::recording::Actor; 12],
    weapon: &mut tribes::combat::replay::WeaponFrame,
    station: &mut ReplayStation,
    player: &mut PlayerFrame,
) -> u32 {
    // The viewer calls synchronously while the borrowed recording is alive.
    let rec = unsafe { &*data.cast::<tribes::network::recording::Recording>() };
    player.chat_pixels = std::ptr::null();
    player.aim_pixels = std::ptr::null();
    player.objective_pixels = std::ptr::null();
    player.objective_rect = [0; 4];
    if let Desktop::Single(sim) = unsafe { &mut *desktop.cast::<Desktop>() } {
        if let Some((rect, pixels)) = sim.replay_objectives(rec, tick as usize) {
            player.objective_rect = rect;
            player.objective_pixels = pixels.as_ptr();
        }
        if let Some((rect, pixels)) = sim.replay_aim(rec, tick as usize) {
            player.aim_rect = rect;
            player.aim_pixels = pixels.as_ptr();
        }
        player.beacon_count = sim.beacon_instances(
            Some((rec, tick as usize)),
            &mut player.beacons,
            &mut player.beacon_hud,
        );
        let smoke = sim.recorded_mortar_smoke(rec, tick);
        player.smoke[1] = smoke.as_ptr().cast();
        player.smoke_count[1] = smoke.len();
        sim.recorded_turret_tracers(rec, tick, &mut player.tracers[33..]);
        player.sentry_count = sim.deployable_turrets(
            Some((rec, tick)),
            &mut player.sentries,
            &mut player.sentry_pose,
        );
        player.dropped_count = 0;
        for (i, (point, yaw)) in rec.repair_packs(tick).take(player.drops.len()).enumerate() {
            player.drop_kind[i] = tribes::settings::Pack::Repair as u32 + 1;
            player.drops[i] = point;
            player.drop_yaw[i] = yaw;
            player.dropped_count += 1;
        }
        player.sensor_count[2] = sim.recorded_stations(rec, tick, &mut player.sensors[2]);
        if player.chat_action != 0 {
            let _ = sim.chat_action((player.chat_action - 1) as usize);
        }
        if let Some((rect, pixels)) = sim.replay_chat(rec, tick as usize, player.viewport_width) {
            player.chat_rect = rect;
            player.chat_pixels = pixels.as_ptr();
        }
    }
    if let Some(f) = rec.equipment_frame(tick as usize) {
        player.disabled_generators = f.disabled;
        player.destroyed_generators = f.destroyed;
        player.generator_damage_frames = f.damage;
        [player.audio.generator_gain, player.audio.generator_pan] = f.blast;
        if let Some(grid) = &f.grid {
            player.deployment = grid.poses;
            player.joint_damage = grid.joints;
            player.pad_damage[..grid.pads.len()].copy_from_slice(&grid.pads);
            player.station_light_words = (grid.lights.len() / 2) as u32;
            player.station_lights[..grid.lights.len()].copy_from_slice(&grid.lights);
            player.alarm_words = grid.alarms.len() as u32;
            player.interior_alarms[..grid.alarms.len()].copy_from_slice(&grid.alarms);
        }
    }
    if let Some(f) = rec.station_frame(tick as usize) {
        *station = ReplayStation {
            pose: f.pose,
            fx: f.fx.as_ptr().cast(),
            count: f.fx.len(),
            sound: f.sound.into(),
            unarmed: f.unarmed.into(),
        };
    }
    let (count, pulse) = rec.actors(tick, out);
    if let Desktop::Single(sim) = unsafe { &mut *desktop.cast::<Desktop>() } {
        sim.replay_bodies(
            rec,
            tick,
            &out[..count],
            &mut player.targets,
            &mut player.deployment,
        );
    }
    if let Some(frame) = rec.weapon_frame(tick) {
        *weapon = frame;
    } else {
        weapon.flash = pulse;
    }
    count as u32
}

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let mut hunters = false;
    let mut host = Default::default();
    let mut ctf = None;
    let mut recording = None;
    let mut replay_assets = None;
    let (map, preview) = match args.as_slice() {
        [cmd,path,rest @ ..] if (cmd=="play" && rest.len()<=1) || (cmd=="inspect-rec" && rest.is_empty())=>{
            let rec=if cmd=="play"{
                let (inv,settings)=Inventory::load_replay_game(Path::new(INSTALLER))?;
                let rec=tribes::network::recording::Recording::read_with_radio(Path::new(path),&inv,&settings)?;
                println!("{} recorded radio messages, {} chat lines",rec.calls().len(),rec.chat_lines());
                replay_assets=Some((inv,settings));
                rec
            } else { tribes::network::recording::Recording::read(Path::new(path))? };
            if rec.truncated {
                eprintln!("Warning: recording ends early. Recovered {:.3}s from complete blocks. Original file unchanged.",rec.duration_ms() as f64/1000.);
            }
            println!("Camera replay · protocol {} · {:.3}s · {} moves · {} packets · {} position keys · {} corrections",rec.protocol as u16,rec.duration_ms() as f64/1000.,rec.frames().len()-1,rec.packets,rec.positions,rec.corrections);
            println!("{} remote movement segments · {} local trigger presses · {} deployed turret rounds",rec.player_segments(),rec.fire_presses(),rec.turret_shot_count());
            let mut names=Weapon::ALL.into_iter().filter(|w|rec.weapon_changes().iter().any(|(_,v)|*v==tribes::network::recording::Mount::Gun(*w))).map(|w|match w{
                Weapon::Disc=>"Spinfusor",Weapon::Chain=>"Chaingun",Weapon::Grenade=>"Grenade Launcher",
                Weapon::Blaster=>"Blaster", Weapon::Rifle=>"Sniper Rifle",Weapon::Lance=>"Shocklance",
                Weapon::Mortar=>"Mortar",Weapon::Plasma=>"Plasma Rifle",Weapon::Missile=>"Missile Launcher",
                Weapon::Elf=>"ELF Gun", Weapon::Targeter=>"Targeting Laser",
            }).collect::<Vec<_>>();
            if rec.weapon_changes().iter().any(|(_,v)|*v==tribes::network::recording::Mount::Repair){names.push("Repair Gun");}
            println!("{} remote death sequences · {} local mount changes · {}",rec.deaths(),rec.weapon_changes().len(),names.join(", "));
            if cmd=="inspect-rec"{return Ok(())}
            recording=Some(rec);
            (Some(rest.first().map_or("",String::as_str)),None)
        }
        [cmd] if cmd == "check-shrike" => {
            let (inv, settings) = Inventory::load_game(Path::new(INSTALLER))?;
            let terrain = inv.terrain("training3")?;
            let trace = settings.vehicle_fire_trace(&terrain, 0).map_err(io::Error::other)?;
            println!("Pilot seat {:?}, eye {:?}",trace.seat,trace.eye);
            for shot in trace.shots {
                println!("{} ms, slot {}, energy {:.2}, local muzzle offset {:?}", shot.time_ms, shot.slot, shot.energy, shot.offset);
            }
            println!("Dismounted at {:?}, remount after {} ms",trace.exit,trace.remount_ms);
            return Ok(());
        }
        [cmd] if cmd == "check-hunters" => {
            for line in tribes::script::hunters::check(Path::new(INSTALLER)).map_err(io::Error::other)? {println!("{line}");}
            return Ok(());
        }
        [cmd] if cmd == "check-ctf" => {
            for line in tribes::script::ctf::check(Path::new(INSTALLER)).map_err(io::Error::other)? {println!("{line}");}
            return Ok(());
        }
        [cmd] if cmd == "check-tr2" => {
            let tribes::script::tr2::Check{shots:results,grenade,missions} = tribes::script::tr2::check(Path::new(INSTALLER))
                .map_err(io::Error::other)?;
            println!("Both teams spawned, picked up and passed the flag on {missions} TR2 missions");
            for shot in results {
                match shot.ammo {
                    Some(n) => println!("{} fired, {n} of {} rounds left", shot.image,shot.initial),
                    None => println!("{} fired, {} of 100 energy left", shot.image, shot.energy),
                }
            }
            println!("Spawn equipped {}. TR2Grenade thrown, {} of {} left, velocity {:.2?} m/s, fuse {} ms",grenade.equipped,grenade.ammo,grenade.initial,grenade.velocity,grenade.fuse_ms);
            return Ok(());
        }
        [cmd, options @ ..] if cmd == "server" => return check_server(options),
        [cmd, options @ ..] if cmd == "game" => return play_game(options),
        [cmd] if cmd == "inventory" => (None, None),
        [cmd,options@..] if cmd == "ctf" => {
            let (map,opts)=CtfOptions::parse(options)?;
            ctf=Some(opts);
            (Some(map),None)
        }
        [cmd, options@..] if cmd=="hunters"=>{
            hunters=true;
            let (map,opts)=hunters_options(options)?;
            host=opts;
            (Some(map),None)
        }
        [cmd] if cmd == "view" => (Some("raindance"), None),
        [cmd, map] if cmd == "view" => (Some(map.as_str()), None),
        [cmd, map, flag] if cmd == "view" && map == "raindance" && matches!(flag.as_str(),"--deep-water"|"--lava") => {
            (Some(map.as_str()), Some(flag.as_str()))
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                concat!(
                    "usage: tribes game [-mission NAME TYPE] [-mod NAME] | tribes server [-mission NAME TYPE] [-mod NAME] | tribes play FILE [MAP] | tribes inspect-rec FILE | tribes inventory | tribes ctf [map] [--team 1|2] [--solo] | tribes ctf [map] --host-local PORT | tribes ctf [map] --join-local PORT | tribes check-ctf | tribes hunters [map] [--bots N] [--greed] [--hoard] | tribes check-hunters | tribes check-tr2 | tribes check-shrike | tribes view [raindance|titan|archipelago|katabatic|riverdance|minotaur|tombstone|dusttodust|beggarsrun|sanctuary|alcatraz|training1|training3|dangerouscrossing|treasureisland|solsdescent|haven|skinnydip|frozenfury|godsrift|phasmadust|crater71]",
                    " | tribes view raindance [--deep-water|--lava]"
                ),
            ))
        }
    };
    let (inv, settings) = if let Some((inv, settings)) = replay_assets {
        (inv, Some(settings))
    } else if map.is_some() {
        let (inv, settings) = Inventory::load_game(Path::new(INSTALLER))?;
        (inv, Some(settings))
    } else {
        (Inventory::load(Path::new(INSTALLER))?, None)
    };
    println!(
        "{} streams, {} archives, {} entries",
        inv.streams, inv.archives, inv.entries
    );
    if let (Some(map), Some(mut settings)) = (map, settings) {
        let map = if let Some(rec) = recording.as_ref().filter(|_| map.is_empty()) {
            if let Some(file) = &rec.terrain_file {
                println!("Recorded terrain {file}");
            }
            inv.replay_map(Path::new(&args[1]), rec.terrain_file.as_deref())?
        } else {
            map
        };
        let (t, mut sky, hunt) = if recording.is_some() {
            println!(
                "Replay on {map} with estimated player tracks and trigger flashes · V voice · Space pause · ←/→ seek · F FPS cap · R restart · Esc exit"
            );
            let (t, sky) = inv.replay_scene(map)?;
            (t, sky, None)
        } else if hunters {
            let (t, sky, live) = inv.hunters_with_options(map, host)?;
            (t, sky, Some(live))
        } else {
            (inv.terrain(map)?, inv.sky(map)?, None)
        };
        t.configure_player(&inv, &mut settings)?;

        if preview == Some("--lava") {
            sky.liquid_type = tribes::LiquidType::Lava;
            println!("Lava preview. The Raindance river uses lava callbacks with its normal water appearance.");
        } else if preview == Some("--deep-water") {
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
        inv.append_shapes(&mut mesh, pads.into_iter().chain(&t.fixtures))?;
        inv.append_generators(&mut mesh, &t, &settings)?;
        inv.append_stations(&mut mesh, &t, &settings)?;
        let rain = inv.rain(&t, &settings, &mesh)?;
        let grenade = inv.grenade_model(&settings)?;
        let mortar = inv.mortar_model(&settings)?;
        let (missiles, split, release) = inv.ordnance_models(&settings)?;
        let (debris, debris_pieces) = settings.debris_mesh()?;
        let casing = settings.casing_mesh()?;
        let tracer = [
            settings.tracer,
            settings.bolt_tracer,
            settings.rifle_tracer,
            settings.elf_tracer,
            settings.lance_tracer,
            settings.target_tracer,
            settings.shrike_tracer,
            settings.sentry_flare,
            settings.aa_tracer,
            settings.turret_plasma,
            settings.landspike_tracer,
            settings.spider_flare,
        ];
        let tracer_pixels = inv.tracer_tiles(&settings)?;
        let [dry, wet] = settings.mortar_wave;
        let wave = [dry, wet, settings.concussion_wave(), settings.turret_wave];
        let mut armour = inv.armour(&settings)?;
        let mut clips = tribes::player_assets(&inv, &settings)?;
        let tones = settings
            .client_tones()
            .iter()
            .map(|s| (s.volume, s.looping))
            .collect::<Vec<_>>();
        let sounds = settings.sounds.clone();
        let water_effect = settings.water_effect(&sky);
        let alarm_modes = settings.alarm_modes;
        let mut arsenal = inv.arsenal()?;
        let repair_params = inv.append_repair(&mut arsenal, &settings)?;
        let plasma_start = inv.append_plasma(&mut arsenal, &settings)?;
        let blaster_start = inv.append_blaster(&mut arsenal, &settings)?;
        let rifle_start = inv.append_rifle(&mut arsenal, &settings)?;
        let elf_start = inv.append_elf(&mut arsenal, &settings)?;
        let lance_start = inv.append_lance(&mut arsenal, &settings)?;
        let missile_start = inv.append_missile(&mut arsenal, &settings)?;
        let target_start = inv.append_targeter(&mut arsenal, &settings)?;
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
                [&kit.name, &kit.class]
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
                name: text[0].as_ptr(),
                armour: text[1].as_ptr(),
                pack_kind: kit.pack.map_or(0, |p| p as u32 + 1),
            })
            .collect();
        let (font, atlas) = settings
            .counter_font()
            .ok_or_else(|| io::Error::other("missing HUD font"))?;
        let atlas = atlas.to_vec();
        let menu_clips = tribes::script::inventory::sounds(&inv).map_err(io::Error::other)?;
        let menu_bytes = menu_clips
            .iter()
            .map(|clip| tribes::audio::playable(clip.bytes))
            .collect::<io::Result<Vec<_>>>()?;
        let menu_sounds: Vec<_> = menu_clips
            .into_iter()
            .zip(&menu_bytes)
            .map(|(clip, bytes)| Asset {
                bytes: bytes.as_ptr(),
                len: bytes.len(),
                volume: clip.volume,
                looping: clip.looping.into(),
                event: 0,
                weapon: 0,
            })
            .collect();
        let mut inventory = Screen::new(
            &inv,
            &settings,
            ctf.as_ref().is_some_and(|o| o.endpoint.is_some()),
        )
        .map_err(io::Error::other)?;
        let mut simulation = Simulation::new(&t, &mesh, settings);
        // The simulation already has the crates' collision detail. Keep
        // their render meshes with structures when vegetation is toggled.
        let (crates, plants): (Vec<_>, Vec<_>) = plants.into_iter().partition(|s| s.is_stackable());
        inv.append_shapes(&mut mesh, crates)?;
        let structures = mesh.vertices.len();
        inv.append_shapes(&mut mesh, plants)?;
        simulation.append_vehicle_scene(&inv, &mut mesh, &t)?;
        println!(
            "{} interiors, {} static shapes, {} triangles, {} textures",
            t.instances.len(),
            t.shapes.len() + t.fixtures.len(),
            mesh.vertices.len() / 3,
            mesh.names.len()
        );
        simulation.load_cluster(&inv).map_err(io::Error::other)?;
        simulation.set_sensor_animation(&packs);
        simulation.set_target_armour(&armour);
        simulation.set_launcher_animation(&arsenal);
        let weapon = arsenal.mesh;
        let mut weapon_starts = [0; 13];
        weapon_starts[..5].copy_from_slice(&arsenal.starts);
        weapon_starts[5] = plasma_start;
        weapon_starts[6] = blaster_start;
        weapon_starts[7] = rifle_start;
        weapon_starts[8] = elf_start;
        weapon_starts[9] = lance_start;
        weapon_starts[10] = missile_start;
        weapon_starts[11] = target_start;
        weapon_starts[12] = weapon.vertices.len();
        simulation.set_mission_water(&sky);
        if let Some(rec) = &mut recording {
            simulation.prepare_replay_weapon(rec, armour[0].eye_height());
            println!("Weapon replay · N next shot");
        }
        let start_ctf = ctf.is_some();
        let mut session = String::new();
        let endpoint = ctf.as_ref().and_then(|o| o.endpoint);
        if let Some(e) = endpoint {
            session = format!("Local CTF · Team {}", if e.join { 2 } else { 1 });
        } else if let Some(live) = hunt {
            simulation.start_hunters(live).map_err(io::Error::other)?;
            println!("Hunters preview on {map}");
        } else if let Some(options) = ctf {
            simulation
                .start_ctf_on(options.team, options.solo)
                .map_err(io::Error::other)?;
            let format = if options.solo { "solo" } else { "2v2" };
            session = format!("Offline CTF {format} · Team {}", options.team as u8);
            println!("{session} on {map}");
        }
        // Keep image-state sound indices independent of mission ambience.
        let asset_count = clips.len();
        for path in simulation.ambient_paths() {
            clips.push(inv.asset(path)?);
        }
        for path in simulation.scene_emitter_paths() {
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
                let tone = i
                    .checked_sub(asset_count - sounds.len() - tones.len())
                    .and_then(|idx| tones.get(idx));
                let sound = i
                    .checked_sub(asset_count - sounds.len())
                    .and_then(|idx| sounds.get(idx));
                Asset {
                    bytes: data.as_ptr(),
                    len: data.len(),
                    volume: tone.map_or_else(|| sound.map_or(1., |s| s.volume), |t| t.0),
                    looping: (tone.is_some_and(|t| t.1) || sound.is_some_and(|s| s.looping)).into(),
                    event: sound.map_or(0, |s| s.event),
                    weapon: sound.map_or(0, |s| s.weapon as u32),
                }
            })
            .collect();
        let ambient_count = simulation.ambient_paths().len();
        let emitter_count = simulation.scene_emitter_frames().len();
        let indoor_audio = simulation.has_rooms().into();
        let mut desktop = if let Some(e) = endpoint {
            Desktop::Pair(Box::new(duel::Pair::new(simulation, map, e)?))
        } else {
            if let Some(home) = env::var_os("HOME") {
                let path =
                    Path::new(&home).join("Library/Application Support/Tribes/favourites.tsv");
                match inventory.preferences(path, simulation.inventory_team()) {
                    Ok(true) => simulation.queue_inventory(&inventory),
                    Ok(false) => {}
                    Err(e) => eprintln!("Inventory preferences: {e}"),
                }
            }
            Desktop::Single(Box::new(simulation))
        };
        let mut radio = VoiceMenu::read(&inv).map_err(io::Error::other)?;
        let buildings = Buildings {
            radio_key: radio.open_key.into(),
            radio: std::ptr::from_mut(&mut radio).cast(),
            radio_input,
            loadouts: loadouts.as_ptr(),
            loadout_count: loadouts.len(),
            inventory: std::ptr::from_mut(&mut inventory).cast(),
            inventory_event,
            menu_sounds: menu_sounds.as_ptr(),
            armour: armour.each_ref().map(|a| ArmourBuffers {
                vertices: a.vertices.as_ptr().cast(),
                count: a.vertices.len(),
                poses: a.poses.as_ptr().cast(),
                nodes: a.nodes,
                frames: a.poses.len() / a.nodes,
                pixels: a.pixels.as_ptr(),
                duration: a.duration,
                stride: a.stride,
                marker_head: a.marker_head,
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
            turret_packs: packs.turret_packs,
            sensor_model: packs.sensors,
            loader: arsenal.loader.as_ptr().cast(),
            loader_count: arsenal.loader.len(),
            missile_vertices: missiles.vertices.as_ptr().cast(),
            missile_count: missiles.vertices.len(),
            missile_split: split,
            missile_pixels: missiles.tiles.as_ptr(),
            missile_layers: missiles.names.len(),
            missile_release: release,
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
            // show_terrain runs synchronously with recording alive for the whole event loop.
            replay: recording
                .as_ref()
                .map_or(std::ptr::null(), |r| r.frames().as_ptr().cast()),
            replay_count: recording.as_ref().map_or(0, |r| r.frames().len()),
            replay_step: tribes::network::MOVE_MS as f32 / 1000.,
            replay_height: armour[0].eye_height(),
            recording: recording
                .as_ref()
                .map_or(std::ptr::null(), |r| std::ptr::from_ref(r).cast()),
            replay_audio,
            actors: replay_actors,
            start_ctf: if let Some(e) = endpoint {
                2 + u32::from(e.join)
            } else {
                (start_ctf || hunters).into()
            },
            font: &font,
            atlas: atlas.as_ptr(),
            atlas_len: atlas.len(),
            assets: assets.as_ptr(),
            asset_count,
            ambient_count,
            emitter_count,
            water_effect,
            marker: tribes::script::ctf::PlayerMarker::read(&inv).map_err(io::Error::other)?,
            indoor_audio,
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
            station_power: mesh.station_power.as_ptr(),
            station_power_count: mesh.station_power.len(),
            power_duration: mesh.power_duration,
            alarm_modes,
            lightmaps: mesh.lightmaps.as_ptr(),
            lightmap_count: mesh.lightmaps.len() / (256 * 256 * 4),
            fields: t.force_fields.boxes.as_ptr().cast(),
            field_count: t.force_fields.boxes.len(),
            field_pixels: t.force_fields.tiles.as_ptr(),
            field_layers: t.force_fields.tiles.len() / (256 * 256 * 4),
            holes: t.holes.as_ptr(),
            environment: &sky.settings,
            sky: sky.pixels.as_ptr(),
            sky_layers: sky.paths.len(),
            simulation: std::ptr::from_mut(&mut desktop).cast(),
            update: move_player,
        };
        let shader = CString::new(include_str!("../native/terrain.metal")).unwrap();
        let title = CString::new(if recording.is_some(){
            format!("Tribes  •  {map}  •  Weapon replay")
        }else if endpoint.is_some(){
            format!("Tribes  •  {map}  •  {session}    |    WASD move · V voice · Tab camera · F2 scores · Ctrl-F throw flag · Esc exit")
        }else if hunters{
            format!("Tribes  •  {map}  •  Hunters preview    |    WASD move · V voice · Tab camera · Esc exit")
        }else if start_ctf {
            format!("Tribes  •  {map}  •  {session}    |    WASD move · V voice · Tab camera · F2 scores · Ctrl-F throw flag · P camera mode · Esc exit")
        } else {format!(
            "Tribes  •  {map}    |    P player · WASD · Q/E · drag to look · L labels · B buildings · I lighting · O power · V plants/player voice · G fog · F uncap · R reset · Esc exit"
        )})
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
                tiles.len() / (256 * 256 * 4),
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

#[test]
fn ctf_options() {
    let args = |s: &str| s.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    let (map, defaults) = CtfOptions::parse(&[]).unwrap();
    assert_eq!(map, "dangerouscrossing");
    assert_eq!(defaults.team, CtfTeam::One);
    assert!(!defaults.solo);
    let local = args("katabatic --join-local 24123");
    let (map, opts) = CtfOptions::parse(&local).unwrap();
    let endpoint = opts.endpoint.unwrap();
    assert_eq!(map, "katabatic");
    assert!(endpoint.join && endpoint.port == 24123);
    let custom = args("--solo katabatic --team 2");
    let (map, opts) = CtfOptions::parse(&custom).unwrap();
    assert_eq!(map, "katabatic");
    assert_eq!(opts.team, CtfTeam::Two);
    assert!(opts.solo);
    for invalid in [
        "--team",
        "--team 3",
        "--team 1 --team 2",
        "--solo --solo",
        "--host-local 0",
        "--join-local",
        "--host-local 99999",
        "--solo --host-local 2000",
        "--join-local 2000 --team 1",
        "--host-local 2000 --join-local 2000",
        "--other",
        "a b",
    ] {
        assert!(CtfOptions::parse(&args(invalid)).is_err());
    }
}
