//! Everything here is made up. Recordings hold real people's names and chat.
use super::{
    bits::{Reader, Writer},
    greeting::{Greeting, Numbers},
    link::Link,
    packet::{Body, Change, Connection, Head, Rate},
    query::{Info, Letter, Query},
    recording::{self, Block, Recording, Tape},
    wire::{self, Known, Value},
    Sample,
};
use crate::{install, vfs::Vfs};
use std::{collections::BTreeMap, path::Path};

/// Bytes from groups of bits: a value and its width.
fn pack(bits: &[(u32, usize)]) -> Vec<u8> {
    let mut out = Writer::default();
    for (value, width) in bits {
        out.int(*value, *width);
    }
    out.bytes
}
fn number(list: wire::List, class: &str) -> u32 {
    wire::class_number(list, 51, class)
}

#[test]
fn packed_text() {
    // Packed by a separate program with the same table of letters.
    for (bytes, text) in [
        (&[17, 86, 198, 187, 111, 183, 15][..], "Tribes 2"),
        (
            &[25, 118, 217, 62, 178, 183, 9, 83, 139, 181, 110, 13],
            "base/skins~\u{1}",
        ),
    ] {
        assert_eq!(Reader::new(bytes).text().unwrap(), text);
        assert!(Reader::new(&bytes[..4]).text().is_err());
    }
}
#[test]
fn text_that_starts_like_the_last_one() {
    let plain = |text: &str| -> Vec<(u32, usize)> {
        let letters = text.bytes().map(|b| (b.into(), 8));
        [(0, 1), (text.len() as u32, 8)]
            .into_iter()
            .chain(letters)
            .collect()
    };
    let mut bits = vec![(0, 1)];
    bits.extend(plain("flag.dts"));
    bits.extend([(1, 1), (5, 8)]);
    bits.extend(plain("png"));
    let bytes = pack(&bits);
    let mut bits = Reader::new(&bytes);
    bits.share_text();
    assert_eq!(bits.text().unwrap(), "flag.dts");
    assert_eq!(bits.text().unwrap(), "flag.png");
}
/// The original program ran on the same bits and stopped at the same place.
#[test]
fn readers_stop_where_the_original_stops() {
    fn noise(mut state: u32) -> Vec<u8> {
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 16) as u8
        };
        (0..2000).map(|_| next()).collect()
    }
    let lines = include_str!("../../../../tests/traces/readers.txt").lines();
    for line in lines.filter(|line| !line.starts_with('#')) {
        let words: Vec<_> = line.split(' ').collect();
        let numbers: Vec<u32> = words[1..].iter().map(|n| n.parse().unwrap()).collect();
        let [new, seed, end] = numbers[..] else {
            panic!("{line}");
        };
        let bytes = noise(seed);
        let mut bits = Reader::new(&bytes);
        // The vehicle that the original read had a model without wheels.
        let model = wire::Record {
            class: "WheeledVehicleData",
            fields: vec![("shapeFile", Value::Text("none.dts".into()))],
        };
        let mut known = Known {
            protocol: 51,
            datablock: Some(0),
            datablocks: (0..2048).map(|id| (id, model.clone())).collect(),
            wheels: Some(Box::new(|_| Some(0))),
            ..Known::default()
        };
        wire::read(&mut bits, &mut known, words[0], new == 1)
            .unwrap_or_else(|reason| panic!("{line}: {reason}"));
        assert_eq!(bits.pos, end as usize, "{line}");
    }
}

/// The start of a recording in which nothing has happened yet.
fn start() -> Vec<u8> {
    let mut bits = vec![(0, 1); 1024 + 32 + 1];
    bits.extend([(0, 8); 1 + 4 * 6]);
    bits.extend([(0, 32); 16 + 1]);
    bits.extend([(0, 1); 1 + 32 * 32 + 32 + 480]);
    bits.extend([(0, 32); 38]);
    bits.extend([(1, 8), (0, 32), (0, 32)]);
    bits.extend([(0, 32), (0, 32)]);
    bits.extend([(0, 32), (0, 1), (0, 32), (0, 1), (u32::MAX, 32)]);
    bits.extend(
        [(0, 9), (0, 32), (0, 8 + 128), (0, 8 + 128)]
            .iter()
            .flat_map(|(value, width)| {
                let whole = std::iter::repeat_n((*value, 32), width / 32);
                whole.chain([(*value, width % 32)])
            }),
    );
    pack(&bits)
}
fn packet(number: u32, events: &[(u32, usize)], objects: &[(u32, usize)]) -> Vec<u8> {
    let mut bits = vec![(1, 2), (number, 9), (0, 9), (0, 2), (0, 3), (0, 2)];
    // The last move, no flash, warning or lock, not seen by sensors.
    bits.extend([(7, 32), (0, 8)]);
    bits.extend([(0, 1)]);
    bits.extend(events);
    bits.extend([(0, 1)]);
    bits.extend(objects);
    pack(&bits)
}
#[test]
fn events_wait_for_earlier_ones() {
    let (mut connection, _) = Connection::resume(51, &start(), Box::new(|_| None)).unwrap();
    let class = number(wire::List::Events, "SetSensorGroupEvent");
    let event = |place, group| [(1, 1), (0, 1), (place, 7), (class, 6), (group, 5)];
    let mut groups = |bytes: &[u8]| {
        let packet = connection.receive(bytes).unwrap()?;
        let groups = packet
            .events
            .iter()
            .map(|event| event.int("group").unwrap());
        Some(groups.collect::<Vec<_>>())
    };
    let late = packet(1, &event(1, 11), &[(0, 1)]);
    assert_eq!(groups(&late), Some(vec![]));
    assert_eq!(groups(&late), None, "it came twice");
    let first = packet(3, &event(0, 10), &[(0, 1)]);
    assert_eq!(groups(&first), Some(vec![10, 11]));
    let old = packet(2, &event(2, 12), &[(0, 1)]);
    assert_eq!(groups(&old), None, "a newer one was there before");
}
/// In every recording the flag at its end is 0 and nothing follows.
#[test]
fn events_follow_a_question_about_files() {
    let (mut connection, _) = Connection::resume(51, &start(), Box::new(|_| None)).unwrap();
    let ask = number(wire::List::Events, "CRCChallengeEvent");
    let group = number(wire::List::Events, "SetSensorGroupEvent");
    let events = [
        &[(1, 1), (0, 1), (0, 7), (ask, 6)][..],
        &[(5, 32), (0, 32), (7, 32), (1, 1)],
        &[(1, 1), (0, 1), (1, 7), (group, 6), (11, 5)],
    ];
    let bytes = packet(1, &events.concat(), &[(0, 1)]);
    let events = connection.receive(&bytes).unwrap().unwrap().events;
    assert_eq!(events[0].int("sequence"), Some(7));
    assert_eq!(events[0].int("textures"), Some(1));
    assert_eq!(events[1].int("group"), Some(11));
}
#[test]
fn objects_come_change_and_go() {
    let (mut connection, _) = Connection::resume(51, &start(), Box::new(|_| None)).unwrap();
    let class = number(wire::List::Objects, "MissionArea");
    let area = [(1, 1), (5, 32), (6, 32), (7, 32), (8, 32), (0, 32), (0, 32)];
    let head = [(1, 1), (0, 3), (1, 1), (4, 3)];
    let new = [&head[..], &[(0, 1), (class, 7)], &area, &[(0, 1)]].concat();
    let change = [&head[..], &[(0, 1), (0, 1)], &[(0, 1)]].concat();
    let gone = [&head[..], &[(1, 1)], &[(0, 1)]].concat();
    let mut receive = |number, objects: &[_]| {
        let packet = connection.receive(&packet(number, &[], objects));
        let mut objects = packet.unwrap().unwrap().objects;
        assert_eq!(objects.len(), 1);
        objects.remove(0)
    };
    let (4, Change::New(object)) = receive(1, &new) else {
        panic!("not new");
    };
    let sides: Vec<_> = object.all("area").cloned().collect();
    assert_eq!(object.class, "MissionArea");
    assert_eq!(sides, [5, 6, 7, 8].map(Value::Word));
    assert!(matches!(receive(2, &change), (4, Change::Update(_))));
    assert!(matches!(receive(3, &gone), (4, Change::Delete)));
    // It is gone, so its number needs a class again.
    assert!(matches!(receive(4, &new), (4, Change::New(_))));
}
#[test]
fn nonsense_is_refused() {
    let (mut connection, _) = Connection::resume(51, &start(), Box::new(|_| None)).unwrap();
    assert!(connection.receive(&[]).is_err());
    let extra = [packet(1, &[], &[(0, 1)]), vec![0; 2]].concat();
    assert!(connection.receive(&extra).is_err());
    let unknown = [(1, 1), (0, 3), (1, 1), (4, 3), (0, 1), (127, 7), (0, 1)];
    assert!(connection.receive(&packet(2, &[], &unknown)).is_err());
}

/// A file with these blocks. They are stored without compression.
/// A million packets of noise, half of them with a head that fits, so that the
/// rest is read.
#[test]
fn noise_by_the_million() {
    let read = |seed: u32| {
        let mut dice = seed + 1;
        let mut roll = move || crate::vm::random(&mut dice) >> 8;
        let new = || Link::<()>::new(51, false, "packet", [stock_wheels(), stock_wheels()]);
        let (mut link, mut number, mut whole) = (new(), 0, 0);
        for i in 0..125_000u32 {
            if i % 1000 == 0 {
                (link, number) = (new(), 0);
            }
            let mut bytes: Vec<u8> = (0..roll() % 300).map(|_| roll() as u8).collect();
            if i % 2 == 0 {
                number = (number + 1) % 512;
                let head = pack(&[(1, 1), (0, 1), (number, 9), (0, 9), (0, 2), (0, 3)]);
                // The last bits of the head share a byte with what follows.
                bytes.splice(..bytes.len().min(head.len()), head);
            }
            if let Ok(received) = link.receive(&bytes) {
                whole += u32::from(received.packet.is_some());
            }
            assert!(link.backlog() == 0 && link.inn.known.ghosts.len() <= 1 << 10);
            assert!(link.inn.known.datablocks.len() <= 1 << 11);
        }
        whole
    };
    let threads: Vec<_> = (0..8)
        .map(|n| std::thread::spawn(move || read(n)))
        .collect();
    let whole = threads.into_iter().map(|thread| thread.join().unwrap());
    assert!(whole.sum::<u32>() > 0);
}
fn file(protocol: u32, blocks: &[u8]) -> Vec<u8> {
    let mut file = b"\x11Tribes2 Recording".to_vec();
    for word in [protocol << 16 | 4, 96, 3] {
        file.extend(word.to_le_bytes());
    }
    file.extend([0; 3]);
    let size = blocks.len() as u16;
    file.push(1);
    file.extend(size.to_le_bytes());
    file.extend((!size).to_le_bytes());
    file.extend(blocks);
    file
}
fn blocks(times: Option<[u32; 4]>) -> Vec<u8> {
    let mut step = [0; 64];
    for axis in 0..3 {
        step[axis * 4] = 16;
    }
    let view = [&[1, 0, 0, 0][..], &90f32.to_le_bytes()].concat();
    let blocks: [(u16, &[u8]); 4] = [(2, &step), (0, &[1, 2, 3]), (2, &step), (3, &view)];
    let mut out = Vec::new();
    for (i, (kind, body)) in blocks.iter().enumerate() {
        out.extend(times.map_or(vec![], |times| times[i].to_le_bytes().to_vec()));
        out.extend((kind << 12 | body.len() as u16).to_le_bytes());
        out.extend(*body);
    }
    out
}
fn times(recording: &Recording) -> Vec<u32> {
    recording.blocks().map(|block| block.unwrap().0).collect()
}
#[test]
fn blocks_of_a_recording() {
    let recording = Recording::parse(&file(51, &blocks(None))).unwrap();
    assert_eq!((recording.protocol, recording.length_ms), (51, 96));
    assert!(!recording.cut);
    // Only moves tell the time.
    assert_eq!(times(&recording), [0, 32, 32, 64]);
    let all: Vec<_> = recording.blocks().map(|block| block.unwrap().1).collect();
    assert!(matches!(&all[0], Block::Move(step) if step.axes == [16; 3]));
    assert_eq!(all[1], Block::Packet(&[1, 2, 3]));
    assert_eq!(all[3], Block::View(true, 90.));

    // The connection stalled between the second and the third.
    let stalled = [10, 40, 5000, 5000];
    let recording = Recording::parse(&file(48, &blocks(Some(stalled)))).unwrap();
    assert_eq!(times(&recording), stalled);
}
#[test]
fn broken_recordings() {
    let whole = file(51, &blocks(None));
    let cut = Recording::parse(&whole[..whole.len() - 3]).unwrap();
    assert!(cut.cut);
    assert_eq!(times(&cut), [0, 32, 32]);
    for end in [0, 10, 20, 29, 31] {
        assert!(Recording::parse(&whole[..end]).is_err(), "{end}");
    }
    assert!(Recording::parse(&file(50, &blocks(None))).is_err());
    let recording = Recording::parse(&file(51, &[0, 0x70])).unwrap();
    assert!(recording.blocks().next().unwrap().is_err());
}

fn stock_wheels() -> wire::Wheels {
    let root = Path::new(crate::ROOT);
    let installer = root.join(crate::INSTALLER);
    let game = install::game_data(&installer, &root.join("cache")).unwrap();
    recording::wheels(Vfs::open(&game, Path::new("none")).unwrap())
}
/// Set `TRIBES_RECORDINGS` to a folder with `.rec` files.
#[test]
#[ignore = "requires recordings and the local installer"]
fn real_recordings_are_read_to_the_last_bit() {
    let Some(folder) = std::env::var_os("TRIBES_RECORDINGS") else {
        println!("skipped: TRIBES_RECORDINGS isn't set");
        return;
    };
    let files = std::fs::read_dir(folder).unwrap();
    let files = files.map(|file| file.unwrap().path());
    let files: Vec<_> = files
        .filter(|file| file.extension().is_some_and(|end| end == "rec"))
        .collect();
    assert!(!files.is_empty());
    std::thread::scope(|scope| {
        for (i, file) in files.iter().enumerate() {
            scope.spawn(move || {
                let recording = Recording::open(file).unwrap();
                let wheels = stock_wheels();
                let (mut connection, _) = recording.start(wheels).unwrap();
                let mut faults = BTreeMap::<String, u32>::new();
                let mut end = 0;
                for block in recording.blocks() {
                    let (now, block) = block.unwrap();
                    end = now;
                    if let Block::Packet(bytes) = block {
                        if let Err(reason) = connection.receive(bytes) {
                            *faults.entry(reason).or_default() += 1;
                        }
                    }
                }
                // No names of files here, since they can hold names of people.
                assert!(faults.is_empty(), "recording {i}: {faults:?}");
                let gap = recording.length_ms.abs_diff(end);
                assert!(recording.cut || gap < 3000, "recording {i}: {gap} ms");
            });
        }
    });
}
/// If two records say the same. Places and directions may be a step apart.
fn alike(a: &wire::Record, b: &wire::Record) -> bool {
    let near = |a: &[f32; 3], b: &[f32; 3], step: f32| {
        let mut pairs = a.iter().zip(b);
        pairs.all(|(a, b)| (a - b).abs() <= step)
    };
    let mut pairs = a.fields.iter().zip(&b.fields);
    a.class == b.class
        && a.fields.len() == b.fields.len()
        && pairs.all(|(a, b)| {
            a.0 == b.0
                && match (&a.1, &b.1) {
                    (Value::Place(p), Value::Place(q)) => {
                        let turns = ["damageDir", "shield", "excessDirection"].contains(&a.0);
                        near(p, q, if turns { 0.06 } else { 0.011 })
                    }
                    (Value::Record(a), Value::Record(b)) => alike(a, b),
                    (a, b) => a == b,
                }
        })
}
/// The records of real packets are written again. Reading that gives the same.
#[test]
#[ignore = "requires recordings and the local installer"]
fn real_packets_are_written_like_the_original() {
    let Some(folder) = std::env::var_os("TRIBES_RECORDINGS") else {
        println!("skipped: TRIBES_RECORDINGS isn't set");
        return;
    };
    let files = std::fs::read_dir(folder).unwrap();
    let files = files.map(|file| file.unwrap().path());
    let files: Vec<_> = files
        .filter(|file| file.extension().is_some_and(|end| end == "rec"))
        .collect();
    std::thread::scope(|scope| {
        for (i, file) in files.iter().enumerate() {
            scope.spawn(move || {
                let recording = Recording::open(file).unwrap();
                let ends = [(); 3].map(|()| recording.start(stock_wheels()).unwrap().0);
                let [mut first, mut writer, mut second] = ends.map(|end| end.known);
                let (mut all, mut same_length, mut without_group) = (0, 0, 0);
                for block in recording.blocks() {
                    let Block::Packet(bytes) = block.unwrap().1 else {
                        continue;
                    };
                    let mut bits = Reader::new(bytes);
                    let head = Head::read(&mut bits).unwrap();
                    if bits.left() < 8 {
                        continue;
                    }
                    let body = Body::read(&mut bits, &mut first, "packet").unwrap();
                    let mut out = Writer::default();
                    head.write(&mut out);
                    body.write(&mut out, &mut writer)
                        .unwrap_or_else(|reason| panic!("recording {i}: {reason}"));
                    all += 1;
                    same_length += u32::from(out.pos == bits.pos);
                    without_group += u32::from(out.pos + 6 == bits.pos);
                    let mut again = Reader::new(&out.bytes);
                    assert_eq!(Head::read(&mut again).unwrap(), head);
                    let back = Body::read(&mut again, &mut second, "packet").unwrap();
                    assert_eq!(back.rates, body.rates);
                    assert!(alike(&back.view, &body.view), "recording {i}: the view");
                    assert_eq!(back.events.len(), body.events.len());
                    assert_eq!(back.ordered.len(), body.ordered.len());
                    let events = body.events.iter().zip(&back.events);
                    let ordered = body.ordered.iter().zip(&back.ordered);
                    for (a, b) in events.chain(ordered.map(|(a, b)| (&a.1, &b.1))) {
                        assert!(alike(a, b), "recording {i}: {}", a.class);
                    }
                    assert_eq!(back.objects.changes.len(), body.objects.changes.len());
                    for (a, b) in body.objects.changes.iter().zip(&back.objects.changes) {
                        assert_eq!(a.0, b.0);
                        let same = match (&a.1, &b.1) {
                            (Change::New(a), Change::New(b))
                            | (Change::Update(a), Change::Update(b)) => alike(a, b),
                            (a, b) => a == b,
                        };
                        let known = first.ghosts.get(&a.0).map(|ghost| ghost.class);
                        assert!(same, "recording {i}: {known:?}");
                    }
                }
                // Some servers keep sending the six groups of `ShapeBase` with nothing in
                // them, which we leave out. Distances at the limit between two sizes
                // make the rest.
                let other = all - same_length - without_group;
                assert!(other <= all / 50, "{other} of {all}");
                assert!(without_group <= all / 10, "{without_group} of {all}");
            });
        }
    });
}
/// Who drives a car controls their player, who passes it on. So the wheels still
/// come, unlike for a car that the connection controls itself. No flag says which.
#[test]
fn a_driver_hears_about_the_wheels() {
    let word = |n: usize| Value::Word(n as u32);
    for direct in [false, true] {
        let known = || {
            let mut data = wire::Record::default();
            data.fields.push(("shapeFile", Value::Text("car".into())));
            let mut known = Known {
                protocol: 51,
                wheels: Some(Box::new(|_| Some(6))),
                control: Some(if direct { 5 } else { 4 }),
                ..Known::default()
            };
            known.datablocks.insert(9, data);
            let class = "WheeledVehicle";
            let datablock = Some(9);
            known.ghosts.insert(5, wire::Ghost { class, datablock });
            known
        };
        let built = wire::build(51, "WheeledVehicle", false, &|ask| match ask.name {
            "controlled" => Some(Value::Number(1.)),
            "direct" => Some(Value::Number(direct.into())),
            _ => None,
        });
        let mut car = built.record(|_| true);
        if !direct {
            car.fields.extend((0..18).map(|n| ("wheel", word(n))));
        }
        let sent = Change::Update(car);
        let mut out = Writer::default();
        sent.write(&mut out, &mut known(), 5, 10).unwrap();
        out.int(0x2a, 6);
        let mut bits = Reader::new(&out.bytes);
        assert!(bits.flag().unwrap());
        let (number, back) = Change::read(&mut bits, &mut known(), 10).unwrap();
        assert_eq!((number, back), (5, sent));
        assert_eq!(bits.int(6).unwrap(), 0x2a, "all of it was read");
    }
}
/// What a player sends to the server.
#[test]
fn what_a_player_sends() {
    let step = Sample {
        axes: [-1., 1., 0.],
        rotation: [0.5, 0., -0.25],
        free_look: true,
        triggers: [true, false, false, false, false, true],
    };
    let step = step.quantize().unwrap();
    let number = |n: u32| Value::Number(n.into());
    let body = Body {
        rates: [Some(Rate { pause: 32, size: 3 }), None],
        view: wire::Record {
            class: "client",
            fields: vec![
                ("firstPerson", number(1)),
                ("cameraValue", Value::Word(0)),
                ("first", Value::Word(7)),
                ("count", number(2)),
                ("move", Value::Move(step)),
                ("move", Value::Move(step)),
                ("fov", Value::None),
            ],
        },
        ordered: vec![127, 0, 5]
            .into_iter()
            .map(|place| {
                let fields = vec![
                    ("count", number(2)),
                    ("arg", Value::Tag(9)),
                    ("arg", Value::Number(-300.)),
                ];
                (
                    place,
                    wire::Record {
                        class: "RemoteCommandEvent",
                        fields,
                    },
                )
            })
            .collect(),
        ..Body::default()
    };
    let mut known = Known {
        protocol: 51,
        ..Known::default()
    };
    let mut out = Writer::default();
    body.write(&mut out, &mut known).unwrap();
    let back = Body::read(&mut Reader::new(&out.bytes), &mut known, "client");
    assert_eq!(back.unwrap(), body);
}
#[test]
fn greetings_come_back_the_same() {
    let numbers = Numbers {
        server: 0x1234_5678,
        client: 7,
    };
    let (protocol, client, id) = (51, 7, 1300);
    let (password, why) = ("open".to_owned(), "CR_SERVERFULL".to_owned());
    let args = vec!["Player".into(), "Human Male".into(), String::new()];
    let all = [
        Greeting::Ask {
            protocol,
            client,
            password,
        },
        Greeting::Refuse {
            client,
            why: why.clone(),
        },
        Greeting::Answer { protocol, numbers },
        Greeting::Join {
            numbers,
            protocol,
            args,
        },
        Greeting::Reject {
            numbers,
            why: why.clone(),
        },
        Greeting::Accept {
            numbers,
            protocol,
            id,
        },
        Greeting::Leave { numbers, why },
    ];
    for greeting in all {
        let bytes = greeting.write();
        assert_eq!(Greeting::read(&bytes), Ok(Some(greeting)));
        assert!(Greeting::read(&bytes[..6]).is_err());
    }
    // The first message by the original, byte for byte, as its code builds it.
    let ask = Greeting::Ask {
        protocol,
        client,
        password: "ab".into(),
    };
    assert_eq!(ask.write()[..9], [26, 51, 0, 0, 0, 7, 0, 0, 0]);
}
/// Numbers of events repeat after 128. One that goes out again must not share a
/// packet with a later one that looks the same.
#[test]
fn a_lost_event_holds_up_later_ones() {
    let wheels = || [(); 2].map(|()| -> wire::Wheels { Box::new(|_| None) });
    let mut server = Link::<()>::new(51, true, "client", wheels());
    let mut player = Link::<()>::new(51, true, "packet", wheels());
    let view = wire::Record {
        class: "packet",
        fields: vec![
            ("acknowledged", Value::Word(0)),
            ("pinged", Value::Number(0.)),
            ("jammed", Value::Number(0.)),
        ],
    };
    let all: Vec<_> = (0..400).collect();
    for number in &all {
        server.post(wire::Record {
            class: "SetMissionCRCEvent",
            fields: vec![("crc", Value::Word(*number))],
        });
    }
    let (mut heard, mut lost) = (Vec::new(), 0);
    for round in 0..100 {
        // The first packet has room for a few events only, and gets lost.
        let size = if round == 0 { 20 } else { 450 };
        let before = server.place().1;
        let bytes = server.send(size, [None; 2], &view, |bits, _| {
            bits.flag(false);
            Ok(())
        });
        assert!(round > 0 || (1..10).contains(&(server.place().1 - before)));
        if round > 0 {
            let packet = player.receive(&bytes.unwrap()).unwrap().packet;
            for event in packet.into_iter().flat_map(|packet| packet.events) {
                match event.get("crc") {
                    Some(Value::Word(number)) => heard.push(*number),
                    _ => panic!("{event:?}"),
                }
            }
        }
        if round % 5 == 4 {
            let received = server.receive(&player.sign(true)).unwrap();
            lost += received.fates.iter().filter(|fate| !fate.arrived).count();
        }
    }
    assert_eq!((lost, heard), (1, all));
}
/// Two sides that lose a third of all packets, and get some twice.
#[test]
fn events_survive_a_bad_line() {
    let wheels = || [(); 2].map(|()| -> wire::Wheels { Box::new(|_| None) });
    let mut server = Link::<u32>::new(51, true, "client", wheels());
    let mut player = Link::<u32>::new(51, true, "packet", wheels());
    let view = wire::Record {
        class: "packet",
        fields: vec![
            ("acknowledged", Value::Word(0)),
            ("pinged", Value::Number(0.)),
            ("jammed", Value::Number(0.)),
        ],
    };
    let steps = wire::Record {
        class: "client",
        fields: vec![
            ("firstPerson", Value::Number(1.)),
            ("cameraValue", Value::Word(0)),
            ("first", Value::Word(0)),
            ("count", Value::Number(0.)),
        ],
    };
    let command = |text: Value| wire::Record {
        class: "RemoteCommandEvent",
        fields: vec![("count", Value::Number(1.)), ("arg", text)],
    };
    let mut dice = 1u32;
    let mut roll = || {
        dice = dice.wrapping_mul(48271) % 0x7fff_ffff;
        dice % 3
    };
    let most = 1500;
    let (mut texts, mut heard) = (BTreeMap::new(), Vec::new());
    let (mut fates, mut sent) = (Vec::new(), 0);
    for round in 0..3000 {
        if round < most {
            let text = server.tag(&format!("text {round}"));
            server.post(command(text));
        }
        if server.is_full() {
            let sign = server.sign(false);
            if player.receive(&sign).unwrap().asked {
                server
                    .receive(&player.sign(true))
                    .unwrap()
                    .fates
                    .into_iter()
                    .for_each(|fate| fates.push((fate.rest, fate.arrived)));
            }
        }
        if !server.is_full() {
            sent += 1;
            let bytes = server.send(60, [None; 2], &view, |bits, _| {
                bits.flag(false);
                Ok(sent)
            });
            let bytes = bytes.unwrap();
            for _ in 0..roll() {
                let packet = player.receive(&bytes).unwrap().packet;
                for event in packet.into_iter().flat_map(|packet| packet.events) {
                    let known = event.get("arg").cloned();
                    match (event.int("index"), known) {
                        (Some(index), _) => {
                            texts.insert(index as u32, event.text("text").unwrap().to_owned());
                        }
                        (_, Some(Value::Tag(number))) => heard.push(texts[&number].clone()),
                        _ => panic!("{event:?}"),
                    }
                }
            }
        }
        let bytes = player
            .send(200, [None; 2], &steps, |_, _| Ok(0))
            .unwrap_or_default();
        if roll() > 0 {
            let received = server.receive(&bytes).unwrap();
            fates.extend(received.fates.iter().map(|fate| (fate.rest, fate.arrived)));
        }
    }
    let expected: Vec<_> = (0..most).map(|i| format!("text {i}")).collect();
    assert_eq!(heard, expected);
    // Each packet has one fate, in order. About a third got lost.
    assert!(fates.iter().map(|fate| fate.0).eq(1..=fates.len() as u32));
    let lost = fates.iter().filter(|fate| !fate.1).count();
    assert!((fates.len() / 4..fates.len() / 2).contains(&lost), "{lost}");
}

#[test]
fn questions_about_servers_come_back_the_same() {
    let info = Info {
        rules: "base".into(),
        kind: "Capture the Flag".into(),
        mission: "Made Up".into(),
        flags: Info::DEDICATED | Info::PURE,
        players: 3,
        most_players: 64,
        bots: 2,
        speed: 733,
        about: "Two\nlines".into(),
        status: "2\nOne\t1\nTwo\t0\n0".into(),
    };
    let pong = Query::Pong {
        version: 25034,
        name: "A server".into(),
    };
    for query in [Query::Ping, Query::Ask, pong, Query::Tell(info.clone())] {
        for flags in [0, 2] {
            let letter = Letter {
                flags,
                key: 0x1234_5678,
                query: query.clone(),
            };
            let bytes = letter.write();
            assert_eq!(Letter::read(&bytes), Ok(Some(letter)));
            for end in 1..bytes.len() {
                assert!(Letter::read(&bytes[..end]).is_err());
            }
        }
    }
    // The layout of the original without packed texts.
    let ping = Letter {
        flags: 2,
        key: 1,
        query: Query::Ping,
    };
    assert_eq!(ping.write(), [14, 2, 1, 0, 0, 0]);
    let long = Letter {
        flags: 0,
        key: 1,
        query: Query::Tell(Info {
            status: "x".repeat(5000),
            ..info
        }),
    };
    assert!(long.write().len() <= 1500);
    assert!(Letter::read(&long.write()).is_ok());
}
/// The picture at the start of real recordings is written again, bit for bit.
#[test]
#[ignore = "requires recordings and the local installer"]
fn real_starts_are_written_like_the_original() {
    let Some(folder) = std::env::var_os("TRIBES_RECORDINGS") else {
        println!("skipped: TRIBES_RECORDINGS isn't set");
        return;
    };
    let files = std::fs::read_dir(folder).unwrap();
    let files = files.map(|file| file.unwrap().path());
    let files: Vec<_> = files
        .filter(|file| file.extension().is_some_and(|end| end == "rec"))
        .collect();
    std::thread::scope(|scope| {
        for (i, file) in files.iter().enumerate() {
            scope.spawn(move || {
                let recording = Recording::open(file).unwrap();
                // We only make recordings of the last version.
                if recording.protocol != 51 {
                    return;
                }
                let (_, start) = recording.start(stock_wheels()).unwrap();
                let write = |record: &wire::Record| {
                    let mut known = Known {
                        protocol: 51,
                        ..Known::default()
                    };
                    let mut out = Writer::default();
                    let result = wire::write(&mut out, &mut known, record, true);
                    (out, result)
                };
                // Objects may be written another way with the same meaning. All
                // that comes before them has to be the same.
                let objects = start.fields.iter().position(|field| field.0 == "ghosting");
                let mut before = start.clone();
                before.fields.truncate(objects.unwrap() + 1);
                let (out, _) = write(&before);
                let whole = (out.pos - 1) / 8;
                let same = out.bytes[..whole] == recording.start[..whole];
                assert!(same, "recording {i}");
                let (out, result) = write(&start);
                result.unwrap_or_else(|reason| panic!("recording {i}: {reason}"));
                let again = Connection::resume(51, &out.bytes, stock_wheels());
                assert!(alike(&again.unwrap().1, &start), "recording {i}");
            });
        }
    });
}
/// The blocks of real recordings, written again.
#[test]
#[ignore = "requires recordings"]
fn real_blocks_are_written_like_the_original() {
    let Some(folder) = std::env::var_os("TRIBES_RECORDINGS") else {
        println!("skipped: TRIBES_RECORDINGS isn't set");
        return;
    };
    let files = std::fs::read_dir(folder).unwrap();
    let files = files.map(|file| file.unwrap().path());
    std::thread::scope(|scope| {
        for (i, file) in files.enumerate() {
            scope.spawn(move || {
                if file.extension().is_none_or(|end| end != "rec") {
                    return;
                }
                let recording = Recording::open(&file).unwrap();
                if recording.protocol != 51 {
                    return;
                }
                let mut tape = Tape::default();
                for block in recording.blocks() {
                    tape.add(block.unwrap().1);
                }
                let (own, real) = (&tape.stream, &recording.stream);
                assert!(own.len() <= real.len());
                let mut at = 0;
                while at < own.len() {
                    let head = u16::from_le_bytes([own[at], own[at + 1]]);
                    let end = at + 2 + usize::from(head & 0xfff);
                    // Whatever happened to be in the original's memory.
                    let chance =
                        |n: usize| matches!((head >> 12, n - at), (2, 50..58 | 65) | (3, 3..6));
                    let odd = (at..end).find(|n| own[*n] != real[*n] && !chance(*n));
                    let odd = odd.map(|n| n - at);
                    assert_eq!(odd, None, "recording {i}: kind {}", head >> 12);
                    at = end;
                }
            });
        }
    });
}
/// What we record can be read again.
#[test]
fn a_recording_is_made() {
    let step = Sample {
        axes: [-1., 0.5, 1.],
        rotation: [0.25, -0.5, 0.],
        free_look: true,
        triggers: [true, false, false, true, false, true],
    };
    let step = step.quantize().unwrap();
    let blocks = [
        Block::Packet(&[1, 2, 3]),
        Block::View(true, 90.),
        Block::Move(step),
        Block::Sent,
        Block::Move(step),
    ];
    let mut tape = Tape::default();
    blocks.iter().for_each(|block| tape.add(*block));
    let file = tape.file().unwrap();
    assert_eq!(Recording::head(&file).unwrap(), (recording::NEWEST, 64));
    let back = Recording::parse(&file).unwrap();
    assert!(!back.cut);
    let back: Vec<_> = back.blocks().map(|block| block.unwrap().1).collect();
    assert_eq!(back, blocks);
}

/// A sign of life has the number of the packet before it. One that overtakes
/// that packet must not make it count as arrived, as nobody reads it any more.
#[test]
fn an_overtaken_packet_counts_as_lost() {
    let wheels = || [(); 2].map(|()| -> wire::Wheels { Box::new(|_| None) });
    let mut server = Link::<()>::new(51, true, "client", wheels());
    let mut player = Link::<()>::new(51, true, "packet", wheels());
    let view = wire::Record {
        class: "packet",
        fields: vec![
            ("acknowledged", Value::Word(0)),
            ("pinged", Value::Number(0.)),
            ("jammed", Value::Number(0.)),
        ],
    };
    server.post(wire::Record {
        class: "SetMissionCRCEvent",
        fields: vec![("crc", Value::Word(7))],
    });
    let send = |server: &mut Link<()>| {
        let bytes = server.send(450, [None; 2], &view, |bits, _| {
            bits.flag(false);
            Ok(())
        });
        bytes.unwrap()
    };
    let late = send(&mut server);
    player.receive(&server.sign(false)).unwrap();
    assert!(player.receive(&late).unwrap().packet.is_none());
    let fates = server.receive(&player.sign(true)).unwrap().fates;
    assert!(!fates[0].arrived);
    let again = send(&mut server);
    let packet = player.receive(&again).unwrap().packet.unwrap();
    assert_eq!(packet.events.len(), 1);
    // The same one once more changes nothing.
    assert!(player.receive(&again).unwrap().packet.is_none());
    let fates = server.receive(&player.sign(true)).unwrap().fates;
    assert!(fates[0].arrived);
}
