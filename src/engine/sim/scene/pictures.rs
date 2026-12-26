//! Finds the picture that a name in a shape, a building or a script means.
use super::Scene;
use crate::engine::{draw::Picture, sim::Sim, vm::Vm};
use std::collections::HashMap;

const EXTENSIONS: [&str; 4] = ["png", "jpg", "bmp", "gif"];
/// Lists of frames count time in this many steps a second.
const LIST_RATE: f32 = 30.;

#[derive(Clone)]
enum Found {
    Picture(u32),
    /// Pictures, each with the step in which it ends.
    Frames(Vec<(u32, u32)>),
    /// Drawn white.
    Missing,
}
#[derive(Default)]
pub(super) struct Pictures {
    known: HashMap<String, Found>,
}

/// The file of a picture. Lists of frames are found only if wanted.
pub(in super::super) fn path(vm: &mut Vm<Sim>, name: &str, lists: bool) -> Option<String> {
    let name = &name.trim().to_ascii_lowercase().replace('\\', "/");
    // Some names have a dot of their own, such as `base.lmale`.
    let known = EXTENSIONS.iter().chain(&["ifl", "bm8"]);
    let stem = name
        .rsplit_once('.')
        .filter(|(_, end)| known.clone().any(|known| known == end))
        .map_or(&**name, |(stem, _)| stem);
    let folders = ["textures/", "textures/skins/", ""];
    let mut paths = folders.iter().map(|folder| format!("{folder}{stem}"));
    let path = paths.find_map(|path| {
        let lists = ["ifl"].iter().filter(|_| lists);
        let mut all = lists.chain(&EXTENSIONS);
        all.find_map(|end| {
            let path = format!("{path}.{end}");
            vm.files.is_file(&path).then_some(path)
        })
    });
    if path.is_none() && !name.is_empty() {
        vm.unusable(&format!("textures/{name}"), "no such picture");
    }
    path
}

impl Scene {
    /// Load a picture once. The name has no extension, or any. Without a
    /// matching file the result is 0.
    pub(super) fn picture(&mut self, vm: &mut Vm<Sim>, name: &str) -> u32 {
        let name = name.trim().to_ascii_lowercase().replace('\\', "/");
        if !self.pictures.known.contains_key(&name) {
            let found = self.find_picture(vm, &name, true);
            self.pictures.known.insert(name.clone(), found);
        }
        match &self.pictures.known[&name] {
            Found::Picture(id) => *id,
            Found::Missing => 0,
            Found::Frames(frames) => {
                let steps = frames.last().map_or(1, |(_, end)| *end).max(1);
                let now = (self.clock * LIST_RATE) as u32 % steps;
                let frame = frames.iter().find(|(_, end)| now < *end);
                frame.map_or(0, |(id, _)| *id)
            }
        }
    }
    fn find_picture(&mut self, vm: &mut Vm<Sim>, name: &str, lists: bool) -> Found {
        let Some(path) = path(vm, name, lists) else {
            return Found::Missing;
        };
        let bytes = match vm.files.read(&path) {
            Ok(bytes) => bytes,
            Err(e) => {
                vm.unusable(&path, e);
                return Found::Missing;
            }
        };
        if path.ends_with(".ifl") {
            return self.frames(vm, &String::from_utf8_lossy(&bytes), &path);
        }
        match Picture::read(&bytes) {
            Ok(picture) => Found::Picture(self.feed.add_picture(picture)),
            Err(e) => {
                vm.unusable(&path, e);
                Found::Missing
            }
        }
    }
    fn frames(&mut self, vm: &mut Vm<Sim>, list: &str, path: &str) -> Found {
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        let folder = folder.strip_prefix("textures/").unwrap_or(folder);
        let mut end = 0;
        let mut frames = Vec::new();
        for line in list.lines() {
            let mut words = line.split_whitespace();
            let Some(name) = words.next() else { continue };
            end += words
                .next()
                .and_then(|n| n.parse().ok())
                .unwrap_or(1)
                .max(1);
            // A frame often has the name of its own list, so look for pictures.
            let name = format!("{folder}/{name}").to_ascii_lowercase();
            if let Found::Picture(id) = self.find_picture(vm, &name, false) {
                frames.push((id, end));
            }
        }
        Found::Frames(frames)
    }
}
