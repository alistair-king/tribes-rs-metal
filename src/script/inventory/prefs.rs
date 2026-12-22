//! Persist only the favourite strings exported by saveFavorite. Never execute
//! a user preference file or write back into the supplied archives.
use super::*;
use std::{fs, path::PathBuf};
impl Screen {
    pub fn preferences(&mut self, path: PathBuf) -> Result<(), String> {
        // The paired protocol currently transmits only stock favourite indices.
        if self.paired {
            return Ok(());
        }
        let content = match fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e.to_string()),
        };
        let mut fields = self.dialog.fields.clone();
        for row in content.lines() {
            let mut cells = row.splitn(3, '\t');
            let slot = cells
                .next()
                .and_then(|s| s.parse::<usize>().ok())
                .filter(|i| *i < self.dialog.shop.favourites().len())
                .ok_or("invalid favourite slot")?;
            let title = cells
                .next()
                .filter(|v| !v.is_empty() && v.len() <= 64)
                .ok_or("invalid favourite title")?;
            let line = cells
                .next()
                .filter(|v| v.len() <= 2048)
                .ok_or("invalid favourite data")?;
            self.dialog
                .shop
                .validate_line(slot + 1, line, None, self.dialog.team)?;
            fields.global(&format!("$pref::FavNames[{slot}]"), Text(title.into()));
            fields.global(&format!("$pref::Favorite[{slot}]"), Text(line.into()));
        }
        if !content.is_empty() {
            self.dialog.fields = fields;
            self.dialog.fields.global("$pref::FavCurrentList", Num(-1.));
            self.dialog.select(self.index())?;
            self.redraw()?;
        }
        self.prefs = Some(path);
        Ok(())
    }
    pub(super) fn export(&self) -> Result<(), String> {
        let Some(path) = &self.prefs else {
            return Ok(());
        };
        let mut output = String::new();
        for slot in 0..self.dialog.shop.favourites().len() {
            let read = |key: &str| {
                self.dialog
                    .fields
                    .global_value(&format!("$pref::{key}[{slot}]"))
                    .ok_or("missing favourite")?
                    .text()
            };
            let title = read("FavNames")?;
            let line = read("Favorite")?;
            output.push_str(&format!("{slot}\t{title}\t{line}\n"));
        }
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::create_dir_all(path.parent().ok_or("missing preferences directory")?)
            .and_then(|()| fs::write(&temp, output))
            .and_then(|()| fs::rename(temp, path))
            .map_err(|e| e.to_string())
    }
}
