use std::{env, ffi::CString, io, path::Path};
use tribes::{
    combat::Weapon,
    movement::{Input, Simulation},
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
    angle: f32,
    cycle: f32,
    effects: [tribes::combat::Effect; 40],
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
        sim.reset();
    }
    let state = sim.advance(
        seconds,
        Input {
            yaw,
            pitch: out.pitch,
            select: match (buttons >> 5) & 3 {
                1 => Some(Weapon::Disc),
                2 => Some(Weapon::Chain),
                3 => Some(Weapon::Grenade),
                _ => None,
            },
            fire: buttons & 16 != 0,
            forward,
            right,
            jump: buttons & 1 != 0,
            jet: buttons & 2 != 0,
        },
    );
    let combat = state.combat;
    out.health = combat.health / 0.66;
    out.ammo = combat.ammo;
    out.events = combat.events;
    out.cooldown = combat.cooldown;
    out.respawn = combat.respawn;
    out.weapon = combat.weapon as u32;
    out.angle = combat.angle;
    out.cycle = combat.weapon.cycle();
    out.effects = combat.effects;
    out.eye = state.eye;
    out.speed = state.velocity[0].hypot(state.velocity[1]);
    out.energy = state.energy;
    out.grounded = state.grounded.into();
    out.jetting = state.jetting.into();
    1
}

#[repr(C)]
struct Asset {
    bytes: *const u8,
    len: usize,
}

#[repr(C)]
struct Buildings {
    vertices: *const f32,
    count: usize,
    structures: usize,
    pixels: *const u8,
    layers: usize,
    holes: *const u8,
    environment: *const tribes::Environment,
    sky: *const u8,
    sky_layers: usize,
    weapon: *const f32,
    weapon_starts: [usize; 4],
    weapon_pixels: *const u8,
    assets: *const Asset,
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
    let map = match args.as_slice() {
        [cmd] if cmd == "inventory" => None,
        [cmd] if cmd == "view" => Some("raindance"),
        [cmd, map] if cmd == "view" => Some(map.as_str()),
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "usage: tribes inventory | tribes view [raindance|titan]",
            ))
        }
    };
    let inv = Inventory::load(Path::new(INSTALLER))?;
    println!(
        "{} streams, {} archives, {} entries",
        inv.streams, inv.archives, inv.entries
    );
    if let Some(map) = map {
        let t = inv.terrain(map)?;
        let sky = inv.sky(map)?;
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
        let structures = mesh.vertices.len();
        let mut simulation = Simulation::new(&t, &mesh);
        inv.append_shapes(&mut mesh, plants)?;
        println!(
            "{} interiors, {} static shapes, {} triangles, {} textures",
            t.instances.len(),
            t.shapes.len(),
            mesh.vertices.len() / 3,
            mesh.names.len()
        );
        let arsenal = inv.arsenal()?;
        let weapon = arsenal.mesh;
        simulation.set_water(sky.settings);
        let media = tribes::player_assets(&inv)?
            .into_iter()
            .map(tribes::audio::playable)
            .collect::<io::Result<Vec<_>>>()?;
        let assets: Vec<_> = media
            .iter()
            .map(|data| Asset {
                bytes: data.as_ptr(),
                len: data.len(),
            })
            .collect();
        let buildings = Buildings {
            weapon: weapon.vertices.as_ptr().cast(),
            weapon_starts: arsenal.starts,
            weapon_pixels: weapon.tiles.as_ptr(),
            assets: assets.as_ptr(),
            vertices: mesh.vertices.as_ptr().cast(),
            count: mesh.vertices.len(),
            structures,
            pixels: mesh.tiles.as_ptr(),
            layers: mesh.names.len(),
            holes: t.holes.as_ptr(),
            environment: &sky.settings,
            sky: sky.pixels.as_ptr(),
            sky_layers: sky.paths.len(),
            simulation: std::ptr::from_mut(&mut simulation).cast(),
            update: move_player,
        };
        let shader = CString::new(include_str!("../native/terrain.metal")).unwrap();
        let title = CString::new(format!(
            "Tribes  •  {map}    |    P player · WASD · Q/E · drag to look · L labels · B buildings · V plants · G fog · F uncap · R reset · Esc exit"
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
