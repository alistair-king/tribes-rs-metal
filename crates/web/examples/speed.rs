//! Time a game on a Mac: `speed RENDERER WIDTHxHEIGHT PICTURES GAME USER FILE`
//! for a recording, or with `MISSION BOTS` in place of the file. The renderer is
//! `metal` or `wgpu`. Each line has the milliseconds of one picture: the game,
//! handing it over, and the graphics chip.
#[cfg(target_os = "macos")]
fn main() -> std::io::Result<()> {
    use std::{env, io, path::Path};
    use tribes_web::speed::{fight, watch, SECONDS};

    let args: Vec<_> = env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    let [renderer, size, pictures, game, user, what @ ..] = &args[..] else {
        return Err(io::Error::other("needs more arguments"));
    };
    let number = |text: &str| text.parse::<u32>().map_err(io::Error::other);
    let (width, height) = size.split_once('x').unwrap_or_default();
    let size = [number(width)?, number(height)?];
    let count = number(pictures)? as usize;
    let (game, user) = (Path::new(game), Path::new(user));
    let mut play = match what {
        [file] => watch(game, user, Path::new(file))?,
        [mission, bots] => fight(game, user, mission, bots)?,
        _ => return Err(io::Error::other("needs FILE or MISSION BOTS")),
    };
    let times: Vec<[f64; 3]> = if *renderer == "wgpu" {
        tribes_gpu::Still::new()?.time(&mut play, SECONDS, size, count)?
    } else {
        let times = tribes_mac::time(&mut play, SECONDS, size, count);
        // Nobody hears the sound here, and a page plays it elsewhere.
        times.iter().map(|t| [t[0], t[1] + t[2], t[3]]).collect()
    };
    for [game, hand, card] in times {
        println!("{game:.3} {hand:.3} {card:.3}");
    }
    Ok(())
}
#[cfg(not(target_os = "macos"))]
fn main() {}
