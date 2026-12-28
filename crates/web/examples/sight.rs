//! Look at a mission with Metal: `sight GAME USER MISSION OUT SIZE...`, where a
//! size is for example 960x600. Each picture goes to OUT0 and so on, four bytes
//! for each pixel.
#[cfg(target_os = "macos")]
fn main() -> std::io::Result<()> {
    use std::{env, fs, io, path::Path};
    use tribes_web::sight::Sight;

    let args: Vec<_> = env::args().skip(1).collect();
    let [game, user, mission, out, sizes @ ..] = &args[..] else {
        return Err(io::Error::other("needs GAME USER MISSION OUT SIZE..."));
    };
    let mut sight = Sight::new(Path::new(game), Path::new(user), mission)?;
    for (i, size) in sizes.iter().enumerate() {
        let size = size.split_once('x');
        let size = size.and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?]));
        let size: [u32; 2] = size.ok_or(io::Error::other("a size is WIDTHxHEIGHT"))?;
        // Time only passes before the first one.
        sight.reload();
        let feed = sight.feed(size, if i == 0 { 1. } else { 0. });
        let picture = tribes_mac::picture(feed, size[0], size[1])?;
        fs::write(format!("{out}{i}"), picture.pixels)?;
    }
    Ok(())
}
#[cfg(not(target_os = "macos"))]
fn main() {}
