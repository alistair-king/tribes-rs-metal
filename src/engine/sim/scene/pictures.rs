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
    /// Also under the names as they were asked for.
    known: HashMap<String, Found>,
    /// By skin and then by material, the name of the picture.
    skins: HashMap<String, HashMap<String, String>>,
    /// Pictures of lists. A list can have the same name as one of them.
    frames: HashMap<String, u32>,
}

/// The file of a picture. Lists of frames are found only if wanted.
pub(in super::super) fn path(vm: &mut Vm<Sim>, name: &str, lists: bool) -> Option<String> {
    let path = find_path(vm, name, lists);
    let name = name.trim().to_ascii_lowercase().replace('\\', "/");
    if path.is_none() && !name.is_empty() {
        vm.unusable(&format!("textures/{name}"), "no such picture");
    }
    path
}
pub(super) fn find_path(vm: &Vm<Sim>, name: &str, lists: bool) -> Option<String> {
    let name = &name.trim().to_ascii_lowercase().replace('\\', "/");
    // Some names have a dot of their own, such as `base.lmale`.
    let known = EXTENSIONS.iter().chain(&["ifl", "bm8"]);
    let stem = name
        .rsplit_once('.')
        .filter(|(_, end)| known.clone().any(|known| known == end))
        .map_or(&**name, |(stem, _)| stem);
    let folders = ["textures/", "textures/skins/", ""];
    let mut paths = folders.iter().map(|folder| format!("{folder}{stem}"));
    paths.find_map(|path| {
        let lists = ["ifl"].iter().filter(|_| lists);
        let mut all = lists.chain(&EXTENSIONS);
        all.find_map(|end| {
            let path = format!("{path}.{end}");
            vm.files.is_file(&path).then_some(path)
        })
    })
}
/// The pictures of a list, each with the step in which it ends.
pub(super) fn frame_names(list: &str, path: &str) -> Vec<(String, u32)> {
    let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
    let folder = folder.strip_prefix("textures/").unwrap_or(folder);
    let mut end = 0;
    let frame = |line: &str| {
        let mut words = line.split_whitespace();
        let name = words.next()?;
        let steps = words.next().and_then(|n| n.parse().ok());
        end += steps.unwrap_or(1).max(1);
        Some((format!("{folder}/{name}").to_ascii_lowercase(), end))
    };
    list.lines().filter_map(frame).collect()
}
fn skin_name(vm: &Vm<Sim>, material: &str, skin: &str) -> Option<String> {
    let (folder, last) = material.rsplit_once('/').unwrap_or(("", material));
    let kind = last.strip_prefix("base.")?;
    let own = format!("{folder}/{skin}.{kind}");
    let own = own.trim_start_matches('/').to_ascii_lowercase();
    let exists = |folder: &str| {
        let path = format!("{folder}{own}");
        vm.files.is_file(&path) || vm.files.is_file(&format!("{path}.png"))
    };
    let exists = ["textures/", "textures/skins/"].into_iter().any(exists);
    exists.then_some(own)
}

impl Scene {
    /// Load a picture once. The name has no extension, or any. Without a
    /// matching file the result is 0.
    pub(super) fn picture(&mut self, vm: &mut Vm<Sim>, name: &str) -> u32 {
        if !self.pictures.known.contains_key(name) {
            let plain = name.trim().to_ascii_lowercase().replace('\\', "/");
            let known = self.pictures.known.get(&plain).cloned();
            let found = known.unwrap_or_else(|| self.find_picture(vm, &plain, true));
            self.pictures.known.insert(plain, found.clone());
            self.pictures.known.insert(name.into(), found);
        }
        match &self.pictures.known[name] {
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
    /// The picture of a material. `base.lmale` becomes the player's own skin
    /// where one exists.
    pub(super) fn skinned(&mut self, vm: &mut Vm<Sim>, material: &str, skin: &str) -> u32 {
        let of_skin = self.pictures.skins.get(skin);
        let name = match of_skin.and_then(|names| names.get(material)) {
            Some(name) => name.clone(),
            None => {
                let name = skin_name(vm, material, skin).unwrap_or(material.into());
                let of_skin = self.pictures.skins.entry(skin.into()).or_default();
                of_skin.insert(material.into(), name.clone());
                name
            }
        };
        self.picture(vm, &name)
    }
    fn find_picture(&mut self, vm: &mut Vm<Sim>, name: &str, lists: bool) -> Found {
        let Some(path) = path(vm, name, lists) else {
            return Found::Missing;
        };
        if let Some(picture) = self.ahead.take(&path) {
            return Found::Picture(self.feed.add_picture(picture));
        }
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
        let mut frames = Vec::new();
        for (name, end) in frame_names(list, path) {
            // A frame often has the name of its own list, so look for pictures.
            // Many lists show the same frame again and again.
            let found = self.pictures.frames.get(&name).copied();
            let found = found.or_else(|| match self.find_picture(vm, &name, false) {
                Found::Picture(id) => Some(id),
                _ => None,
            });
            if let Some(id) = found {
                self.pictures.frames.insert(name, id);
                frames.push((id, end));
            }
        }
        Found::Frames(frames)
    }
}
