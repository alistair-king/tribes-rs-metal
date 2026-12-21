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
type Packet = [u8; 64];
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
        hello[..4].copy_from_slice(b"CTF3");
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
        for (dst, val) in local[32..].as_chunks_mut::<4>().0.iter_mut().zip(values) {
            dst.copy_from_slice(&val.to_le_bytes());
        }
        Self {
            local,
            remote: [0; 64],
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
            1..=6 | 11 | 21 | 24..=29 => self.actions.push(key as u8),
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
        let mut buf = [0; 64];
        self.queue
            .write_moves(&mut buf[..15], 0)
            .ok_or("move overflow")?;
        buf[15] = std::mem::take(&mut self.order);
        buf[16..16 + self.actions.len()].copy_from_slice(&self.actions);
        self.actions.clear();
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
    if packets[0][32..] != packets[1][32..] {
        return Err("player positions or health diverged".into());
    }
    let moves = [decode(&packets[0], tick)?, decode(&packets[1], tick)?];
    for (i, packet) in packets.iter().enumerate() {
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
    let mut frame = [0; 64];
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
            for tick in 0..140 {
                for i in [0, 1, 0] {
                    let c = &mut clients[i];
                    let first = c.exchange.is_none();
                    // Same zero initialization as AppKit's C PlayerFrame.
                    let mut frame: PlayerFrame = unsafe { std::mem::zeroed() };
                    if first {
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
                if tick == 30 {
                    assert_ne!(eyes[0], eyes[1]);
                    assert_ne!(a.game.positions(), before);
                }
            }
            assert_eq!(clients[0].game.health()[1], 0.);
            assert!(clients[0].game.health()[0] > 0.);
            let game = &mut clients[0].game;
            let before = game.positions();
            let mut packets = [[0; 64]; 2];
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
        local: [121; 64],
        remote: [0; 64],
        sent: 0,
        read: 0,
    };
    for _ in 0..64 {
        if exchange.poll(&mut stream).unwrap() {
            break;
        }
    }
    assert_eq!(stream.sent, exchange.local);
    assert_eq!(exchange.remote, std::array::from_fn(|i| i as u8));
}
