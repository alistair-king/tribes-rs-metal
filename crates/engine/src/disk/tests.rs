//! Both kinds of disk have to answer alike.
use super::{memory, native, Found, Kind};
use std::path::PathBuf;

fn folder(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("tribes-disk-{name}-{}", std::process::id()))
}
macro_rules! same_rules {
    ($name:ident, $disk:ident) => {
        #[test]
        fn $name() {
            let root = folder(stringify!($name));
            let [a, b] = ["a/deep/one.txt", "a/deep/two.txt"].map(|name| root.join(name));
            assert!($disk::save(&a, b"x").is_err(), "no folder yet");
            assert!($disk::list(&root).is_err() && $disk::read(&a).is_err());
            $disk::make_folder(a.parent().unwrap()).unwrap();
            $disk::make_folder(a.parent().unwrap()).unwrap();
            assert!($disk::is_folder(&root.join("a")) && !$disk::exists(&a));
            $disk::save(&a, b"first").unwrap();
            $disk::save(&a, b"hello").unwrap();
            assert!($disk::exists(&a) && !$disk::is_folder(&a) && !$disk::is_link(&a));
            assert!($disk::changed(&a).unwrap().elapsed().unwrap().as_secs() < 60);
            assert!($disk::changed(&b).is_none());
            let file = $disk::File::open(&a).unwrap();
            assert_eq!(file.size().unwrap(), 5);
            assert_eq!(file.read_at(1, 3).unwrap(), b"ell");
            assert_eq!(file.read_at(5, 0).unwrap(), b"");
            assert!(file.read_at(3, 3).is_err());
            $disk::append_private(&b, b"1").unwrap();
            $disk::append_private(&b, b"2").unwrap();
            assert_eq!($disk::read(&b).unwrap(), b"12");
            // An open file is still what it was.
            $disk::save(&a, b"new").unwrap();
            assert_eq!(file.read_at(0, 5).unwrap(), b"hello");
            let deep = $disk::list(&root.join("a/deep")).unwrap();
            assert_eq!(deep.len(), 2, "{deep:?}");
            let name = "deep".to_string();
            let expected = Found {
                name,
                kind: Kind::Folder,
            };
            assert_eq!($disk::list(&root.join("a")).unwrap(), [expected]);
            $disk::rename(&a, &b).unwrap();
            assert_eq!($disk::read(&b).unwrap(), b"new");
            assert!(!$disk::exists(&a) && $disk::remove(&a).is_err());
            $disk::remove(&b).unwrap();
            assert!($disk::list(&root.join("a/deep")).unwrap().is_empty());
            let _ = std::fs::remove_dir_all(&root);
        }
    };
}
same_rules!(real_files, native);
same_rules!(files_in_memory, memory);

#[test]
fn a_file_with_a_key_is_only_for_the_player() {
    use std::os::unix::fs::PermissionsExt;
    let file = folder("key");
    native::append_private(&file, b"key").unwrap();
    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    std::fs::remove_file(&file).unwrap();
    assert_eq!(mode & 0o777, 0o600);
}
#[test]
fn the_page_learns_what_changed() {
    let root = folder("page");
    let own = || {
        let changes = memory::changes().into_iter();
        let own = changes.filter(|(path, _)| path.starts_with(&root));
        own.map(|(path, file)| (path, file.map(|file| file.size().unwrap())))
            .collect::<Vec<_>>()
    };
    let [old, new] = ["base/old", "base/new"].map(|name| root.join(name));
    memory::add(&old, b"old".to_vec(), std::time::SystemTime::UNIX_EPOCH);
    assert_eq!(own(), []);
    memory::save(&new, b"new!").unwrap();
    memory::remove(&old).unwrap();
    assert_eq!(own(), [(new, Some(4)), (old, None)]);
    assert_eq!(own(), []);
}
#[test]
fn the_case_of_letters_does_not_matter() {
    let root = folder("Case");
    let [old, new] = ["Base/prefs/Old.cs", "base/Prefs/old.cs"].map(|name| root.join(name));
    memory::make_folder(old.parent().unwrap()).unwrap();
    memory::save(&old, b"old").unwrap();
    memory::make_folder(new.parent().unwrap()).unwrap();
    memory::save(&new, b"new").unwrap();
    assert_eq!(memory::read(&old).unwrap(), b"new");
    let names = |folder: &str| {
        let found = memory::list(&root.join(folder)).unwrap().into_iter();
        found.map(|found| found.name).collect::<Vec<_>>()
    };
    assert_eq!(names(""), ["Base"]);
    assert_eq!(names("BASE/PREFS"), ["Old.cs"]);
    // Another spelling is all that changes here.
    memory::rename(&old, &old.with_file_name("OLD.cs")).unwrap();
    assert_eq!(names("base/prefs"), ["OLD.cs"]);
    assert_eq!(memory::read(&old).unwrap(), b"new");
    // The rename can't work, so nothing changes.
    assert!(memory::rename(&old, &root.join("none/old.cs")).is_err());
    assert_eq!(memory::read(&old).unwrap(), b"new");
}
