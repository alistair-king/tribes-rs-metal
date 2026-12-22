//! Persist the last setClientFav order separately from named favourites. Never execute
//! a user preference file or write back into the supplied archives.
use super::*;
use std::{fs, path::PathBuf};
impl Screen {
    /// Returns true when a local order was loaded for the next station.
    pub fn preferences(&mut self, path: PathBuf, team: u8) -> Result<bool, String> {
        // The paired protocol currently transmits only stock favourite indices.
        if self.paired {
            return Ok(false);
        }
        let content = match fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e.to_string()),
        };
        let mut fields = self.dialog.fields.clone();
        let mut current = None;
        for row in content.lines() {
            let (selected, row) = match row.strip_prefix("current\t") {
                Some(order) => (true, order),
                None => (false, row),
            };
            let (number, rest) = row.split_once('\t').ok_or("invalid favourite record")?;
            let slot = number
                .parse::<usize>()
                .ok()
                .filter(|i| *i < self.dialog.shop.favourites().len())
                .ok_or("invalid favourite slot")?;
            if selected {
                let line = rest;
                if line.is_empty() || line.len() > 2048 || current.replace((slot, line)).is_some() {
                    return Err("invalid current favourite".into());
                }
                self.dialog.shop.validate_line(slot + 1, line, None, team)?;
                continue;
            }
            let mut cells = rest.splitn(2, '\t');
            let title = cells
                .next()
                .filter(|v| !v.is_empty() && v.len() <= 64)
                .ok_or("invalid favourite title")?;
            let line = cells
                .next()
                .filter(|v| v.len() <= 2048)
                .ok_or("invalid favourite data")?;
            self.dialog.shop.validate_line(slot + 1, line, None, team)?;
            fields.global(&format!("$pref::FavNames[{slot}]"), Text(title.into()));
            fields.global(&format!("$pref::Favorite[{slot}]"), Text(line.into()));
        }
        if !content.is_empty() {
            self.dialog.team = team;
            self.dialog.fields = fields;
            self.dialog.fields.global("$pref::FavCurrentList", Num(-1.));
            if let Some((slot, line)) = current {
                // Let loadFavorite set up the page and controls with the last
                // order, then leave the named preset intact for reselection.
                let key = format!("$pref::Favorite[{slot}]");
                let preset = self
                    .dialog
                    .fields
                    .global_value(&key)
                    .ok_or("missing favourite")?
                    .clone();
                self.dialog.fields.global(&key, Text(line.into()));
                let result = self.dialog.select(slot + 1);
                self.dialog.fields.global(&key, preset);
                result?;
            } else {
                self.dialog.select(self.index())?;
            }
            self.redraw()?;
        }
        self.prefs = Some(path);
        Ok(!content.is_empty())
    }
    pub(super) fn export(&self) -> Result<(), String> {
        let Some(path) = &self.prefs else {
            return Ok(());
        };
        let mut output = format!("current\t{}\t{}\n", self.index() - 1, self.dialog.order);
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
