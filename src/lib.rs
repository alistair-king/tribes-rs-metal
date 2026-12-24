mod archive;
pub mod audio;
mod casing;
mod collision;
pub mod combat;
mod debris;
mod environment;
mod fire;
mod generator;
mod image_state;
mod interior;
mod material;
pub mod movement;
mod navigation;
pub mod network;
mod station;
pub use environment::rain::Rain;
pub use environment::{emitter::EmitterFrame, Environment, LiquidType, Sky};
#[cfg(test)]
mod baseline;
pub mod engine;
pub mod script;
pub mod settings;
mod shape;
mod targets;
mod trail;
use archive::{checksum, inflate};
pub use interior::{Instance, Mesh};
pub use material::Materials;
pub use shape::armour::TargetPose;
pub use shape::{Armour, Arsenal, GrenadeModel, Shape};
use std::{
    collections::BTreeMap,
    io::{self, Read},
    path::Path,
};
pub use targets::TargetFrame;

pub const INSTALLER: &str = "original/tribes2gsi.exe";
const OFFSET: usize = 15017;
const MIB: usize = 1024 * 1024;
const STREAM_LIMIT: usize = 160 * MIB;
const ENTRY_LIMIT: usize = 32 * MIB;

fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

// Decompress directly from a slice so a decoder cannot consume the next CRC.
fn stream(input: &[u8], limit: usize) -> io::Result<(Vec<u8>, usize)> {
    let (bytes, end) = inflate(input, limit)?;
    let crc = checksum(&bytes).to_le_bytes();
    let tail = &input[end..];
    if tail.starts_with(&crc) {
        return Ok((bytes, end + 4));
    }
    if tail.first() == Some(&0) && tail[1..].starts_with(&crc) {
        return Ok((bytes, end + 5));
    }
    Err(invalid("missing or incorrect stream CRC"))
}

#[derive(Default)]
pub struct Inventory {
    compass_strokes: Vec<u8>,
    radio_frequencies: Vec<u32>,
    pub streams: usize,
    pub archives: usize,
    pub entries: usize,
    pub counts: BTreeMap<String, usize>,
    resources: BTreeMap<String, Vec<u8>>,
    message_audio: std::sync::Arc<BTreeMap<String, audio::MessageClip>>,
}

fn terrain_field<'a>(text: &'a str, key: &str) -> io::Result<&'a str> {
    let block = text
        .split_once("new TerrainBlock(")
        .and_then(|(_, s)| s.split_once('}'))
        .ok_or_else(|| invalid("missing TerrainBlock"))?
        .0;

    block
        .lines()
        .find_map(|line| {
            let (k, v) = line.split_once('=')?;
            (k.trim() == key).then(|| v.trim().trim_end_matches(';').trim_matches('"'))
        })
        .ok_or_else(|| invalid(&format!("missing {key}")))
}

impl Inventory {
    pub fn load(path: &Path) -> io::Result<Self> {
        Self::scan(path, &mut |_, _| {})
    }

    /// Visit scripts in archive order, including duplicate paths. No script is executed.
    pub fn visit_scripts(path: &Path, mut visit: impl FnMut(&str, &[u8])) -> io::Result<()> {
        Self::scan(path, &mut visit).map(drop)
    }

    fn scan(path: &Path, visit: &mut impl FnMut(&str, &[u8])) -> io::Result<Self> {
        Self::scan_with_radio(path, false, visit)
    }

    fn scan_with_radio(
        path: &Path,
        radio: bool,
        visit: &mut impl FnMut(&str, &[u8]),
    ) -> io::Result<Self> {
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take((640 * MIB + 1) as u64)
            .read_to_end(&mut bytes)?;
        if bytes.len() <= OFFSET || bytes.len() > 640 * MIB {
            return Err(invalid("invalid installer size"));
        }
        let mut result = Self::default();
        let mut budget = 4096usize * MIB;
        let mut pos = OFFSET;
        while pos < bytes.len() {
            let (data, consumed) = stream(&bytes[pos..], budget.min(STREAM_LIMIT))
                .map_err(|err| invalid(&format!("stream {} at {pos}: {err}", result.streams)))?;
            budget -= data.len();
            pos += consumed;
            result.streams += 1;
            if data.starts_with(b"PK\x03\x04") {
                result.archive(&data, &mut budget, radio, visit)?;
            } else if data.len() == 4_354_048
                && data.starts_with(b"MZ")
                && data[0x37a880..].starts_with(b"HudCompass\0")
            {
                // Static byte frequencies used by the stock network string
                // codec (VA 0x7563dc). Never run the supplied executable.
                if radio {
                    result.radio_frequencies = data[0x354bdc..0x354fdc]
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|v| u32::from_le_bytes(*v))
                        .collect();
                }
                // Stock HudCompass static drawing data (VA 0x77bea0). Keep only
                // the counted paths, never load or execute the Windows image.
                result
                    .compass_strokes
                    .extend_from_slice(&data[0x37a6a0..0x37a7e0]);
            } else if data.get(..256).is_some_and(|header| {
                header
                    .windows(b"Tribes 2 startup".len())
                    .any(|s| s == b"Tribes 2 startup")
            }) {
                // The base startup script is a loose installer stream outside the VL2s.
                result.resources.insert("startup.cs".into(), data);
            }
        }
        if result.streams != 215 || result.archives != 19 {
            return Err(invalid("incomplete or unsupported base installer"));
        }
        Ok(result)
    }

    fn archive(
        &mut self,
        data: &[u8],
        budget: &mut usize,
        radio: bool,
        visit: &mut impl FnMut(&str, &[u8]),
    ) -> io::Result<()> {
        self.archives += 1;
        archive::visit(data, budget, |name, bytes| {
            self.entries += 1;
            if let Some(ext) = Path::new(&name).extension().and_then(|e| e.to_str()) {
                *self.counts.entry(ext.to_owned()).or_default() += 1;
                if ext == "cs" {
                    visit(&name, &bytes);
                }
                if (name.starts_with("audio/voice/male1/")
                    || radio && name.starts_with("audio/voice/"))
                    && ext == "wav"
                    || name == "audio/fx/powered/station_denied.wav"
                    || name == "audio/fx/powered/nexus_deny.wav"
                    || name == "audio/voice/announcer/ann.gameover.wav"
                    || name.starts_with("audio/fx/vehicles/mount") && ext == "wav"
                {
                    std::sync::Arc::make_mut(&mut self.message_audio)
                        .entry(name[6..].to_string())
                        .or_insert_with(|| bytes.clone().into());
                }
                if ext == "wav" && name.starts_with("audio/fx/misc/") {
                    std::sync::Arc::make_mut(&mut self.message_audio)
                        .entry(name[6..].to_string())
                        .or_insert_with(|| bytes.into());
                    return Ok(());
                }
                if ext == "dml"
                    || (ext == "cs"
                        && (name.starts_with("scripts/turrets/")
                            || script::tr2::selected(&name)
                            || matches!(
                                name.as_str(),
                                "scripts/ctfgame.cs"
                                    | "scripts/forcefield.cs"
                                    | "scripts/singleplayergame.cs"
                                    | "scripts/deathmessages.cs"
                                    | "scripts/huntersgame.cs"
                                    | "scripts/aihunters.cs"
                                    | "scripts/markers.cs"
                                    | "scripts/objectivehud.cs"
                                    | "scripts/debriefgui.cs"
                                    | "scripts/commondialogs.cs"
                                    | "console_end.cs"
                                    | "scripts/hud.cs"
                                    | "scripts/scorescreen.cs"
                                    | "scripts/controldefaults.cs"
                                    | "scripts/clientdefaults.cs"
                                    | "scripts/aictf.cs"
                                    | "scripts/aidefaulttasks.cs"
                                    | "scripts/aichat.cs"
                                    | "scripts/chatmenuhud.cs"
                                    | "scripts/voicebinds.cs"
                                    | "scripts/cannedchatitems.cs"
                                    | "scripts/aiobjectivebuilder.cs"
                                    | "scripts/aiobjectives.cs"
                                    | "scripts/aiinventory.cs"
                                    | "scripts/inventoryhud.cs"
                            )))
                    || (ext == "bmp" && name.starts_with("textures/"))
                    || (ext == "png"
                        && (name.starts_with("textures/nef5/")
                            || name.starts_with("textures/nef_tr2_red_")
                            || name.starts_with("textures/redplanet_")))
                    || name == "gui/playgui.gui"
                    || name == "gui/chatdlg.gui"
                    || name == "gui/debriefgui.gui"
                    || matches!(
                        name.as_str(),
                        "audio/gui/buttondown.wav"
                            | "audio/gui/buttonover.wav"
                            | "audio/gui/inventory_on.wav"
                            | "audio/gui/inventory_off.wav"
                            | "audio/gui/inventory_hum.wav"
                    )
                    || (name.starts_with("textures/gui/bg_") && ext == "png")
                    || name == "gui/messageboxdlg.gui"
                    || name == "textures/gui/dlg_box.png"
                    || (name.starts_with("textures/gui/shll_field_") && ext == "png")
                    || matches!(
                        name.as_str(),
                        "textures/gui/shll_frame_end.png"
                            | "textures/gui/shll_frame_edge.png"
                            | "textures/gui/shll_fieldgrade.png"
                            | "textures/gui/shll_fieldfill.png"
                    )
                    || matches!(
                        name.as_str(),
                        "textures/gui/shll_tabbutton.png"
                            | "textures/gui/shll_tabframegrad.png"
                            | "textures/gui/shll_titletab.png"
                            | "textures/gui/shll_pulldown.png"
                            | "textures/gui/shll_pulldownbar_rol.png"
                    )
                    || (name.starts_with("textures/gui/shll_pulldown_") && ext == "png")
                    || name == "textures/gui/shll_button.png"
                    || name == "textures/gui/shll_entryfield.png"
                    || (name.starts_with("textures/gui/shll_scroll_vert") && ext == "png")
                    || name == "gui/huddlgs.gui"
                    || matches!(
                        name.as_str(),
                        "textures/gui/hud_new_cog.png"
                            | "textures/gui/hud_new_compass.png"
                            | "textures/gui/hud_new_ping.png"
                            | "textures/gui/hud_new_scorewindow.png"
                    )
                    || name == "textures/gui/hud_retrng.png"
                    || name == "textures/gui/hud_chatpagedown.png"
                    || (name.starts_with("textures/gui/hud_new_window_") && ext == "png")
                    || name == "gui/guiprofiles.cs"
                    || (ext == "gft" && name.starts_with("fonts/"))
                    || PLAYER_PATHS.contains(&name.as_str())
                    || (ext == "wav"
                        && (name.starts_with("audio/fx/weapons/")
                            || name.starts_with("audio/fx/vehicles/mpb_")
                            || name.starts_with("audio/fx/vehicles/shrike_")
                            || name.starts_with("audio/fx/vehicles/crash_")
                            || name.starts_with("audio/fx/powered/")
                            || name.starts_with("audio/fx/packs/")
                            || name.starts_with("audio/fx/explosions/")
                            || name.starts_with("audio/fx/armor/")
                            || name.starts_with("audio/fx/environment/")))
                    || (name.starts_with("scripts/") && name.ends_with("propmap.cs"))
                    || (ext == "png"
                        && (name.contains("/skies/") || name.starts_with("textures/liquidtiles/")))
                    || name.starts_with("textures/precipitation/")
                    || name == "textures/particletest.png"
                    || name == "textures/special/smoke/bigsmoke.png"
                    || name == "textures/special/smoke/smoke_001.png"
                    || name == "textures/special/shockwave4.png"
                    || name == "textures/flarebase.png"
                    || name == "textures/flaremod.png"
                    || name == "textures/special/flarespark.png"
                    || name == "textures/special/redflare.png"
                    || name == "textures/special/redbump2.png"
                    || matches!(
                        name.as_str(),
                        "textures/special/blasterbolt.png"
                            | "textures/special/blasterboltcross.png"
                            | "textures/special/landspikebolt.png"
                            | "textures/special/landspikeboltcross.png"
                            | "textures/special/blasterhit.png"
                            | "textures/special/sniper00.png"
                            | "textures/special/elfbeam.png"
                            | "textures/special/shocklightning01.png"
                            | "textures/special/shocklightning02.png"
                            | "textures/special/elflightning.png"
                            | "textures/special/nonlingradient.png"
                            | "textures/special/pulse.png"
                            | "textures/special/flare.png"
                    )
                    || name == "textures/special/gradient.png"
                    || name == "textures/special/stationlight.png"
                    || name == "textures/special/crescent3.png"
                    || name == "textures/special/bubbles.png"
                    || name == "textures/special/smoke/smoke_001.png"
                    || name == "textures/special/underwaterspark.png"
                    || name == "textures/special/bigspark.png"
                    || name == "textures/special/spark00.png"
                    || name == "textures/special/crescent4.png"
                    || name == "textures/special/shrikebolt.png"
                    || name == "textures/special/shrikeboltcross.png"
                    || name == "textures/special/tracer00.png"
                    || name == "textures/special/tracercross.png"
                    || (ext == "png" && name.starts_with("textures/special/bullethole"))
                    || name == "textures/special/droplet.png"
                    || name == "textures/special/water2.png"
                    || name == "textures/skins/dcase00.ifl"
                    || name == "textures/special/cloaktexture.png"
                    || name == "textures/special/jetexhaust02.png"
                    || (ext == "ifl" && name.starts_with("textures/skins/"))
                    || ext == "dts"
                    || name.ends_with("_male_root.dsq")
                    || name.ends_with("_male_forward.dsq")
                    || name.ends_with("_male_side.dsq")
                    || name.ends_with("_male_back.dsq")
                    || name.ends_with("_male_lookde.dsq")
                    || name.ends_with("_male_ski.dsq")
                    || name.ends_with("_male_jump.dsq")
                    || name.ends_with("_male_standjump.dsq")
                    || name.ends_with("_male_jet.dsq")
                    || name.ends_with("_male_fall.dsq")
                    || name.ends_with("_male_land.dsq")
                    || (name.contains("_male_die") && name.ends_with(".dsq") && !bytes.is_empty())
                    || (ext == "png" && name.starts_with("textures/skins/"))
                    || ext == "dif"
                    || ext == "nav"
                    || ((name.starts_with("audio/voice/male1/gbl.")
                        || name.starts_with("audio/voice/male1/avo.deathcry_"))
                        && ext == "wav")
                    || (ext == "png"
                        && (name.starts_with("textures/lava/")
                            || name.starts_with("textures/badlands/")
                            || name.starts_with("textures/desert/")
                            || name.starts_with("textures/ice/")
                            || name.starts_with("textures/lush/")))
                {
                    self.resources.entry(name).or_insert(bytes);
                    return Ok(());
                }
                let texture = ext == "png"
                    && (name.starts_with("textures/terrain/")
                        || name.starts_with("textures/details/"));
                if (texture || matches!(ext, "mis" | "ter" | "spn"))
                    && self.resources.get(&name).is_some_and(|old| old != &bytes)
                {
                    return Err(invalid(&format!("ambiguous override for {name}")));
                }
                if texture || matches!(ext, "mis" | "ter" | "spn") {
                    self.resources.insert(name, bytes);
                }
            }
            Ok(())
        })
    }

    fn mission(&self, map: &str) -> io::Result<&[u8]> {
        let name = map.to_ascii_lowercase();
        let map = match name.as_str() {
            "raindance" | "raindance_nef" => "raindance_nef",
            "titan" => "titan",
            "archipelago" => "archipelago",
            m if script::ctf::NAV_MAPS.contains(&m)=>m,
            "alcatraz" => "alcatraz",
            "training1" => "training1",
            "training3" => "training3",
            "dangerouscrossing" | "dangerouscrossing_nef" | "dangerous crossing" => {
                "dangerouscrossing_nef"
            }
            m if self.resources.get(&format!("missions/{m}.mis")).is_some_and(|b|script::tr2::is_mission(b)) => m,
            _ => {
                return Err(invalid(
                    "expected a TR2 mission, raindance, titan, archipelago, a supported CTF map, alcatraz, training1, training3 or dangerouscrossing",
                ))
            }
        };
        self.resources
            .get(&format!("missions/{map}.mis"))
            .map(Vec::as_slice)
            .ok_or_else(|| invalid("missing mission"))
    }
    pub fn recording_map<'a>(&self, path: &'a Path) -> io::Result<&'a str> {
        path.file_stem()
            .and_then(|s| s.to_str())
            .and_then(|name| {
                // Preserve exact dotted map components, then try match titles
                // such as "TWL CTF - Team A vs Team B - Katabatic - Tower HO".
                name.split('.')
                    .chain(name.split(|c: char| !c.is_alphanumeric() && c != '_'))
                    .filter(|part| !part.is_empty())
                    .find(|part| {
                        self.resources
                            .contains_key(&format!("missions/{}.mis", part.to_ascii_lowercase()))
                    })
            })
            .ok_or_else(|| {
                invalid("no installed mission in filename, specify tribes play FILE MAP")
            })
    }

    /// Match the recorded terrain to installed mission definitions. A map
    /// filename and its terrain filename need not have the same stem.
    pub fn replay_map<'a>(&'a self, path: &'a Path, terrain: Option<&str>) -> io::Result<&'a str> {
        let Some(terrain) = terrain else {
            return self.recording_map(path);
        };
        let mut candidates = Vec::new();
        for (key, bytes) in self.resources.range("missions/".to_string()..) {
            let Some(file) = key.strip_prefix("missions/") else {
                break;
            };
            let Some(map) = file.strip_suffix(".mis") else {
                continue;
            };
            let text = String::from_utf8_lossy(bytes);
            if terrain_field(&text, "terrainFile")
                .is_ok_and(|name| name.eq_ignore_ascii_case(terrain))
            {
                candidates.push(map);
            }
        }
        if let [only] = candidates.as_slice() {
            return Ok(*only);
        }
        if candidates.is_empty() {
            return Err(invalid(&format!("no installed mission uses recorded terrain {terrain}. Install the matching map or specify tribes play FILE MAP")));
        }
        if let Ok(hint) = self.recording_map(path) {
            if let Some(&map) = candidates.iter().find(|m| m.eq_ignore_ascii_case(hint)) {
                return Ok(map);
            }
        }
        if let Some((stem, _)) = terrain.rsplit_once('.') {
            if let Some(&map) = candidates.iter().find(|m| m.eq_ignore_ascii_case(stem)) {
                return Ok(map);
            }
        }
        Err(invalid(&format!(
            "multiple missions use {terrain} ({}), specify tribes play FILE MAP",
            candidates.join(", ")
        )))
    }

    /// Load the recorded scene without starting a new round.
    pub fn replay_scene(&self, map: &str) -> io::Result<(Terrain, Sky)> {
        let mission = self
            .resources
            .get(&format!("missions/{}.mis", map.to_ascii_lowercase()))
            .ok_or_else(|| invalid("recorded mission is not installed"))?;
        // Bind fixed CTF equipment and its collision hulls without starting a
        // match. Keep the static scene available for unsupported missions.
        let terrain = if script::ctf::is_mission(mission) {
            self.terrain_for(mission, false).or_else(|err| {
                eprintln!("Replay using static equipment: {err}");
                self.terrain_for(mission, true)
            })?
        } else {
            self.terrain_for(mission, true)?
        };
        Ok((terrain, self.mission_sky(mission)?))
    }
    pub fn terrain(&self, map: &str) -> io::Result<Terrain> {
        self.terrain_for(self.mission(map)?, false)
    }
    pub fn hunters(&self, map: &str) -> io::Result<(Terrain, Sky, script::hunters::Live)> {
        self.hunters_with_options(map, Default::default())
    }
    pub fn hunters_with_options(
        &self,
        map: &str,
        host: script::hunters::HostOptions,
    ) -> io::Result<(Terrain, Sky, script::hunters::Live)> {
        let mission = self
            .resources
            .get(&format!("missions/{}.mis", map.to_ascii_lowercase()))
            .filter(|b| script::mission::supports(b, "Hunters"))
            .ok_or_else(|| invalid("expected a Hunters map from check-hunters"))?;
        let mut t = self.terrain_for(mission, true)?;
        let (live, fixtures) =
            script::hunters::Live::load(self, mission, host, &mut t).map_err(|e| invalid(&e))?;
        t.fixtures = fixtures;
        t.pickups = live.pickups().to_vec();
        t.flag = Some(live.flag_model().clone());
        Ok((t, self.mission_sky(mission)?, live))
    }
    fn terrain_for(&self, mission: &[u8], hunters: bool) -> io::Result<Terrain> {
        let text = String::from_utf8_lossy(mission);
        let field = |key: &str| terrain_field(&text, key);
        let file = field("terrainFile")?.to_ascii_lowercase();
        let data = self
            .resources
            .get(&format!("terrains/{file}"))
            .ok_or_else(|| invalid("missing terrain dependency"))?;
        let number = |s: &str| {
            s.parse::<f32>()
                .ok()
                .filter(|x| x.is_finite())
                .ok_or_else(|| invalid("bad terrain coordinate"))
        };
        let spacing = number(field("squareSize")?)?;
        let origin = field("position")?
            .split_whitespace()
            .map(number)
            .collect::<io::Result<Vec<_>>>()?
            .try_into()
            .map_err(|_| invalid("invalid position"))?;
        if spacing <= 0.0 || field("scale")? != "1 1 1" || field("rotation")? != "1 0 0 0" {
            return Err(invalid("unsupported terrain transform"));
        }
        // Archipelago (v2) shares the v3 height, name and weight layout.
        if !matches!(data.first(), Some(2 | 3)) || data.len() < 1 + 65536 * 3 {
            return Err(invalid("unsupported or truncated terrain"));
        }
        let heights: Vec<f32> = data[1..131073]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_le_bytes(*b) as f32 / 32.0)
            .collect();
        let materials = Materials::parse(data, field("detailTexture")?)?;
        let holes = empty_squares(field("emptySquares").unwrap_or(""))?;
        let (shapes, powered) = Shape::parse(&text, self)?;
        // These TSStatic props have authored collision details independent
        // of their visual mesh, also needed in headless simulations.
        let mut crate_hulls = Vec::new();
        for shape in shapes.iter().filter(|s| s.is_stackable()) {
            crate_hulls.extend(self.fixture_collision(shape)?);
        }
        let (generator_shapes, stations): (Vec<_>, Vec<_>) = powered
            .into_iter()
            .partition(|s| s.file == "generatorlarge");
        let mut station_sources = Vec::new();
        let mut station_groups = interior::power::Layout::default();
        let mut instances = Instance::parse(&text)?;
        let generators = interior::power::read(
            &text,
            &mut instances,
            &mut station_sources,
            &mut station_groups,
        )?;
        if stations.len() != station_sources.len() {
            return Err(invalid("inconsistent station groups"));
        }
        if generator_shapes.len() != generators.len()
            || generator_shapes
                .iter()
                .zip(&generators)
                .any(|(s, g)| s.position != g[..3])
        {
            return Err(invalid("inconsistent generator transforms"));
        }
        let mut landmarks: Vec<_> = instances.iter().filter_map(Instance::landmark).collect();
        for pad in shapes.iter().filter(|s| s.file == "vehicle_pad.dts") {
            let [x, y, z] = pad.position;
            landmarks.push([x, y, z, 4.]);
        }
        // Map-specific overlooks also give P a dry surface for placement.
        let ctf = if !hunters && script::ctf::is_mission(mission) {
            Some(
                script::ctf::Live::new(self, mission, &file, spacing, &heights, &generators)
                    .map_err(|e| invalid(&e))?,
            )
        } else {
            None
        };
        let mut tr2 = None;
        let mut flag = None;
        let mut fixtures = ctf
            .as_ref()
            .map(|mode| mode.stands.clone())
            .unwrap_or_default();
        let (start_eye, start_yaw) = match file.as_str() {
            _ if hunters => script::ctf::observer(mission).map_err(|e| invalid(&e))?,
            _ if script::tr2::is_mission(mission) => {
                let preview =
                    script::tr2::preview(&self.resources, mission).map_err(|e| invalid(&e))?;
                fixtures = preview.fixtures;
                tr2 = Some(preview.live);
                // The home item is non-colliding, so append it after simulation setup.
                flag = Some(preview.flag);
                (preview.eye, preview.yaw)
            }
            // Look along the southeast bridge towards the central ridge.
            "dangerouscrossing_nef.ter" => ([246., -261., 131.], -57.135_f32.to_radians()),
            _ if script::ctf::NAV_MAPS.contains(&file.trim_end_matches(".ter")) => {
                script::ctf::observer(mission).map_err(|e| invalid(&e))?
            }
            "archipelago.ter" => ([0., -288., 250.], 0.),
            // Overlooks near the two supplied training drop points.
            "training1.ter" => ([1301.77, -832.202, 98.], -63_f32.to_radians()),
            "training3.ter" => ([-4001.6, 2505.01, 220.], -40_f32.to_radians()),
            "alcatraz.ter" => ([349., -640., 280.], 0.),
            "raindance_nef.ter" => ([-155., -380., 155.], 0.),
            _ => ([-343., -55., 227.], 0.),
        };
        let force_fields = settings::force_field::read(self, &text, &station_groups.field_sources)
            .map_err(|e| invalid(&e))?;
        Ok(Terrain {
            force_fields,
            crate_hulls,
            visuals: Vec::new(),
            pickups: Vec::new(),
            nexus: Vec::new(),
            vehicles: shape::VehicleSpawn::parse(&text)?,
            rain: environment::rain::MissionRain::read(&text)?,
            emitters: environment::emitter::read(&text, self)?,
            start_eye,
            start_yaw,
            origin,
            spacing,
            heights,
            materials,
            landmarks,
            stations,
            station_sources,
            station_groups,
            generator_shapes,
            generators,
            instances,
            shapes,
            fixtures,
            tr2,
            ctf,
            flag,
            flag_skins: Vec::new(),
            holes,
        })
    }
}

impl Terrain {
    pub fn configure_player(
        &self,
        inv: &Inventory,
        settings: &mut settings::Settings,
    ) -> io::Result<()> {
        if let Some(live) = &self.tr2 {
            live.configure(inv, settings).map_err(|e| invalid(&e))?;
        }
        Ok(())
    }
}
pub struct Terrain {
    pub force_fields: settings::force_field::Fields,
    pub(crate) crate_hulls: Vec<[collision::V; 3]>,
    pub(crate) visuals: Vec<Shape>,
    pub(crate) pickups: Vec<Shape>,
    pub(crate) nexus: Vec<(usize, Shape)>,
    pub(crate) flag: Option<Shape>,
    pub(crate) flag_skins: Vec<String>,
    pub(crate) ctf: Option<script::ctf::Live>,
    pub(crate) tr2: Option<script::tr2::Live>,
    pub(crate) vehicles: Vec<shape::VehicleSpawn>,
    pub(crate) rain: Option<environment::rain::MissionRain>,
    emitters: Vec<environment::emitter::Emitter>,
    pub start_eye: [f32; 3],
    pub start_yaw: f32,
    pub origin: [f32; 3],
    pub spacing: f32,
    pub heights: Vec<f32>,
    pub materials: Materials,
    // XYZ in mission coordinates, then the label index used by the native overlay.
    pub holes: Vec<u8>,
    pub shapes: Vec<Shape>,
    pub fixtures: Vec<Shape>,
    /// XYZ and the bit mask of generators in the same mission group.
    pub generators: Vec<[f32; 4]>,
    pub stations: Vec<Shape>,
    pub station_sources: Vec<u8>,
    pub(crate) station_groups: interior::power::Layout,
    generator_shapes: Vec<Shape>,
    pub instances: Vec<Instance>,
    pub landmarks: Vec<[f32; 4]>,
}

fn empty_squares(runs: &str) -> io::Result<Vec<u8>> {
    let mut mask = vec![0; 65536];
    for run in runs.split_whitespace() {
        let packed = run
            .parse::<u32>()
            .map_err(|_| invalid("bad emptySquares run"))?;
        let start = (packed & 65535) as usize;
        let len = (packed >> 16) as usize;
        mask.get_mut(start..start + len)
            .ok_or_else(|| invalid("emptySquares exceeds map"))?
            .fill(1);
    }
    Ok(mask)
}

// HUD images and death cry, followed at load time by scripted sounds.
pub const PLAYER_IMAGES: usize = 56;
const PLAYER_PATHS: [&str; PLAYER_IMAGES + 1] = [
    "textures/gui/ret_disc.png",
    "textures/gui/hud_armbar.png",
    "textures/gui/hud_ergbar.png",
    "textures/gui/hud_armbaricon.png",
    "textures/gui/hud_ergbaricon.png",
    "textures/gui/hud_disc.png",
    "textures/gui/hud_chaingun.png",
    "textures/gui/hud_grenlaunch.png",
    "textures/gui/ret_chaingun.png",
    "textures/gui/ret_grenade.png",
    "textures/gui/hud_mortor.png",
    "textures/gui/ret_mortor.png",
    "textures/gui/hud_new_packrepair_armed.png",
    "textures/gui/hud_new_packshield.png",
    "textures/gui/hud_new_packshield_armed.png",
    "textures/gui/hud_new_packcloak.png",
    "textures/gui/hud_new_packcloak_armed.png",
    "textures/gui/hud_new_packsensjam.png",
    "textures/gui/hud_new_packsensjam_armed.png",
    "textures/gui/hud_ping.png",
    "textures/gui/hud_new_packrepair.png",
    "textures/gui/hud_new_packammo.png",
    "textures/gui/hud_new_packenergy.png",
    "textures/gui/hud_new_packinventory.png",
    "textures/gui/hud_new_packmotionsens.png",
    "textures/gui/hud_new_packradar.png",
    "textures/gui/hud_new_panel.png",
    "textures/gui/hud_new_weaponselect.png",
    "textures/gui/hud_infinity.png",
    "textures/gui/hud_handgren.png",
    "textures/gui/hud_mine.png",
    "textures/gui/hud_beacon.png",
    "textures/gui/hud_medpack.png",
    "textures/gui/hud_plasma.png",
    "textures/gui/ret_plasma.png",
    "textures/gui/hud_blaster.png",
    "textures/gui/ret_blaster.png",
    "textures/gui/hud_sniper.png",
    "textures/gui/hud_ret_sniper.png",
    "textures/gui/hud_elfgun.png",
    "textures/gui/ret_elf.png",
    "textures/gui/hud_shocklance.png",
    "textures/gui/hud_ret_shocklance.png",
    "textures/gui/hud_targetlaser.png",
    "textures/gui/hud_ret_targlaser.png",
    "textures/gui/hud_missiles.png",
    "textures/gui/ret_missile.png",
    "textures/gui/hud_new_packsatchel.png",
    "textures/gui/hud_satchel_unarmed.png",
    "textures/gui/hud_satchel_armed.png",
    "textures/small_triangle.png",
    "textures/commander/miniicons/com_flag_grey.png",
    "textures/gui/beacon_base.png",
    "textures/gui/crosshairs.png",
    "textures/gui/hud_new_packturretout.png",
    "textures/gui/hud_new_packturretin.png",
    "audio/voice/male1/avo.deathcry_01.wav",
];
pub fn player_assets<'a>(
    inv: &'a Inventory,
    settings: &settings::Settings,
) -> io::Result<Vec<&'a [u8]>> {
    let bank = settings
        .projectile_sounds
        .as_ref()
        .ok_or_else(|| invalid("missing projectile sounds"))?;
    PLAYER_PATHS
        .into_iter()
        .enumerate()
        .map(|(i, path)| {
            let Some(scripts) = &settings.equipment else {
                return path;
            };
            match i {
                19 => scripts.indicator.bitmap.as_str(),
                _ => path,
            }
        })
        .chain(settings.ground.paths.iter().map(String::as_str))
        .chain(
            bank.flight
                .iter()
                .chain(&bank.impacts)
                .map(|s| s.path.as_str()),
        )
        .chain(settings.generator.iter().map(|g| g.sound.path.as_str()))
        .chain(
            settings
                .repair
                .iter()
                .flat_map(|r| r.sounds.iter().map(String::as_str)),
        )
        .chain(settings.generator.iter().map(|g| g.hum.path.as_str()))
        .chain(settings.station.iter().map(|s| s.sound.as_str()))
        .chain(
            settings
                .toss
                .iter()
                .flat_map(|t| [t.sound.as_str(), t.pickup_sound.as_str()]),
        )
        .chain(settings.cloak.iter().map(|c| c.active.sound.as_str()))
        .chain(
            settings
                .sensor_packs
                .iter()
                .flatten()
                .map(|p| p.sound.as_str()),
        )
        .chain(settings.sensor_fx.iter().map(|fx| fx.sound.path.as_str()))
        .chain(settings.jammer.iter().map(|j| j.active.sound.as_str()))
        .chain(settings.shield.iter().map(|s| s.sound.as_str()))
        .chain(
            settings
                .station
                .iter()
                .filter_map(|s| s.field.as_ref())
                .flat_map(|f| [f.deploy_sound.path.as_str(), f.sound.path.as_str()]),
        )
        .chain(settings.turret_deploy.iter().map(|s| s.path.as_str()))
        .chain(settings.seeker.iter().map(|r| r.flare.toss.path.as_str()))
        .chain(settings.client_tones().iter().map(|s| s.path.as_str()))
        .chain(settings.sounds.iter().map(|s| s.path.as_str()))
        .map(|path| inv.asset(path))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_empty_square_runs() {
        let mask = empty_squares("196610").unwrap();
        assert_eq!(&mask[..6], &[0, 0, 1, 1, 1, 0]);
        assert!(empty_squares("196607").is_err());
    }

    fn fixture(bytes: &[u8], pad: bool) -> Vec<u8> {
        // Final uncompressed DEFLATE block with LEN and NLEN.
        let n = u16::try_from(bytes.len()).unwrap();
        let mut data = vec![1];
        data.extend(n.to_le_bytes());
        data.extend((!n).to_le_bytes());
        data.extend(bytes);
        if pad {
            data.push(0);
        }
        data.extend(checksum(bytes).to_le_bytes());
        data
    }

    #[test]
    fn consumes_exactly_one_stream() {
        for pad in [false, true] {
            let mut data = fixture(b"first", pad);
            let end = data.len();
            data.extend(fixture(b"second", false));
            assert_eq!(stream(&data, 5).unwrap(), (b"first".to_vec(), end));
            assert_eq!(stream(&data[end..], 6).unwrap().0, b"second");
        }
        let zero = fixture(b"", false);
        assert_eq!(stream(&zero, 0).unwrap().1, zero.len());
    }

    #[test]
    fn rejects_corruption_and_overflow() {
        let mut data = fixture(b"test", false);
        for n in 0..data.len() {
            assert!(stream(&data[..n], 4).is_err());
        }
        assert!(stream(&data, 3).is_err());
        *data.last_mut().unwrap() ^= 1;
        assert!(stream(&data, 4).is_err());
    }

    #[test]
    fn replay_uses_terrain_before_filename() {
        let mut inv = Inventory::default();
        for (name, terrain) in [
            ("foo", "Shared.ter"),
            ("bar", "Shared.ter"),
            ("beggarsrun", "BeggarsRun.ter"),
            ("custom", "Other.ter"),
        ] {
            inv.resources.insert(
                format!("missions/{name}.mis"),
                format!("new TerrainBlock(Terrain) {{\nterrainFile = \"{terrain}\";\n}};")
                    .into_bytes(),
            );
        }
        let path = Path::new("bk.beggars.HO.rec");
        assert_eq!(
            inv.replay_map(path, Some("beggarsrun.ter")).unwrap(),
            "beggarsrun"
        );
        assert_eq!(
            inv.replay_map(Path::new("foo.rec"), Some("Other.ter"))
                .unwrap(),
            "custom"
        );
        assert_eq!(inv.replay_map(Path::new("foo.rec"), None).unwrap(), "foo");
        assert_eq!(
            inv.replay_map(Path::new("bar.rec"), Some("Shared.ter"))
                .unwrap(),
            "bar"
        );
        assert!(inv.replay_map(path, Some("Shared.ter")).is_err());
        assert!(inv
            .replay_map(path, Some("TWL-Drifts.ter"))
            .unwrap_err()
            .to_string()
            .contains("TWL-Drifts.ter"));
    }
    #[test]
    fn recording_names_match_installed_maps() {
        let mut inv = Inventory::default();
        for name in ["katabatic", "surreal", "raindance_nef"] {
            inv.resources.insert(format!("missions/{name}.mis"), vec![]);
        }
        for (file, map) in [
            (
                "TWL CTF - SH vs OHM - Pepper - Katabatic - Tower HO.rec",
                "Katabatic",
            ),
            ("example.surreal.LD.rec", "surreal"),
            ("demo.raindance_nef.rec", "raindance_nef"),
        ] {
            assert_eq!(inv.recording_map(Path::new(file)).unwrap(), map);
        }
        assert!(inv.recording_map(Path::new("notkatabatic.rec")).is_err());
    }

    #[test]
    fn follows_mission_reference() {
        let mut inv = Inventory::default();
        inv.resources.insert("missions/titan.mis".into(), b"new TerrainBlock(Terrain) {\ndetailTexture = \"details/test\";\nterrainFile = \"Other.ter\";\nposition = \"1 2 3\";\nsquareSize = \"4\";\nrotation = \"1 0 0 0\";\nscale = \"1 1 1\";\n}".to_vec());
        let mut data = vec![0; 1 + 65536 * 3];
        data.extend_from_slice(b"\x0eGMD.GrassMixed");
        data.extend([0; 7]);
        data.extend(vec![255; 65536]);
        data[..3].copy_from_slice(&[3, 16, 1]);
        inv.resources.insert("terrains/other.ter".into(), data);
        let t = inv.terrain("titan").unwrap();
        assert_eq!(t.origin, [1., 2., 3.]);
        assert_eq!(t.spacing, 4.);
        assert_eq!(t.heights[0], 8.5);
        assert_eq!(t.materials.weights[0], [255, 0, 0, 0, 0, 0, 0, 0]);
        inv.resources.get_mut("terrains/other.ter").unwrap().pop();
        assert!(inv.terrain("titan").is_err());
    }
}
