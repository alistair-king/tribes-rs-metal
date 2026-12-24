//! Offline Tribes 2 v4 replay (protocols 48 and 51). Never execute snapshot contents.
mod flags;
mod packs;
mod players;
mod radio;
mod stations;
mod teams;
use super::{effects::decode_effects, ControlUpdate, Reader, ServerView, MOVE_MS};
use crate::{archive::inflate_recording, invalid};
pub use players::{Actor, Mount, Report};
pub(crate) const PLAYER_GAP: usize = players::GAP;
pub use radio::Call;
pub(crate) use radio::FlagState;
use std::{
    f32::consts::TAU,
    io::{self, Read},
    path::Path,
};

const LIMIT: usize = 128 << 20;
const MAX_TICKS: usize = 1_000_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u16)]
pub enum Protocol {
    Timestamped = 48,
    #[default]
    Compact = 51,
}

// Both supplied v4 snapshots contain an unaligned cursor group following
// a 10.0f field: acknowledged, next local move, acknowledged, 1. Only
// accept a small pending queue consistent with the first server packet.
fn snapshot_base(snapshot: &[u8], cursor: u32) -> Option<u32> {
    for (byte, window) in snapshot.windows(20).enumerate() {
        // The low 21 zero bits in the marker let us find its bit phase
        // without trying every alignment at every byte in the snapshot.
        let marker = 10f32.to_bits();
        let word = u32::from_le_bytes(window[..4].try_into().unwrap()) & !0x7f;
        let Some(shift) = word.trailing_zeros().checked_sub(marker.trailing_zeros()) else {
            continue;
        };
        if shift >= 8 || word != marker << shift {
            continue;
        }
        let mut bits = Reader {
            bytes: snapshot,
            pos: byte * 8 + shift as usize,
        };
        if bits.get(32)? != marker {
            continue;
        }
        let ack = bits.get(32)?;
        let next = bits.get(32)?;
        if next.wrapping_sub(ack) <= super::MAX_PENDING as u32
            && cursor.wrapping_sub(ack) <= super::MAX_PENDING as u32
            && bits.get(32)? == ack
            && bits.get(32)? == 1
        {
            return Some(next);
        }
    }
    None
}

#[derive(Default)]
pub struct StationFrame {
    pub pose: crate::station::Pose,
    pub fx: Vec<[f32; 8]>,
    pub sound: bool,
    pub unarmed: bool,
}

// Both v4 layouts carry a TerrainBlock ghost near the end of the initial
// snapshot. The nine-bit class is followed by a 32-bit word and two Torque
// strings. Check both fields to exclude chat, demo names and false alignments.
fn terrain_file(snapshot: &[u8], book: &radio::Codebook) -> Option<String> {
    let bytes = &snapshot[snapshot.len().saturating_sub(64 * 1024)..];
    for (i, pair) in bytes.windows(2).enumerate().rev() {
        let word = u16::from_le_bytes([pair[0], pair[1]]);
        for shift in 0..8 {
            if (word >> shift) & 511 != 0x15b {
                continue;
            }
            let mut r = Reader {
                bytes,
                pos: i * 8 + shift + 9 + 32,
            };
            let Some(name) = book.string(&mut r) else {
                continue;
            };
            if name.len() <= 4
                || !name.to_ascii_lowercase().ends_with(".ter")
                || name.contains(['/', '\\'])
                || name.chars().any(char::is_control)
            {
                continue;
            }
            if book
                .string(&mut r)
                .is_some_and(|s| s.to_ascii_lowercase().starts_with("details/") && s.len() > 8)
            {
                return Some(name);
            }
        }
    }
    None
}

#[test]
fn terrain_requires_an_intact_terrain_block() {
    use super::Writer;
    let book = radio::Codebook::build(&[0; 256]).unwrap();
    for shift in 0..8 {
        let mut bytes = [0; 80];
        let mut w = Writer {
            bytes: &mut bytes,
            pos: shift,
        };
        w.put(0x15b, 9);
        w.put(0x12345678, 32);
        for field in ["BeggarsRun.ter", "details/desertdet2"] {
            w.put(0, 1);
            w.put(field.len() as u32, 8);
            for v in field.bytes() {
                w.put(v.into(), 8);
            }
        }
        let end = w.pos.div_ceil(8);
        assert_eq!(
            terrain_file(&bytes[..end], &book).as_deref(),
            Some("BeggarsRun.ter")
        );
        assert!(terrain_file(&bytes[..end - 1], &book).is_none());
        bytes[0] ^= 1 << shift;
        assert!(terrain_file(&bytes, &book).is_none());
    }
}

pub struct Recording {
    /// Available when decoded with the installed network string table.
    pub terrain_file: Option<String>,
    pub protocol: Protocol,
    pub truncated: bool,
    radio: Vec<Call>,
    scores: radio::Scores,
    pub(crate) flags: radio::Flags,
    pub(crate) flag_start: Option<usize>,
    stations: stations::Stations,
    pub(crate) turret_shots: Vec<stations::Round>,
    pub(crate) message_sounds: Vec<(usize, String)>,
    pub(crate) chat: Vec<(usize, String, usize)>,
    pub(crate) players: players::Players,
    fire: Vec<usize>,
    pub(crate) held: Vec<bool>,
    movement: Vec<[bool; 2]>,
    pub(crate) weapon: crate::combat::replay::Track,
    pub packets: usize,
    pub positions: usize,
    pub corrections: usize,
    // XYZ, heading, elevation, horizontal FOV, player eye height multiplier.
    frames: Vec<[f32; 7]>,
}

struct Key {
    ghost: Option<u16>,
    offset: usize,
    tick: usize,
    point: [f32; 3],
    angles: Option<[f32; 2]>,
    observer: bool,
}

fn packet(bytes: &[u8]) -> Option<(u32, Key)> {
    // Riverdance and Katabatic differ in bit 1 but share the same
    // one-byte acknowledgement layout and payload offset.
    if bytes.first()? & 1 != 1 || bytes.get(2)? >> 4 != 4 {
        return None;
    }
    let (cursor, _, pos) = decode_effects(bytes, 35)?;
    let (view, end) = ServerView::read(bytes, pos)?;
    let (point, angles, observer) = match view.control {
        ControlUpdate::Absent => return None,
        ControlUpdate::Reference(p) => (p, None, false),
        ControlUpdate::Correction(id) => {
            // Observed camera ghost 0 and player readPacketData layouts.
            let observer = id == 0;
            let mut bits = Reader {
                bytes,
                pos: end + if observer { 64 } else { 70 },
            };
            let scalar = |bits: &mut Reader| bits.get(32).map(f32::from_bits);
            let p = [scalar(&mut bits)?, scalar(&mut bits)?, scalar(&mut bits)?];
            if !observer {
                bits.pos += 3 * 32 + 4; // velocity and four packed flags
            }
            let pitch = scalar(&mut bits)?;
            if !observer {
                scalar(&mut bits)?;
            } // head rotation
            let yaw = scalar(&mut bits)?;
            if !(pitch.abs() <= 1.58 && yaw.abs() <= TAU + 0.001) {
                return None;
            }
            (p, Some([yaw, pitch]), observer)
        }
    };
    point.iter().all(|v| v.abs() < 32768.).then_some((
        cursor,
        Key {
            ghost: if let ControlUpdate::Correction(id) = view.control {
                Some(id)
            } else {
                None
            },
            offset: if angles.is_none() {
                end
            } else if observer {
                end + 224
            } else {
                end + 362
            },
            tick: 0,
            point,
            angles,
            observer,
        },
    ))
}

impl Recording {
    pub fn read(path: &Path) -> io::Result<Self> {
        Self::load(path, None)
    }
    pub fn read_with_radio(
        path: &Path,
        inv: &crate::Inventory,
        settings: &crate::settings::Settings,
    ) -> io::Result<Self> {
        Self::load(path, Some((inv, settings)))
    }
    pub fn turret_shot_count(&self) -> usize {
        self.turret_shots.len()
    }
    pub fn deployed_turrets(
        &self,
        tick: usize,
    ) -> impl Iterator<Item = (usize, usize, [f32; 3], [f32; 4])> + '_ {
        self.stations.turrets(tick)
    }
    pub fn deployed_beacons(
        &self,
        tick: usize,
    ) -> impl Iterator<Item = crate::movement::BeaconFrame> + '_ {
        self.stations
            .active_beacons(tick)
            .map(move |v| crate::movement::BeaconFrame {
                point: v.point,
                normal: v.normal,
                age: ((tick - v.start) as u64) * MOVE_MS as u64,
                friendly: self.players.teams.get(v.group) == Some(&Some(true)),
                marker: v.marker,
            })
    }
    pub fn deployed_stations(
        &self,
        tick: usize,
    ) -> impl Iterator<Item = (usize, [f32; 3], [f32; 2])> + '_ {
        self.stations
            .active(tick)
            .map(|s| (s.start, s.point, s.axis))
    }
    pub(crate) fn field_frames(
        &self,
        tick: usize,
    ) -> impl Iterator<Item = stations::FieldFrame> + '_ {
        self.stations.active(tick)
    }
    pub fn chat_lines(&self) -> usize {
        self.chat.len()
    }
    pub fn calls(&self) -> &[Call] {
        &self.radio
    }
    // Include all events crossed by this render step, including simultaneous speakers.
    pub fn calls_between(&self, after: usize, through: usize) -> &[Call] {
        let end = self.radio.partition_point(|v| v.tick <= through);
        let start = self.radio[..end].partition_point(|v| v.tick <= after);
        &self.radio[start..end]
    }
    fn load(path: &Path, assets: radio::Assets<'_>) -> io::Result<Self> {
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take(LIMIT as u64 + 1)
            .read_to_end(&mut bytes)?;
        Self::decode_with(&bytes, assets)
    }

    #[cfg(test)]
    fn decode(bytes: &[u8]) -> io::Result<Self> {
        Self::decode_with(bytes, None)
    }
    fn decode_with(bytes: &[u8], assets: radio::Assets<'_>) -> io::Result<Self> {
        if bytes.len() > LIMIT
            || bytes.len() < 30
            || !bytes.starts_with(b"\x11Tribes2 Recording\x04\0")
        {
            return Err(invalid(
                "expected a Tribes 2 v4 recording (maximum 128 MiB)",
            ));
        }
        let protocol = match u16::from_le_bytes([bytes[20], bytes[21]]) {
            48 => Protocol::Timestamped,
            51 => Protocol::Compact,
            other => {
                return Err(invalid(&format!(
                    "unsupported Tribes 2 recording protocol {other} (supported: 48 and 51)"
                )))
            }
        };
        let snapshot = u32::from_le_bytes(bytes[26..30].try_into().unwrap()) as usize;
        let stream = bytes[30..]
            .get(snapshot..)
            .ok_or_else(|| invalid("truncated recording snapshot"))?;
        let (raw, truncated) = inflate_recording(stream, LIMIT)?;
        Self::blocks(&raw, protocol, &bytes[30..30 + snapshot], truncated, assets)
    }

    fn blocks(
        mut data: &[u8],
        protocol: Protocol,
        snapshot: &[u8],
        truncated: bool,
        assets: radio::Assets<'_>,
    ) -> io::Result<Self> {
        let book = assets.and_then(|(inv, _)| radio::Codebook::build(&inv.radio_frequencies));
        let mut radio = Vec::new();
        let mut stations = stations::Stations::default();
        let mut turret_shots = Vec::new();

        let mut players = players::Players::default();
        players.protocol = protocol;
        players.weapons = players::WeaponTable::detect(protocol, data);
        stations.set_turret_table(protocol, players.weapons);
        stations.packet(protocol, snapshot, 0);
        let roster = teams::read(snapshot, protocol, book.as_ref());
        players.teams = roster.teams;
        players.seed(snapshot);
        let terrain_file = book.as_ref().and_then(|book| terrain_file(snapshot, book));
        let mut decoder = assets
            .and_then(|(_, settings)| radio::Decoder::new(protocol, snapshot, book?, settings));
        if let Some(d) = &mut decoder {
            d.names = roster.names;
        }
        let mut previous_time = None;
        let mut fire = Vec::new();
        let mut held = Vec::new();
        let mut movement = Vec::new();
        let mut packets = 0;
        let mut base = None;
        let mut keys: Vec<Key> = Vec::new();
        let mut moves = vec![[0., 0., 0.]];
        let mut state = [0.; 3];
        let mut initial_fov = None;
        let stamp_bytes = if protocol == Protocol::Timestamped {
            4
        } else {
            0
        };
        while !data.is_empty() {
            // Only a confirmed compressed EOF permits an incomplete final
            // block. Validate timestamps only for complete blocks.
            let Some((prefix, rest)) = data.split_at_checked(stamp_bytes + 2) else {
                if truncated {
                    break;
                }
                return Err(invalid("short recording header"));
            };
            let (stamp, header) = prefix.split_at(stamp_bytes);
            let header = u16::from_le_bytes(header.try_into().unwrap());
            let Some((block, next)) = rest.split_at_checked(usize::from(header & 4095)) else {
                if truncated {
                    break;
                }
                return Err(invalid("short recording block"));
            };
            if protocol == Protocol::Timestamped {
                let time = u32::from_le_bytes(stamp.try_into().unwrap());
                if previous_time.is_some_and(|prev| time < prev) {
                    return Err(invalid("out-of-order recording timestamp"));
                }
                previous_time = Some(time);
            }
            data = next;
            match (header >> 12, block.len()) {
                (0, _) => {
                    packets += 1;
                    stations.packet(protocol, block, held.len());
                    // Network events arrive on the local move timeline even
                    // when a packet contains no player camera correction.
                    if let Some(d) = &mut decoder {
                        d.packet(block, held.len(), &mut radio);
                    }
                    let Some((cursor, mut key)) = packet(block) else {
                        continue;
                    };
                    let first = *base.get_or_insert_with(|| {
                        snapshot_base(snapshot, cursor).unwrap_or_else(|| cursor.wrapping_add(1))
                    });
                    key.tick = (cursor.wrapping_sub(first) as i32).max(0) as usize;
                    if key.tick > moves.len() + super::MAX_PENDING
                        || keys.last().is_some_and(|last| last.tick > key.tick)
                    {
                        continue;
                    }
                    if let Some(id) = key.ghost {
                        players.change_control(key.tick, id, key.point);
                    }
                    stations.rounds(protocol, block, held.len(), key.point, &mut turret_shots);
                    players.observe(block, key.offset, key.tick, key.point);
                    if let Some(last) = keys.last_mut().filter(|last| last.tick == key.tick) {
                        if key.angles.is_some() || last.angles.is_none() {
                            *last = key
                        }
                    } else {
                        keys.push(key)
                    }
                }
                (1, 0) => {}
                (2, 64) => {
                    if moves.len() >= MAX_TICKS {
                        return Err(invalid("recording exceeds move limit"));
                    }
                    for (axis, offset) in [12, 16].into_iter().enumerate() {
                        let delta = i16::from_le_bytes([block[offset], block[offset + 1]]);
                        state[axis] += f32::from(delta) * (TAU / 65536.);
                    }
                    if held.last() != Some(&true) && block[57] == 1 {
                        fire.push(moves.len() - 1)
                    }
                    held.push(block[57] == 1);
                    // Move triggers two and three are jump/ski and jet.
                    movement.push([block[59] == 1, block[60] == 1]);
                    moves.push(state);
                }
                (3, 8) => {
                    let fov = f32::from_le_bytes(block[4..].try_into().unwrap());
                    if (1.0..179.).contains(&fov) {
                        initial_fov.get_or_insert(fov);
                        state[2] = fov;
                        moves.last_mut().unwrap()[2] = fov;
                    }
                }
                _ => return Err(invalid("unsupported recording block type or size")),
            }
        }
        if truncated && held.is_empty() {
            return Err(invalid("truncated recording has no complete moves"));
        }
        keys.retain(|k| k.tick < moves.len());
        let first = keys
            .iter()
            .find(|k| k.angles.is_some())
            .ok_or_else(|| invalid("no supported camera corrections in recording"))?;
        let fov = initial_fov.ok_or_else(|| invalid("missing recording FOV"))?;
        let corrections = keys.iter().filter(|k| k.angles.is_some()).count();
        let mut anchor = first;
        let mut index = 0;
        let mut frames = Vec::with_capacity(moves.len());
        for (tick, m) in moves.iter().enumerate() {
            while index + 1 < keys.len() && keys[index + 1].tick <= tick {
                index += 1
            }
            let k = &keys[index];
            if k.angles.is_some() {
                anchor = k
            }
            let mut p = k.point;
            if let Some(next) = keys.get(index + 1) {
                let span = next.tick - k.tick;
                let distance_sq: f32 = (0..3).map(|i| (next.point[i] - p[i]).powi(2)).sum();
                // Don't fly across the map on respawn or across missing packets.
                if span <= 15 && distance_sq < 400. {
                    let t = tick.saturating_sub(k.tick) as f32 / span as f32;
                    for (v, to) in p.iter_mut().zip(next.point) {
                        *v += (to - *v) * t
                    }
                }
            }
            let [yaw, pitch] = anchor.angles.unwrap();
            let origin = moves[anchor.tick];
            let at = moves[tick.min(keys.last().unwrap().tick)];
            frames.push([
                p[0],
                p[1],
                p[2],
                yaw + (at[0] - origin[0]),
                -(pitch + (at[1] - origin[1])).clamp(-1.57, 1.57),
                if m[2] > 0. { m[2] } else { fov },
                if anchor.observer { 0. } else { 1. },
            ]);
        }
        players.finish_mounts(&frames);
        if let Some((_, settings)) = assets {
            stations.visits(&frames, &players, settings);
        }
        Ok(Self {
            protocol,
            truncated,
            radio,
            stations,
            turret_shots,
            terrain_file,
            message_sounds: decoder
                .as_mut()
                .map(|d| std::mem::take(&mut d.message_sounds))
                .unwrap_or_default(),
            flag_start: None,
            flags: decoder
                .as_mut()
                .map(|d| std::mem::take(&mut d.flags))
                .unwrap_or_default(),
            scores: decoder
                .as_mut()
                .map(|d| std::mem::take(&mut d.scores))
                .unwrap_or_default(),
            chat: decoder.map(|d| d.lines).unwrap_or_default(),
            players,
            fire,
            held,
            movement,
            weapon: Default::default(),
            packets,
            positions: keys.len(),
            corrections,
            frames,
        })
    }
    pub fn deaths(&self) -> usize {
        self.players.deaths()
    }
    pub fn weapon_changes(&self) -> &[(usize, Mount)] {
        &self.players.mounts
    }
    pub fn player_segments(&self) -> usize {
        self.players.count()
    }
    pub fn fire_presses(&self) -> usize {
        self.fire.len()
    }
    /// Remote XYZ, heading, animation travel and trigger pulse. Stateless for seeks.
    pub fn actors(&self, tick: f32, out: &mut [Actor; 12]) -> (usize, f32) {
        let time = tick.clamp(0., (self.frames.len() - 1) as f32);
        let frame = self.frames[time as usize];
        let i = self.fire.partition_point(|&t| t <= time as usize);
        let edge = i.checked_sub(1).map(|j| self.fire[j]);
        (
            self.players.sample(time, frame, out),
            frame[6] * players::flash(time, edge),
        )
    }

    pub(crate) fn apply_heights(&mut self, height: f32) {
        let Some(rigs) = self.players.rigs.as_ref() else {
            return;
        };
        let mut changes = self.players.gear_changes.iter().peekable();
        let mut class = 0;
        for (tick, frame) in self.frames.iter_mut().enumerate() {
            while let Some(&&(_, armour, pack)) = changes.peek().filter(|(t, _, _)| *t <= tick) {
                if pack.is_none() {
                    class = 0
                }
                class = armour.unwrap_or(class);
                changes.next();
            }
            if frame[6] != 0. {
                frame[6] = rigs[class].eye_height / height;
            }
        }
    }

    pub fn shot_mix(&self, tick: usize, eye: [f32; 3], yaw: f32) -> [Report; 12] {
        self.players.shot_mix(tick, eye, yaw)
    }

    pub fn movement_audio(&self, tick: usize) -> (f32, bool, bool) {
        let Some([a, b]) = self.frames.get(tick..).and_then(|s| s.first_chunk::<2>()) else {
            return Default::default();
        };
        if a[6] == 0. || a[6] != b[6] || self.station_frame(tick).is_some() {
            return Default::default();
        }
        let d = (a[0] - b[0]).hypot(a[1] - b[1]);
        if d > 4. || (a[2] - b[2]).abs() > 4. {
            return Default::default();
        }
        let [ski, jet] = self.movement.get(tick).copied().unwrap_or_default();
        (d * 1000. / MOVE_MS as f32, ski, jet)
    }

    pub fn team_scores(&self, tick: usize) -> Option<[u16; 2]> {
        self.scores.at(tick)
    }
    pub(crate) fn viewer_team(&self) -> Option<crate::movement::CtfTeam> {
        teams::viewer_team(&self.players.teams)
    }
    pub fn equipment_frame(&self, tick: usize) -> Option<&crate::combat::replay::EquipmentFrame> {
        self.weapon.equipment(tick)
    }

    pub fn station_frame(&self, tick: usize) -> Option<&StationFrame> {
        self.weapon.station(tick)
    }

    pub fn weapon_frame(&self, tick: f32) -> Option<crate::combat::replay::WeaponFrame> {
        self.weapon.sample(tick)
    }
    pub fn frames(&self) -> &[[f32; 7]] {
        &self.frames
    }
    pub fn duration_ms(&self) -> usize {
        (self.frames.len() - 1) * MOVE_MS as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::Writer;

    fn block(raw: &mut Vec<u8>, kind: u16, data: &[u8]) {
        raw.extend(((kind << 12) | data.len() as u16).to_le_bytes());
        raw.extend(data);
    }
    fn server(cursor: u32, control: ControlUpdate) -> [u8; 64] {
        let mut bytes = [0; 64];
        bytes[0] = 1;
        bytes[2] = 0x40;
        Writer {
            bytes: &mut bytes,
            pos: 35,
        }
        .put(cursor, 32);
        let end = ServerView {
            control,
            ..Default::default()
        }
        .write(&mut bytes, 69)
        .unwrap();
        if let ControlUpdate::Correction(id) = control {
            let mut writer = Writer {
                bytes: &mut bytes,
                pos: end + if id == 0 { 64 } else { 70 },
            };
            for v in [1f32, 2., 3.] {
                writer.put(v.to_bits(), 32)
            }
            if id != 0 {
                writer.pos = end + 266
            }
            writer.put(0.25f32.to_bits(), 32);
            if id != 0 {
                writer.put(0, 32)
            }
            writer.put(1f32.to_bits(), 32);
        }
        bytes
    }
    fn demo(raw: &[u8]) -> Vec<u8> {
        let mut bytes = b"\x11Tribes2 Recording\x04\0\x33\0".to_vec();
        bytes.extend(1234u32.to_le_bytes());
        bytes.extend(2u32.to_le_bytes());
        bytes.extend([7, 8, 1]); // snapshot, then a final DEFLATE stored block
        let n = raw.len() as u16;
        bytes.extend(n.to_le_bytes());
        bytes.extend((!n).to_le_bytes());
        bytes.extend(raw);
        bytes
    }
    fn snapshot(phase: usize) -> Vec<u8> {
        let mut bytes = vec![0xff; 21];
        let mut bits = Writer {
            bytes: &mut bytes,
            pos: phase,
        };
        for v in [10f32.to_bits(), 100, 108, 100, 1] {
            bits.put(v, 32);
        }
        bytes
    }

    #[test]
    fn snapshot_cursor_requires_consistent_ack_and_queue() {
        for phase in 0..8 {
            let mut bytes = snapshot(phase);
            assert_eq!(snapshot_base(&bytes, 104), Some(108));
            assert_eq!(snapshot_base(&bytes, 999), None);
            bytes[13] ^= 1;
            assert_eq!(snapshot_base(&bytes, 104), None);
        }
    }

    #[test]
    fn timestamped_recording_aligns_moves_and_rejects_broken_time() {
        let mut raw = Vec::new();
        let mut stamp = |ms: u32, kind, bytes: &[u8]| {
            raw.extend(ms.to_le_bytes());
            block(&mut raw, kind, bytes);
        };
        stamp(29, 2, &[0; 64]);
        stamp(40, 0, &server(104, ControlUpdate::Correction(93)));
        stamp(40, 3, &[0, 0, 0, 0, 0, 0, 180, 66]);
        stamp(50, 1, &[]);
        stamp(61, 2, &[0; 64]);
        stamp(72, 0, &server(110, ControlUpdate::Reference([5., 4., 3.])));
        let encode = |raw: &[u8]| {
            let mut bytes = demo(raw);
            bytes[20] = 48;
            let snap = snapshot(5);
            bytes[26..30].copy_from_slice(&(snap.len() as u32).to_le_bytes());
            bytes.splice(30..32, snap);
            bytes
        };
        let recording = Recording::decode(&encode(&raw)).unwrap();
        assert_eq!(recording.protocol, Protocol::Timestamped);
        assert_eq!(recording.duration_ms(), 64);
        assert_eq!(recording.frames[1][..3], [3., 3., 3.]);
        assert_eq!(recording.frames[2][5], 90.);
        let n = raw.len();
        raw.extend([0, 0, 0]);
        assert!(Recording::decode(&encode(&raw)).is_err());
        raw.truncate(n);
        raw.extend(2u32.to_le_bytes());
        block(&mut raw, 1, &[]);
        assert!(Recording::decode(&encode(&raw)).is_err());
    }

    #[test]
    fn camera_moves_zoom_and_teleport() {
        let mut raw = Vec::new();
        block(&mut raw, 0, &server(41, ControlUpdate::Correction(5)));
        block(&mut raw, 1, &[]);
        let zoom = |n: f32| [0u32.to_le_bytes(), n.to_le_bytes()].concat();
        block(&mut raw, 3, &zoom(110.));
        let mut input = [0; 64];
        input[57] = 1;
        input[59] = 1;
        input[60] = 1;
        input[12..14].copy_from_slice(&(-1024i16).to_le_bytes());
        input[16..18].copy_from_slice(&512i16.to_le_bytes());
        block(&mut raw, 2, &input);
        block(&mut raw, 3, &zoom(55.));
        block(&mut raw, 2, &input);
        block(
            &mut raw,
            0,
            &server(44, ControlUpdate::Reference([5., 4., 3.])),
        );
        block(&mut raw, 2, &input);
        block(&mut raw, 2, &input);
        block(
            &mut raw,
            0,
            &server(46, ControlUpdate::Reference([105., 4., 3.])),
        );
        let r = Recording::decode(&demo(&raw)).unwrap();
        assert_eq!(r.duration_ms(), 128);
        let (speed, ski, jet) = r.movement_audio(0);
        assert!(speed > 0. && ski && jet);
        assert_eq!(r.movement_audio(3), (0., false, false));
        assert_eq!(r.fire_presses(), 1);
        let mut out = [Actor::default(); 12];
        assert_eq!(r.actors(4., &mut out).1, 0.);
        assert_eq!(r.actors(0., &mut out).1, 1.);
        assert!((0.4..0.6).contains(&r.actors(1.5, &mut out).1));
        assert_eq!(r.frames[0], [1., 2., 3., 1., -0.25, 110., 1.]);
        assert_eq!(
            r.frames[1],
            [3., 3., 3., 1. - TAU / 64., -0.25 - TAU / 128., 55., 1.]
        );
        assert_eq!(r.frames[3][0], 5.);
        assert_eq!(r.frames[4][0], 105.);
    }
    #[test]
    fn observer_has_no_player_eye_offset() {
        let (_, k) = packet(&server(2, ControlUpdate::Correction(0))).unwrap();
        assert!(k.observer);
        assert_eq!(k.point, [1., 2., 3.]);
        assert_eq!(k.angles, Some([1., 0.25]));
    }
    #[test]
    fn recover_complete_blocks_with_either_packet_flag() {
        for protocol in [48, 51] {
            let mut packet = server(7, ControlUpdate::Correction(3));
            packet[0] |= 2;
            let mut raw = Vec::new();
            let mut append = |kind, data: &[u8]| {
                if protocol == 48 {
                    raw.extend(32u32.to_le_bytes());
                }
                block(&mut raw, kind, data);
            };
            append(0, &packet);
            append(3, &[0, 0, 0, 0, 0, 0, 180, 66]);
            append(2, &[0; 64]);
            append(2, &[1; 64]);
            let mut bytes = demo(&raw);
            bytes[20] = protocol;
            let full = Recording::decode(&bytes).unwrap();
            assert!(!full.truncated);
            assert_eq!(full.duration_ms(), 64);
            let last_size = if protocol == 48 { 70 } else { 66 };
            for cut in 1..=last_size {
                let partial = Recording::decode(&bytes[..bytes.len() - cut]).unwrap();
                assert!(partial.truncated);
                assert_eq!(partial.duration_ms(), 32);
                assert_eq!(partial.corrections, 1);
                assert_eq!(partial.frames, full.frames[..2]);
            }
            // Corruption after playable data is not an incomplete stream.
            bytes[32] = 0; // stored block is no longer final
            bytes.push(7); // reserved DEFLATE block type
            assert!(Recording::decode(&bytes).is_err());
        }
    }

    #[test]
    fn recovery_preserves_archive_and_output_limits() {
        let bytes = demo(&[1, 2, 3, 4]);
        let short = &bytes[32..bytes.len() - 1];
        assert_eq!(inflate_recording(short, 3).unwrap(), (vec![1, 2, 3], true));
        assert!(inflate_recording(short, 2).is_err());
        assert!(crate::archive::inflate(short, 4).is_err());
        assert!(inflate_recording(&bytes[32..], 3).is_err());
    }

    #[test]
    fn reject_bad_framing_and_unknown_versions() {
        let mut raw = Vec::new();
        block(&mut raw, 0, &server(7, ControlUpdate::Correction(3)));
        block(&mut raw, 3, &[0, 0, 0, 0, 0, 0, 180, 66]);
        let mut b = demo(&raw);
        assert!(Recording::decode(&b).is_ok());
        for n in 0..b.len() {
            assert!(Recording::decode(&b[..n]).is_err())
        }
        b[20] = 52;
        assert!(Recording::decode(&b).is_err());
        for tail in [&[1u8][..], &[1, 0], &[0, 64], &[0, 32]] {
            assert!(Recording::decode(&demo(&[&raw[..], tail].concat())).is_err());
        }
    }
}
