//! What a page can show of the player's own copy before the game runs.
use crate::{draw::Picture, invalid, picture, prefs, sim::gui::art::Font, vfs::Vfs};
use std::{io, path::Path};

/// The same order as in `console_start.cs`, which takes the last one for any
/// other number. The game moves on by one whenever it ends.
const BACKGROUNDS: [&str; 6] = [
    "Hammers",
    "BloodEagle",
    "DiamondSword",
    "Starwolf",
    "Harbingers",
    "Bioderm",
];
const TITLE_FONT: &str = "fonts/Sui Generis_22.gft";

pub struct Welcome {
    /// The picture with which the game is about to open. Its file also has a
    /// wrong gamma, which the game ignores and a browser would not.
    pub background: Picture,
    /// Black letters on nothing, as on the windows of the game.
    pub title: Picture,
}
impl Welcome {
    pub fn read(game: &Path, user: &Path, title: &str) -> io::Result<Self> {
        let files = Vfs::open(game, user)?;
        let settings = prefs::read(&user.join("base/prefs/clientPrefs.cs"))?;
        let number = prefs::value(&settings, "$pref::shell::lastbackground=");
        let number = number.map_or(0, |n| n.parse().unwrap_or(usize::MAX));
        let name = BACKGROUNDS[number.min(BACKGROUNDS.len() - 1)];
        let font = Font::read(&files.read(TITLE_FONT)?, 0);
        let font = font.ok_or_else(|| invalid("not a usable font"))?;
        Ok(Self {
            background: picture::read(&files.read(&format!("textures/gui/bg_{name}.png"))?)?,
            title: font.picture(title),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{disk, install};

    #[test]
    #[ignore = "requires the local installer"]
    fn the_page_shows_what_the_game_opens_with() {
        let root = Path::new(crate::ROOT);
        let game = install::game_data(&root.join(crate::INSTALLER), &root.join("cache")).unwrap();
        let user = std::env::temp_dir().join(format!("tribes-welcome-{}", std::process::id()));
        let show = |settings: &str| {
            disk::make_folder(&user.join("base/prefs")).unwrap();
            let file = user.join("base/prefs/clientPrefs.cs");
            disk::save(&file, settings.as_bytes()).unwrap();
            Welcome::read(&game, &user, "TRIBES 2").unwrap()
        };
        let files = Vfs::open(&game, &user).unwrap();
        for (settings, name) in [
            ("", "Hammers"),
            ("$pref::Shell::lastBackground = \"3\";", "Starwolf"),
            ("$pref::shell::lastbackground = 5;", "Bioderm"),
            ("$pref::shell::lastbackground = 99;", "Bioderm"),
        ] {
            let expected = files.read(&format!("textures/gui/bg_{name}.png")).unwrap();
            let expected = picture::read(&expected).unwrap().pixels;
            assert!(show(settings).background.pixels == expected, "{settings}");
        }
        let title = show("").title;
        // Letters, and room between them.
        let covered = title.pixels.iter().skip(3).step_by(4);
        let covered = covered.filter(|alpha| **alpha > 0).count();
        let all = (title.width * title.height) as usize;
        assert!(
            (all / 5..all * 4 / 5).contains(&covered),
            "{covered} of {all}"
        );
        std::fs::remove_dir_all(user).unwrap();
    }
}
