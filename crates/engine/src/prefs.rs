//! The player's settings before any script runs. The engine writes them later,
//! as single-byte text with names in lower case.
use super::{
    disk,
    vm::{from_bytes, to_bytes},
};
use std::{io, path::Path};

const ACCEPTED: &str = "$pref::acceptedeula=";
const PLAYER: &str = "$pref::player0=";

/// No file yet is the same as an empty one. Any other failure is not, or the
/// settings would be lost with the next save.
pub fn read(file: &Path) -> io::Result<String> {
    match disk::read(file) {
        Ok(bytes) => Ok(from_bytes(&bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e),
    }
}
/// The value of a setting, without quotes. The last line counts.
pub(crate) fn value(prefs: &str, name: &str) -> Option<String> {
    let lines = prefs.lines().map(|line| {
        let line = line.replace(['"', ' ', ';'], "");
        line.to_ascii_lowercase()
    });
    let mut values = lines.filter_map(|line| Some(line.strip_prefix(name)?.to_string()));
    values.next_back()
}
pub fn has_accepted(prefs: &str) -> bool {
    value(prefs, ACCEPTED).is_some_and(|value| value == "1" || value == "true")
}
/// Note that the player accepted the licence, and give a new one a name.
pub fn accept(file: &Path, mut prefs: String) -> io::Result<()> {
    prefs.push_str("\n$pref::AcceptedEULA = \"1\";\n$pref::SkipIntro = \"1\";\n");
    if value(&prefs, PLAYER).is_none() {
        prefs.push_str("$pref::Player0 = \"Player\\tHuman Male\\tbeagle\\tMale1\\t1\";\n");
    }
    disk::make_folder(file.parent().expect("a folder"))?;
    disk::save(file, &to_bytes(&prefs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepting_the_licence_keeps_other_settings() {
        let folder = std::env::temp_dir().join(format!("tribes-prefs-{}", std::process::id()));
        let file = folder.join("base/prefs/clientPrefs.cs");
        assert_eq!(read(&file).unwrap(), "");
        accept(&file, String::new()).unwrap();
        let new = read(&file).unwrap();
        assert!(has_accepted(&new) && new.contains("$pref::Player0"));

        // As the engine writes it. 0xe9 alone is not valid UTF-8.
        let old = b"$pref::acceptedeula = 0;\r\n$pref::player0 = \"Andr\xe9\\tHuman Male\";\r\n";
        std::fs::write(&file, old).unwrap();
        let prefs = read(&file).unwrap();
        assert!(!has_accepted(&prefs));
        accept(&file, prefs).unwrap();
        let bytes = std::fs::read(&file).unwrap();
        assert!(bytes.starts_with(old));
        let prefs = read(&file).unwrap();
        assert!(has_accepted(&prefs) && !prefs.contains("$pref::Player0"));
        // Nothing else stays behind.
        let folder_of_file = std::fs::read_dir(file.parent().unwrap()).unwrap();
        assert_eq!(folder_of_file.count(), 1);
        // A folder is not a missing file.
        assert!(read(&folder).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
