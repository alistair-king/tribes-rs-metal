//! Tell a match on this computer: `probe GAME USER MISSION BOTS`. The first line
//! has the milliseconds for loading and for all ticks.
use std::{env, io, path::Path, time::Instant};
use tribes_web::probe::Probe;

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let [game, user, mission, bots] = &args[..] else {
        return Err(io::Error::other("needs GAME USER MISSION BOTS"));
    };
    let start = Instant::now();
    let mut probe = Probe::start(Path::new(game), Path::new(user), mission, bots)?;
    let loaded = start.elapsed().as_millis();
    let start = Instant::now();
    let lines: Vec<_> = std::iter::from_fn(|| probe.step()).collect();
    println!("{loaded} {}", start.elapsed().as_millis());
    println!("{}", lines.join("\n"));
    eprintln!("{}", probe.console());
    Ok(())
}
