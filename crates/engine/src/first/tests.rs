//! What needs the game itself.
use super::*;
use crate::{
    disk::File,
    vfs::{self, Vfs},
};
use palette::{Kind, Palettes};
use std::{collections::BTreeMap, path::PathBuf};

pub(crate) fn installed() -> PathBuf {
    let root = std::path::Path::new(crate::ROOT);
    unpack::game_data(&root.join(ARCHIVE), &root.join("cache")).unwrap()
}
/// All volumes of the game with their files.
pub(crate) fn volumes() -> BTreeMap<String, BTreeMap<String, Vec<u8>>> {
    let game = Vfs::open(&installed(), &std::env::temp_dir().join("no-such-player"));
    let mut game = game.unwrap();
    let mut volumes = BTreeMap::new();
    for pattern in ["*.vol", "*.ted"] {
        let mut next = game.find_first(pattern);
        while let Some(name) = next {
            next = game.find_next();
            let file = File::open(&installed().join(vfs::BASE).join(&name)).unwrap();
            let entries = volume::directory(&file).unwrap();
            let read = |entry: volume::Entry| {
                let bytes = file.read_at(entry.at, entry.size).unwrap();
                (entry.name.to_ascii_lowercase(), bytes)
            };
            volumes.insert(
                name.to_ascii_lowercase(),
                entries.into_iter().map(read).collect(),
            );
        }
    }
    volumes
}

#[test]
#[ignore = "requires the first game"]
fn all_volumes_and_pictures_can_be_read() {
    let volumes = volumes();
    assert_eq!(volumes.len(), 135);
    let mut palettes: Vec<_> = volumes.values().flatten().collect();
    palettes.retain(|(name, _)| name.ends_with(".ppl"));
    assert_eq!(palettes.len(), 13);
    let palettes: Vec<_> = palettes
        .iter()
        .map(|(_, bytes)| Palettes::read(bytes).unwrap())
        .collect();
    let mut kinds = BTreeMap::new();
    for (volume, files) in &volumes {
        for (name, bytes) in files.iter().filter(|(name, _)| name.ends_with(".bmp")) {
            // Each world has pictures for its own palettes only.
            let found = palettes
                .iter()
                .find_map(|p| palette::picture(bytes, p).ok());
            let kind = match found {
                Some((picture, kind)) => {
                    let size = picture.width * picture.height * 4;
                    assert_eq!(picture.pixels.len(), size as usize, "{name}");
                    format!("{kind:?}")
                }
                None => {
                    assert!(
                        name.ends_with(".bmp") && bytes.starts_with(b"PBMP"),
                        "{volume} {name}"
                    );
                    "no palette".into()
                }
            };
            *kinds.entry(kind).or_insert(0) += 1;
        }
    }
    println!("{kinds:?}");
    assert!(kinds[&format!("{:?}", Kind::Solid)] > 2500);
}

#[test]
#[ignore = "requires the first game"]
fn all_ground_can_be_read() {
    let volumes = volumes();
    let grounds = volumes.iter().filter(|(name, _)| name.ends_with(".ted"));
    let mut count = 0;
    std::thread::scope(|scope| {
        for (volume, files) in grounds {
            count += 1;
            scope.spawn(move || {
                let end = |end: &str| {
                    files
                        .iter()
                        .find(|(name, _)| name.ends_with(end))
                        .unwrap()
                        .1
                };
                let ground = ground::read(end(".dtf"), end(".dtb"));
                let ground = ground.unwrap_or_else(|e| panic!("{volume}: {e}"));
                assert_eq!(ground.square, 8.);
                assert_eq!(ground.light.len(), ground::CORNERS * ground::CORNERS);
                // The block knows its own lowest and highest place.
                let block = end(".dtb");
                let limit = |at: usize| f32::from_le_bytes(block[at..at + 4].try_into().unwrap());
                let low = ground.heights.iter().copied().fold(f32::MAX, f32::min);
                let high = ground.heights.iter().copied().fold(f32::MIN, f32::max);
                assert_eq!([low, high], [limit(36), limit(40)], "{volume}");
            });
        }
    });
    assert_eq!(count, 45);
}
