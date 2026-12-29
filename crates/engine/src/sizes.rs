//! The sizes that a player can choose for the window.
use crate::draw::{Platform, Screen};

/// Offered if there is no screen.
const PLAIN: [[i32; 2]; 3] = [[1280, 800], [1920, 1200], [2560, 1600]];
/// The interface needs this much room.
pub const LEAST: [i32; 2] = [640, 480];
/// How far the shape of a size may be from that of the screen.
const SKEW: f32 = 0.03;

/// The sizes of a screen that have its shape, one for each width.
fn offered(screen: &Screen) -> Vec<[i32; 2]> {
    let shape = |[w, h]: [i32; 2]| w as f32 / h.max(1) as f32;
    let skew = |size| (shape(size) / shape(screen.open) - 1.).abs();
    let mut sizes = screen.sizes.clone();
    sizes.retain(|size| {
        let fits = (0..2).all(|i| (LEAST[i]..=screen.whole[i]).contains(&size[i]));
        fits && skew(*size) < SKEW
    });
    sizes.sort_by(|a, b| a[0].cmp(&b[0]).then(skew(*a).total_cmp(&skew(*b))));
    sizes.dedup_by_key(|size| size[0]);
    if sizes.is_empty() {
        sizes.push(screen.open);
    }
    sizes
}
pub fn of(platform: &dyn Platform) -> Vec<[i32; 2]> {
    let screen = platform.screen();
    screen.map_or(PLAIN.into(), |screen| offered(&screen))
}
/// The size that was wished for. If this screen doesn't have it, all of the
/// screen, or a good part of it for a window.
pub fn fitting(sizes: &[[i32; 2]], wish: [i32; 2], full: bool) -> [i32; 2] {
    let most = sizes[sizes.len() - 1];
    let near = |size: &&[i32; 2]| (size[0] - most[0] * 5 / 8).abs();
    match full {
        _ if sizes.contains(&wish) => wish,
        true => most,
        false => *sizes.iter().min_by_key(near).unwrap_or(&most),
    }
}

#[test]
fn sizes_have_the_shape_of_the_screen() {
    // Like a MacBook Pro, with a camera at the top.
    let mac = Screen {
        whole: [4112, 2658],
        open: [4112, 2582],
        sizes: vec![
            [3456, 2234],
            [3456, 2160],
            [1728, 1117],
            [1728, 1080],
            [1280, 800],
            [1280, 800],
            [1024, 768],
            [480, 300],
            [5120, 3200],
            [4112, 2570],
        ],
    };
    let expected = [[1280, 800], [1728, 1080], [3456, 2160], [4112, 2570]];
    assert_eq!(offered(&mac), expected);
    let odd = Screen {
        whole: [1000, 3000],
        open: [1000, 3000],
        sizes: vec![[1280, 720]],
    };
    assert_eq!(offered(&odd), [[1000, 3000]]);
}
