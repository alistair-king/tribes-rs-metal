//! Local two-window input replay experiment. This is a private test envelope,
//! independent of TribesNext. One outstanding move per endpoint, no prediction.
use super::{render_player, PlayerFrame};
use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    time::Duration,
};
use tribes::{
    movement::{CtfTeam, HumanMatch, Input, Simulation},
    network::{read_moves, Move, MoveQueue, Sample, MOVE_MS},
    script::controls::{Bindings, Controls},
    Inventory, INSTALLER,
};

const STEP: f64 = MOVE_MS as f64 / 1000.;
const COMMANDS: usize = 16;
// Bytes 0..15 hold exactly one stock move section, then a favourite,
// sixteen client actions and a comparison-only snapshot from before the tick.
// Private loopback extension after the comparison bytes. Reserve enough
// room for a full UTF-8 draft and reject malformed input before dispatch.
const SIZE: usize = 64 + 1 + 512;
type Packet = [u8; SIZE];
fn message(buf: &Packet) -> Result<Option<(bool, &str)>, String> {
    let body = &buf[65..];
    let n = body.iter().position(|b| *b == 0).unwrap_or(body.len());
    if body[n..].iter().any(|b| *b != 0) {
        return Err("invalid chat padding".into());
    }
    match (buf[64], n) {
        (0, 0) => Ok(None),
        (1 | 2, 1..) => {
            let text = std::str::from_utf8(&body[..n]).map_err(|_| "invalid chat text")?;
            if text.chars().any(char::is_control) {
                return Err("invalid chat characters".into());
            }
            Ok(Some((buf[64] == 2, text)))
        }
        _ => Err("invalid chat channel".into()),
    }
}
#[derive(Clone, Copy, Debug)]
pub(super) struct Endpoint {
    pub join: bool,
    pub port: u16,
}
impl Endpoint {
    fn connect(self, map: &str) -> io::Result<TcpStream> {
        let address = (Ipv4Addr::LOCALHOST, self.port);
        let socket = if self.join {
            TcpStream::connect(address)?
        } else {
            let listener = TcpListener::bind(address)?;
            println!(
                "Waiting on localhost for tribes ctf {map} --join-local {}",
                self.port
            );
            listener.accept()?.0
        };
        Self::handshake(socket, map)
    }
    fn handshake(mut socket: TcpStream, map: &str) -> io::Result<TcpStream> {
        socket.set_nodelay(true)?;
        socket.set_read_timeout(Some(Duration::from_secs(20)))?;
        let mut hello = [0; 64];
        hello[..4].copy_from_slice(b"CTF4");
        if map.len() > 60 {
            return Err(io::Error::other("mission name too long"));
        }
        hello[4..4 + map.len()].copy_from_slice(map.as_bytes());
        socket.write_all(&hello)?;
        let mut peer = [0; 64];
        socket.read_exact(&mut peer)?;
        if peer != hello {
            return Err(io::Error::other("different CTF mission or protocol"));
        }
        socket.set_read_timeout(None)?;
        socket.set_nonblocking(true)?;
        Ok(socket)
    }
}

struct Exchange {
    local: Packet,
    remote: Packet,
    sent: usize,
    read: usize,
}
impl Exchange {
    fn new(mut local: Packet, game: &HumanMatch) -> Self {
        let values = game.positions().into_iter().flatten().chain(game.health());
        for (dst, val) in local[32..64].as_chunks_mut::<4>().0.iter_mut().zip(values) {
            dst.copy_from_slice(&val.to_le_bytes());
        }
        Self {
            local,
            remote: [0; SIZE],
            sent: 0,
            read: 0,
        }
    }
    fn poll(&mut self, socket: &mut (impl Read + Write)) -> io::Result<bool> {
        if self.sent < self.local.len() {
            match socket.write(&self.local[self.sent..]) {
                Ok(0) => return Err(io::Error::other("closed writer")),
                Ok(n) => self.sent += n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(false),
                Err(e) => return Err(e),
            }
        }
        if self.read < self.remote.len() {
            match socket.read(&mut self.remote[self.read..]) {
                Ok(0) => return Err(io::Error::other("peer disconnected")),
                Ok(n) => self.read += n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(false),
                Err(e) => return Err(e),
            }
        }
        Ok(self.sent == self.local.len() && self.read == self.remote.len())
    }
}

struct Local {
    queue: MoveQueue,
    bindings: Bindings,
    keys: Controls,
    actions: Vec<u8>,
    taps: u32,
    order: u8,
    messages: std::collections::VecDeque<(bool, String)>,
}
impl Local {
    fn new() -> io::Result<Self> {
        let mut source = String::new();
        Inventory::visit_scripts(std::path::Path::new(INSTALLER), |path, bytes| {
            if path == "scripts/controldefaults.cs" {
                source = bytes.iter().copied().map(char::from).collect();
            }
        })?;
        Ok(Self {
            queue: MoveQueue::default(),
            bindings: Bindings::from_script(&source).map_err(io::Error::other)?,
            keys: Controls::new(0.),
            actions: vec![],
            taps: 0,
            order: 0,
            messages: Default::default(),
        })
    }
    fn observe(&mut self, key: u32, buttons: u32) -> Result<(), String> {
        self.taps |= buttons & 19;
        if buttons & 32768 != 0 {
            self.actions.push(30);
        }

        if buttons >> 24 != 0 {
            self.order = (buttons >> 24) as u8;
        }
        match key {
            15 | 16 | 19 | 20 => {
                let name = if key < 19 {
                    "throwGrenade"
                } else {
                    "placeMine"
                };
                for cmd in self
                    .keys
                    .event(&self.bindings, name, (key & 1) as f32, 90.)?
                {
                    self.actions.push(match cmd.to_ascii_lowercase().as_str() {
                        "startthrowcount" => 15,
                        "endthrowcount" => 16,
                        _ => return Err("unknown hand command".into()),
                    });
                }
            }
            1..=6 | 11 | 21 | 24..=29 | 31 => self.actions.push(key as u8),
            _ => {}
        }
        if self.actions.len() > COMMANDS {
            return Err("too many pending controls".into());
        }
        Ok(())
    }
    fn packet(&mut self, input: Input, [yaw, pitch]: [f32; 2]) -> Result<Packet, String> {
        let (_, counts) = self.keys.sample()?;
        let tap = std::mem::take(&mut self.taps);
        let sample = Sample {
            axes: [input.right, input.forward, 0.],
            rotation: [input.yaw - yaw, pitch - input.pitch, 0.],
            triggers: [
                tap & 16 != 0,
                false,
                tap & 1 != 0,
                tap & 2 != 0,
                false,
                false,
            ],
            free_look: false,
        };
        self.queue.collect(sample, counts).ok_or("invalid move")?;
        let mut buf = [0; SIZE];
        self.queue
            .write_moves(&mut buf[..15], 0)
            .ok_or("move overflow")?;
        buf[15] = std::mem::take(&mut self.order);
        buf[16..16 + self.actions.len()].copy_from_slice(&self.actions);
        self.actions.clear();
        if let Some((team, text)) = self.messages.pop_front() {
            buf[64] = if team { 2 } else { 1 };
            buf[65..]
                .get_mut(..text.len())
                .ok_or("chat too long")?
                .copy_from_slice(text.as_bytes());
        }
        Ok(buf)
    }
}

fn decode(buf: &Packet, tick: u32) -> Result<Move, String> {
    let (id, moves, _) = read_moves(&buf[..15], 0).ok_or("invalid local move")?;
    if id != tick
        || moves.len() != 1
        || buf[16..32]
            .iter()
            .any(|k| !matches!(k,0..=6 | 11 | 15 | 16 | 21 | 24..=30))
    {
        return Err("out of sequence or invalid control".into());
    }
    Ok(moves[0])
}
fn step(game: &mut HumanMatch, packets: [Packet; 2], tick: u32) -> Result<(), String> {
    if packets[0][32..64] != packets[1][32..64] {
        return Err("player positions or health diverged".into());
    }
    let moves = [decode(&packets[0], tick)?, decode(&packets[1], tick)?];
    let messages = [message(&packets[0])?, message(&packets[1])?];
    for (i, packet) in packets.iter().enumerate() {
        if let Some((team, text)) = messages[i] {
            game.send_chat(i, team, text.into())?;
        }
        if packet[15] != 0 {
            game.order_loadout(i, usize::from(packet[15] - 1));
        }
        for &key in &packet[16..32] {
            match key {
                0 => break,
                15 => game.throw_command(i, "startThrowCount")?,
                16 => game.throw_command(i, "endThrowCount")?,
                21 => game.throw_flag(i)?,
                26 => game.use_repair_kit(i)?,
                27 => game.request_respawn(i)?,
                31 => game.beacon_key(i)?,
                28 | 29 => {
                    let _ = game.pack_key(i, key == 28);
                }
                30 => {
                    game.throw_pack(i);
                }
                _ => game.weapon_key(i, key.into())?,
            }
        }
    }
    game.advance(moves)
}

pub(super) struct Pair<S = TcpStream> {
    game: Box<HumanMatch>,
    viewer: usize,
    local: Local,
    socket: Option<S>,
    tick: u32,
    elapsed: f64,
    exchange: Option<Exchange>,
}
impl Pair {
    pub(super) fn voice_caption(&mut self, menu: &mut super::VoiceMenu) -> Result<(), String> {
        self.game.voice_caption(menu)
    }
    pub fn new(scene: Simulation, map: &str, endpoint: Endpoint) -> io::Result<Self> {
        let local = Local::new()?;
        let game =
            Box::new(HumanMatch::new(scene, CtfTeam::One, "Visitor").map_err(io::Error::other)?);
        let socket = endpoint.connect(map)?;
        println!("Local CTF handshake complete on {map}");
        Ok(Self {
            game,
            viewer: usize::from(endpoint.join),
            local,
            socket: Some(socket),
            tick: 0,
            elapsed: 0.,
            exchange: None,
        })
    }
}
impl<S: Read + Write> Pair<S> {
    fn advance(
        &mut self,
        seconds: f64,
        input: Input,
        key: u32,
        buttons: u32,
    ) -> Result<(), String> {
        if key == 23 {
            self.game.toggle_score()?
        }
        self.local.observe(key, buttons)?;
        self.elapsed = (self.elapsed + seconds.clamp(0., 0.1)).min(STEP * 3.);
        if self.exchange.is_none() && self.elapsed >= STEP {
            let packet = self
                .local
                .packet(input, self.game.angles(self.viewer).unwrap())?;
            self.exchange = Some(Exchange::new(packet, &self.game));
            self.elapsed -= STEP;
        }
        if let Some(exchange) = &mut self.exchange {
            if exchange
                .poll(self.socket.as_mut().ok_or("disconnected")?)
                .map_err(|e| e.to_string())?
            {
                let mut packets = [exchange.local, exchange.remote];
                if self.viewer == 1 {
                    packets.swap(0, 1);
                }
                step(&mut self.game, packets, self.tick)?;
                self.tick = self.tick.wrapping_add(1);
                if self.tick == 1 || self.tick == 100 {
                    println!(
                        "Local CTF inputs connected at tick {}, team {}",
                        self.tick,
                        self.viewer + 1
                    );
                }
                if !self.local.queue.acknowledge(self.tick) {
                    return Err("local cursor mismatch".into());
                }
                self.exchange = None;
            }
        }
        Ok(())
    }
    pub fn update(
        &mut self,
        out: &mut PlayerFrame,
        seconds: f64,
        input: Input,
        buttons: u32,
    ) -> i32 {
        if self.socket.is_some() {
            if out.message_key[0] != 0 {
                let units = out
                    .message_key
                    .split(|u| *u == 0)
                    .next()
                    .unwrap_or_default();
                match self.game.message_key(&String::from_utf16_lossy(units)) {
                    Ok(Some(msg)) if self.local.messages.len() < 32 => {
                        self.local.messages.push_back(msg)
                    }
                    Ok(Some(_)) => eprintln!("Local chat queue full"),
                    Ok(None) => {}
                    Err(err) => eprintln!("Local chat failed {err}"),
                }
            }
            let key = if buttons >> 24 == 0 && buttons & 8192 != 0 {
                if out.pack_down != 0 {
                    28
                } else {
                    29
                }
            } else {
                out.weapon_key
            };
            if let Err(e) = self.advance(seconds, input, key, buttons) {
                self.socket = None;
                eprintln!("Local CTF stopped at tick {}: {e}", self.tick);
            }
        }
        let i = self.viewer;
        let result = self
            .game
            .present(i, seconds, |sim, state| {
                render_player(sim, out, state, seconds, input.yaw, buttons, false)
            })
            .unwrap();
        let (global, team, editing) = self.game.chat_input();
        out.chat_key = global.into();
        out.team_chat_key = team.into();
        out.chat_editing = editing.into();
        if let Some(yaw) = self.game.take_spawn(i) {
            out.spawn_look = [yaw, 1.];
        }
        out.targets = self.game.peer_frame(i).unwrap();
        out.hand_count = 0;
        for (slot, item) in out.hand_items.iter_mut().zip(self.game.hand_items()) {
            *slot = item;
            out.hand_count += 1;
        }
        if self.socket.is_none() {
            let msg = b"Local CTF stopped. Close both windows to restart.\0";
            out.hud_line[..msg.len()].copy_from_slice(msg);
        }
        result
    }
}

#[test]
fn packet_bounds() {
    let mut frame = [0; SIZE];
    let mut queue = MoveQueue::default();
    let m = queue
        .collect(
            Sample {
                rotation: [1., -1., 2.],
                ..Sample::default()
            },
            [0; 6],
        )
        .unwrap();
    assert_eq!(queue.write_moves(&mut frame[..15], 0), Some(113));
    assert_eq!(decode(&frame, 0).unwrap(), m);
    assert!(decode(&frame, 1).is_err());
    assert_eq!(message(&frame).unwrap(), None);
    frame[64] = 2;
    frame[65..68].copy_from_slice("hé".as_bytes());
    assert_eq!(message(&frame).unwrap(), Some((true, "hé")));
    frame[67] = 255;
    assert!(message(&frame).is_err());
    frame[17] = 255;
    assert!(decode(&frame, 0).is_err());
}

#[test]
#[ignore = "requires the local installer"]
fn local_pair() {
    // Large render frames and two complete game instances.
    std::thread::Builder::new()
        .stack_size(32 << 20)
        .spawn(|| {
            let (inv, settings) = Inventory::load_game(std::path::Path::new(INSTALLER)).unwrap();
            let terrain = inv.terrain("dangerouscrossing").unwrap();
            let mut mesh = inv.interiors(&terrain.instances).unwrap();
            inv.append_shapes(&mut mesh, &terrain.fixtures).unwrap();
            inv.append_generators(&mut mesh, &terrain, &settings)
                .unwrap();
            inv.append_stations(&mut mesh, &terrain, &settings).unwrap();
            let rigs = inv.armour(&settings).unwrap();
            let (a, b) = std::os::unix::net::UnixStream::pair().unwrap();
            let setup = |viewer, socket: std::os::unix::net::UnixStream| {
                socket.set_nonblocking(true).unwrap();
                let mut scene = Simulation::new(&terrain, &mesh, settings.clone());
                scene.set_target_armour(&rigs);
                scene.load_cluster(&inv).unwrap();
                Pair {
                    game: Box::new(HumanMatch::new(scene, CtfTeam::One, "Visitor").unwrap()),
                    viewer,
                    local: Local::new().unwrap(),
                    socket: Some(socket),
                    tick: 0,
                    elapsed: 0.,
                    exchange: None,
                }
            };
            let mut clients = [setup(0, a), setup(1, b)];
            let before = clients[0].game.positions();
            let mut eyes = [[0.; 3]; 2];
            let mut global = [false; 2];
            let mut team = [false; 2];
            let mut flood = [false; 2];
            let mut own_cry = false;
            let mut deaths = [String::new(), String::new()];
            for tick in 0..140 {
                for i in [0, 1, 0] {
                    let c = &mut clients[i];
                    let first = c.exchange.is_none();
                    // Same zero initialization as AppKit's C PlayerFrame.
                    let mut frame: PlayerFrame = unsafe { std::mem::zeroed() };
                    if first {
                        let text = match (tick, i) {
                            (9, 0) => "u",
                            (10, 0) => "public",
                            (11, 0) => "\r",
                            (12..=23, 0) => ["u", "repeat", "\r"][tick as usize % 3],
                            (15, 1) => "y",
                            (16, 1) => "private",
                            (17, 1) => "\r",
                            _ => "",
                        };
                        for (unit, v) in frame.message_key.iter_mut().zip(text.encode_utf16()) {
                            *unit = v;
                        }
                        frame.weapon_key = match (tick, i) {
                            (2, 0) => 11,
                            (4, 0) => 2,
                            (4, 1) => 3,
                            (31, 1) => 15,
                            (38, 1) => 16,
                            (48, 0) => 23,
                            (50, 0) => 23,
                            (104, 1) => 27,
                            _ => 0,
                        };
                    }
                    let input = Input {
                        forward: if i == 0 { 1. } else { 0. },
                        right: if i == 1 { 1. } else { 0. },
                        yaw: 0.01 * tick as f32,
                        ..Default::default()
                    };
                    let buttons = if i == 1 && tick < 20 {
                        2
                    } else if tick == 64 {
                        16
                    } else {
                        0
                    };
                    c.update(
                        &mut frame,
                        if first { STEP } else { 0. },
                        input,
                        buttons | 16384,
                    );
                    assert!(c.socket.is_some());
                    let line = String::from_utf8_lossy(&frame.hud_line);
                    global[i] |= line.contains("public");
                    team[i] |= line.contains("private");
                    if i == 1 && tick >= 104 && frame.ctf_voice_len > 0 {
                        assert!(frame.ctf_mix[0] > 0.);
                        own_cry = true;
                    }
                    if tick >= 104 && line.contains("Visitor") {
                        deaths[i] = line.trim_end_matches('\0').to_string();
                    }
                    flood[i] |= line.contains("FLOOD PROTECTION");
                    assert_eq!(
                        (frame.chat_key, frame.team_chat_key),
                        (u32::from(b'u'), u32::from(b'y'))
                    );
                    eyes[i] = frame.eye;
                    if tick == 42 {
                        assert_eq!(frame.hand_count, 1);
                    }
                    if tick == 3 {
                        assert_eq!(frame.targets.count, 1);
                        assert_eq!(frame.health, 1.);
                    }
                }
                let [a, b] = &clients;
                assert_eq!((a.tick, b.tick), (tick + 1, tick + 1));
                assert_eq!(a.game.positions(), b.game.positions());
                assert_eq!(a.game.weapons(), b.game.weapons());
                assert_eq!(a.game.health(), b.game.health());
                assert_eq!(a.game.captures(), b.game.captures());
                if tick == 112 {
                    let peer = a.game.peer_frame(0).unwrap();
                    assert_eq!(peer.count, 1);
                    assert_eq!(peer.instances[0][3], 0.);
                    assert_ne!(peer.poses[0].count, 0);
                    assert_eq!(
                        peer.poses[0].bones,
                        b.game.peer_frame(0).unwrap().poses[0].bones
                    );
                }
                if tick == 30 {
                    assert_ne!(eyes[0], eyes[1]);
                    assert_ne!(a.game.positions(), before);
                }
            }
            assert_eq!(clients[0].game.health()[1], 0.);
            assert!(clients[0].game.health()[0] > 0.);
            let game = &mut clients[0].game;
            let before = game.positions();
            assert_eq!(global, [true, true]);
            assert_eq!(team, [false, true]);
            assert_eq!(flood, [true, false]);
            assert!(!deaths[0].is_empty(), "{deaths:?}");
            assert_eq!(deaths[0], deaths[1]);
            assert!(own_cry);
            let mut packets = [[0; SIZE]; 2];
            packets[1][63] = 1;
            assert!(step(game, packets, 0).unwrap_err().contains("diverged"));
            assert_eq!(before, game.positions());
            clients[1].socket = None;
            assert!(clients[0].advance(STEP, Input::default(), 0, 0).is_err());
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn partial_exchange() {
    struct Short {
        sent: Vec<u8>,
        received: usize,
    }
    impl Write for Short {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let n = buf.len().min(3);
            self.sent.extend(&buf[..n]);
            Ok(n)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl Read for Short {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.sent.len() < 15 {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            let n = buf.len().min(2);
            for x in &mut buf[..n] {
                *x = self.received as u8;
                self.received += 1;
            }
            Ok(n)
        }
    }
    let mut stream = Short {
        sent: vec![],
        received: 0,
    };
    let mut exchange = Exchange {
        local: [121; SIZE],
        remote: [0; SIZE],
        sent: 0,
        read: 0,
    };
    for _ in 0..SIZE {
        if exchange.poll(&mut stream).unwrap() {
            break;
        }
    }
    assert_eq!(stream.sent, exchange.local);
    assert_eq!(exchange.remote, std::array::from_fn(|i| i as u8));
}
