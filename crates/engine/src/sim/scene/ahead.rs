//! Unpacks pictures on another thread before anything needs them, so that the
//! game doesn't stop when a weapon or a building first comes into view.
//!
//! It goes by names in datablocks and in the objects of the mission. What isn't
//! ready in time is unpacked when it is needed, so this never changes a picture.
//!
//! A browser has no other thread for it. There each picture of the game leaves
//! time for one of these.
use super::{
    pictures::{find_path, frame_names},
    Scene,
};
use crate::clock::Instant;
use crate::{
    draw::{Picture, Platform},
    picture,
    sim::{data::Data, Sim, DATABLOCKS},
    vfs::File,
    vm::{Objects, Vm},
};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    io,
    rc::Rc,
    sync::mpsc::{channel, Receiver, Sender},
    time::Duration,
};

/// Time for finding names in each picture. One file can take longer.
const TIME: Duration = Duration::from_micros(300);
/// Bytes of pictures that may lie ready at most.
const ROOM: usize = 256 << 20;

enum Work {
    Object(u32),
    Shape(Rc<str>),
    Picture(String),
    Frame(String),
}
struct Helper {
    ask: Sender<(String, File)>,
    done: Receiver<(String, io::Result<Picture>)>,
}
impl Helper {
    fn new(platform: &'static dyn Platform) -> io::Result<Self> {
        let (ask, asked) = channel::<(String, File)>();
        let (answer, done) = channel();
        // It ends when the scene goes.
        let work = move || {
            platform.work_quietly();
            for (path, file) in asked {
                if answer.send((path, unpack(&file))).is_err() {
                    break;
                }
            }
        };
        let name = std::thread::Builder::new().name("pictures".into());
        name.spawn(work)?;
        Ok(Self { ask, done })
    }
}

fn unpack(file: &File) -> io::Result<Picture> {
    picture::read(&file.read()?)
}

#[derive(Default)]
pub(super) struct Ahead {
    work: VecDeque<Work>,
    /// How many datablocks and which placed objects it has looked at.
    blocks: usize,
    placed: u32,
    /// Paths that were asked for, and those that the scene has by now.
    known: HashSet<String>,
    used: HashSet<String>,
    ready: HashMap<String, Picture>,
    /// Bytes of `ready`.
    size: usize,
    helper: Option<Helper>,
}
impl Ahead {
    /// A picture that is ready. From now on the caller has it either way.
    pub fn take(&mut self, path: &str) -> Option<Picture> {
        self.receive();
        self.used.insert(path.into());
        let picture = self.ready.remove(path)?;
        self.size -= picture.pixels.len();
        Some(picture)
    }
    fn receive(&mut self) {
        let Some(helper) = &self.helper else { return };
        let done: Vec<_> = helper.done.try_iter().collect();
        for (path, picture) in done {
            self.keep(path, picture);
        }
    }
    fn keep(&mut self, path: String, picture: io::Result<Picture>) {
        // Whoever needs a broken one says so. Others came too late.
        if let (Ok(picture), false) = (picture, self.used.contains(&path)) {
            self.size += picture.pixels.len();
            self.ready.insert(path, picture);
        }
    }
    pub fn want(&mut self, name: &str) {
        self.work.push_back(Work::Picture(name.into()));
    }
    fn ask(&mut self, vm: &Vm<Sim>, path: String) {
        let known = self.known.contains(&path) || self.used.contains(&path);
        if known || self.size > ROOM {
            return;
        }
        let Some(file) = vm.files.file(&path) else {
            return;
        };
        if self.helper.is_none() {
            self.helper = Helper::new(vm.platform).ok();
        }
        self.known.insert(path.clone());
        if let Some(helper) = &self.helper {
            let _ = helper.ask.send((path, file));
        } else {
            self.keep(path, unpack(&file));
        }
    }
    /// Look at what is new since the last time.
    fn look(&mut self, sim: &Sim) {
        let group = sim.find(DATABLOCKS).and_then(|id| sim.get(id));
        let blocks = group.map_or(&[][..], |group| &group.members);
        if blocks.len() < self.blocks {
            (self.blocks, self.placed) = (0, 0);
        }
        let new = blocks[self.blocks..].iter().copied();
        self.work.extend(new.map(Work::Object));
        self.blocks = blocks.len();
        let new = sim.space.placed.range(self.placed + 1..);
        for id in new {
            self.placed = *id;
            self.work.push_back(Work::Object(*id));
        }
    }
}

impl Scene {
    /// The pictures that are ready, once all work is done.
    #[cfg(test)]
    pub(in crate::sim) fn all_ahead(&mut self, vm: &mut Vm<Sim>) -> &HashMap<String, Picture> {
        self.read_ahead(vm);
        while !self.ahead.work.is_empty() {
            self.read_ahead(vm);
        }
        // Without its end of the line the helper stops after the last one.
        if let Some(Helper { ask, done }) = self.ahead.helper.take() {
            drop(ask);
            let ready = done.iter().filter_map(|(path, p)| Some((path, p.ok()?)));
            self.ahead.ready.extend(ready);
        }
        &self.ahead.ready
    }
    pub(super) fn read_ahead(&mut self, vm: &mut Vm<Sim>) {
        let start = Instant::now();
        self.ahead.receive();
        self.ahead.look(&vm.host);
        while start.elapsed() < TIME {
            let Some(work) = self.ahead.work.pop_front() else {
                break;
            };
            match work {
                Work::Object(id) => self.names_of(vm, id),
                Work::Shape(file) => {
                    if !vm.files.is_file(&format!("shapes/{file}")) {
                        continue;
                    }
                    for material in vm.model(&file).iter().flat_map(|model| &model.materials) {
                        self.ahead.want(&material.name);
                    }
                }
                Work::Picture(name) => {
                    let Some(path) = find_path(vm, &name, true) else {
                        continue;
                    };
                    if !path.ends_with(".ifl") {
                        self.ahead.ask(vm, path);
                    } else if self.ahead.known.insert(path.clone()) {
                        let list = vm.files.read(&path).unwrap_or_default();
                        let names = frame_names(&String::from_utf8_lossy(&list), &path);
                        let frames = names.into_iter().map(|(name, _)| Work::Frame(name));
                        self.ahead.work.extend(frames);
                    }
                }
                Work::Frame(name) => {
                    if let Some(path) = find_path(vm, &name, false) {
                        self.ahead.ask(vm, path);
                    }
                }
            }
        }
    }
    /// Any text in a field can be the name of a shape or a picture.
    fn names_of(&mut self, vm: &Vm<Sim>, id: u32) {
        let Some(object) = vm.host.get(id) else {
            return;
        };
        for data in object.fields.values() {
            let Data::Text(text) = data else { continue };
            if text.to_ascii_lowercase().ends_with(".dts") {
                self.ahead.work.push_back(Work::Shape(text.clone()));
            } else if !text.is_empty() {
                self.ahead.want(text);
            }
        }
    }
}
