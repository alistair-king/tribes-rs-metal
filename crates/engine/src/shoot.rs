//! Pictures for tests, by both renderers, and in `target` for a person.
use crate::draw::{Feed, Picture};
use std::{
    path::Path,
    sync::{LazyLock, Mutex, PoisonError},
};
use tribes_gpu::Still;

pub const SIZE: [u32; 2] = [960, 600];
/// How far two renderers may differ in a colour. Each see-through layer over
/// another rounds once more.
const ROUNDING: u8 = 4;

/// Draw a feed that has everything new, which stays in it.
pub fn shoot(feed: &mut Feed, name: &str) -> Picture {
    let new = feed.take_new();
    feed.put_back(new.clone());
    let picture = tribes_mac::picture(feed, SIZE[0], SIZE[1]).unwrap();
    save(&picture, "pictures", name);
    // The browser's renderer has to draw the same, and nothing see-through, or
    // the page shows. Tests take turns with it.
    static GPU: LazyLock<Mutex<Still>> = LazyLock::new(|| Mutex::new(Still::new().unwrap()));
    let gpu = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let other = gpu.picture(feed, new.clone(), SIZE).unwrap();
    drop(gpu);
    feed.put_back(new);
    save(&other, "pictures-gpu", name);
    let pairs = picture.pixels.iter().zip(&other.pixels);
    let worst = pairs.map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    assert!(worst <= ROUNDING, "{name}: {worst} of 255 off");
    picture
}
fn save(picture: &Picture, folder: &str, name: &str) {
    let folder = Path::new(crate::ROOT).join("target").join(folder);
    std::fs::create_dir_all(&folder).unwrap();
    let mut file = format!("P6 {} {} 255\n", picture.width, picture.height).into_bytes();
    let pixels = picture.pixels.as_chunks::<4>().0;
    file.extend(pixels.iter().flat_map(|[r, g, b, _]| [*r, *g, *b]));
    std::fs::write(folder.join(format!("{name}.ppm")), file).unwrap();
}
