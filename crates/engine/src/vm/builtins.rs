//! Built-in functions that need no game state. The names and argument counts
//! are the ones the original executable registers.
use super::{
    lexer::{escape, unescape},
    number::{to_float, to_int},
    parser::lower,
    run::{Variable, Want},
    tags::Tags,
    to_bytes, Level, Native, Objects, Value, Vm,
};
use std::rc::Rc;

mod math;
pub use math::random;
mod units;

const ANY: usize = usize::MAX;
const WORDS: &str = " \t\n";
const FIELDS: &str = "\t\n";
const RECORDS: &str = "\n";

/// One row per function: name, fewest and most arguments, code.
type Row<H> = (&'static str, usize, usize, Native<H>);

fn int(args: &[Rc<str>], i: usize) -> i32 {
    to_int(&args[i]) as i32
}
/// Negative positions never match, as with Torque's unsigned counters.
fn index(args: &[Rc<str>], i: usize) -> usize {
    usize::try_from(int(args, i)).unwrap_or(usize::MAX)
}
fn at(position: Option<usize>, text: &str) -> Value {
    // Positions count characters. Text outside ASCII takes several bytes.
    match position {
        Some(byte) => Value::from(text[..byte].chars().count() as i32),
        None => Value::from(-1),
    }
}
fn order(a: &str, b: &str) -> Value {
    Value::from(a.cmp(b) as i32)
}
fn print<H: Objects>(vm: &mut Vm<H>, level: Level, args: &[Rc<str>]) -> Value {
    vm.print(level, args.concat());
    Value::default()
}
/// The file name without folders.
fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap()
}

pub(super) fn register<H: Objects>(vm: &mut Vm<H>) {
    for table in [text(), script(), files(), math::table()] {
        for &(name, min, max, run) in table {
            vm.register("", name, min, max, run);
        }
    }
}

fn text<H: Objects>() -> &'static [Row<H>] {
    &[
        ("strlen", 1, 1, |_, a| {
            Value::from(a[0].chars().count() as i32)
        }),
        ("strcmp", 2, 2, |_, a| order(&a[0], &a[1])),
        ("stricmp", 2, 2, |_, a| {
            order(&a[0].to_ascii_lowercase(), &a[1].to_ascii_lowercase())
        }),
        ("strstr", 2, 2, |_, a| at(a[0].find(&*a[1]), &a[0])),
        ("strpos", 2, 3, |_, a| {
            let from = if a.len() > 2 { index(a, 2) } else { 0 };
            let Some((start, _)) = a[0].char_indices().nth(from) else {
                return Value::from(-1);
            };
            let found = a[0][start..].find(&*a[1]).map(|i| i + start);
            at(found, &a[0])
        }),
        ("strchr", 2, 2, |_, a| {
            let found = a[1].chars().next().and_then(|c| a[0].find(c));
            found.map_or("", |i| &a[0][i..]).into()
        }),
        ("strcspn", 2, 2, |_, a| {
            let end = a[0].find(|c| a[1].contains(c)).unwrap_or(a[0].len());
            at(Some(end), &a[0])
        }),
        ("strlwr", 1, 1, |_, a| a[0].to_ascii_lowercase().into()),
        ("strupr", 1, 1, |_, a| a[0].to_ascii_uppercase().into()),
        ("strreplace", 3, 3, |_, a| {
            if a[1].is_empty() {
                return a[0].clone().into();
            }
            a[0].replace(&*a[1], &a[2]).into()
        }),
        ("stripChars", 2, 2, |_, a| {
            a[0].replace(|c| a[1].contains(c), "").into()
        }),
        ("trim", 1, 1, |_, a| {
            a[0].trim_matches(|c: char| c.is_ascii_whitespace()).into()
        }),
        ("ltrim", 1, 1, |_, a| a[0].trim_ascii_start().into()),
        ("rtrim", 1, 1, |_, a| a[0].trim_ascii_end().into()),
        ("stripTrailingSpaces", 1, 1, |_, a| {
            a[0].trim_end_matches([' ', '_']).into()
        }),
        ("strToPlayerName", 1, 1, |_, a| player_name(&a[0]).into()),
        ("getSubStr", 3, 3, |vm, a| {
            let (start, len) = (int(a, 1), int(a, 2));
            if start < 0 || len < 0 {
                let text = format!(
                    "getSubStr(...): error, starting position and desired length must be >= 0: ({start}, {len})"
                );
                vm.print(Level::Error, text);
                return Value::default();
            }
            let chars = a[0].chars().skip(start as usize).take(len as usize);
            chars.collect::<String>().into()
        }),
        ("expandEscape", 1, 1, |_, a| escape(&a[0]).into()),
        ("collapseEscape", 1, 1, |_, a| {
            unescape(&a[0]).unwrap_or_else(|| a[0].to_string()).into()
        }),
        ("nextToken", 3, 3, |vm, a| {
            let delimiter = |c| a[2].contains(c);
            let text = a[0].trim_start_matches(delimiter);
            let (token, rest) = text.split_at(text.find(delimiter).unwrap_or(text.len()));
            if !a[0].is_empty() {
                let scope = if vm.frames.is_empty() { '$' } else { '%' };
                let name = format!("{scope}{}", a[1].to_ascii_lowercase());
                vm.set_variable(&name, Variable::Text(token.into()));
            }
            rest.trim_start_matches(delimiter).into()
        }),
        ("getWord", 2, 2, |_, a| {
            units::get(&a[0], index(a, 1), WORDS).into()
        }),
        ("getField", 2, 2, |_, a| {
            units::get(&a[0], index(a, 1), FIELDS).into()
        }),
        ("getRecord", 2, 2, |_, a| {
            units::get(&a[0], index(a, 1), RECORDS).into()
        }),
        ("getWords", 2, 3, |_, a| units::range(a, WORDS)),
        ("getFields", 2, 3, |_, a| units::range(a, FIELDS)),
        ("getRecords", 2, 3, |_, a| units::range(a, RECORDS)),
        ("getWordCount", 1, 1, |_, a| {
            units::count(&a[0], WORDS).into()
        }),
        ("getFieldCount", 1, 1, |_, a| {
            units::count(&a[0], FIELDS).into()
        }),
        ("getRecordCount", 1, 1, |_, a| {
            units::count(&a[0], RECORDS).into()
        }),
        ("setWord", 3, 3, |_, a| units::set(a, WORDS).into()),
        ("setField", 3, 3, |_, a| units::set(a, FIELDS).into()),
        ("setRecord", 3, 3, |_, a| units::set(a, RECORDS).into()),
        ("removeWord", 2, 2, |_, a| {
            units::remove(&a[0], index(a, 1), WORDS).into()
        }),
        ("removeField", 2, 2, |_, a| {
            units::remove(&a[0], index(a, 1), FIELDS).into()
        }),
        ("removeRecord", 2, 2, |_, a| {
            units::remove(&a[0], index(a, 1), RECORDS).into()
        }),
        ("firstWord", 1, 1, |_, a| units::get(&a[0], 0, WORDS).into()),
        ("restWords", 1, 1, |_, a| {
            let rest = a[0].split_once(|c| WORDS.contains(c));
            rest.map_or("", |(_, rest)| rest).into()
        }),
        ("detag", 1, 1, |_, a| Tags::after(&a[0]).into()),
        ("getTag", 1, 1, |_, a| Tags::number(&a[0]).into()),
        ("addTaggedString", 1, 1, |vm, a| vm.tags.add(&a[0]).into()),
        // Tags stay valid for the whole session, so there is nothing to free.
        ("removeTaggedString", 1, 1, |_, _| Value::default()),
        ("getTaggedString", 1, 1, |vm, a| vm.tags.get(&a[0]).into()),
        ("buildTaggedString", 1, 10, |vm, a| {
            vm.tags.build(&a[0], &a[1..]).into()
        }),
    ]
}

/// What the original allows in a name: no marks that scripts give a meaning,
/// no two spaces in a row and 16 letters at most.
fn player_name(text: &str) -> String {
    let blank = |c: char| c == ' ' || c == '_';
    let mut name = String::new();
    for c in text.trim_start_matches(blank).chars() {
        let double = blank(c) && name.ends_with(blank);
        if c >= ' ' && !",.'`%".contains(c) && !double {
            name.push(c);
        }
        if name.chars().count() == 16 {
            break;
        }
    }
    name
}

fn script<H: Objects>() -> &'static [Row<H>] {
    &[
        ("echo", 1, ANY, |vm, a| print(vm, Level::Info, a)),
        ("warn", 1, ANY, |vm, a| print(vm, Level::Warning, a)),
        ("error", 1, ANY, |vm, a| print(vm, Level::Error, a)),
        ("call", 1, ANY, |vm, a| {
            vm.call_named(None, &a[0].to_ascii_lowercase(), &a[1..])
        }),
        ("eval", 1, 1, |vm, a| vm.eval_text(&a[0]).into()),
        ("exec", 1, 3, |vm, a| {
            let no_calls = a.len() > 1 && truth(&a[1]);
            vm.exec(&a[0], no_calls).into()
        }),
        ("compile", 1, 1, |vm, a| {
            let source = vm.files.read(&a[0]).map(|b| super::from_bytes(&b));
            source
                .is_ok_and(|s| super::parser::parse(&s, vm.language).is_ok())
                .into()
        }),
        ("activatePackage", 1, 1, |vm, a| {
            vm.activate(&a[0]);
            Value::default()
        }),
        ("deactivatePackage", 1, 1, |vm, a| {
            vm.deactivate(&a[0]);
            Value::default()
        }),
        ("isPackage", 1, 1, |vm, a| {
            vm.packages.contains(&lower(&a[0])).into()
        }),
        ("isObject", 1, 1, |vm, a| {
            vm.host.find(&a[0]).is_some().into()
        }),
        ("nameToID", 1, 1, |vm, a| {
            vm.host.find(&a[0]).map_or(-1, |id| id as i32).into()
        }),
        ("deleteVariables", 1, 1, |vm, a| {
            let pattern = lower(&a[0]);
            vm.globals
                .retain(|name, _| !crate::vfs::matches(&pattern, name));
            Value::default()
        }),
        ("export", 1, 3, export),
    ]
}
fn truth(text: &str) -> bool {
    text.eq_ignore_ascii_case("true") || to_float(text) != 0.
}

/// Write matching globals as a script that sets them again.
fn export<H: Objects>(vm: &mut Vm<H>, args: &[Rc<str>]) -> Value {
    // The first game leaves out the sign.
    let pattern = format!("${}", lower(&args[0]).trim_start_matches('$'));
    let mut text = String::new();
    for (name, value) in &vm.globals {
        if crate::vfs::matches(&pattern, name) {
            let value = match value {
                Variable::Text(s) => format!("\"{}\"", escape(s)),
                number => number.read(Want::Text).into_text().to_string(),
            };
            text.push_str(&format!("{name} = {value};\r\n"));
        }
    }
    let Some(path) = args.get(1).filter(|path| !path.is_empty()) else {
        vm.print(Level::Info, text);
        return Value::default();
    };
    let mut bytes = Vec::new();
    if args.len() > 2 && truth(&args[2]) {
        match vm.files.read(path) {
            Ok(old) => bytes = old,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                vm.print(Level::Error, format!("Unable to read {path}: {e}"));
                return Value::default();
            }
        }
    }
    bytes.extend(to_bytes(&text));
    if let Err(e) = vm.files.write(path, &bytes) {
        vm.print(Level::Error, format!("Unable to write {path}: {e}"));
    }
    Value::default()
}

fn files<H: Objects>() -> &'static [Row<H>] {
    &[
        ("isFile", 1, 1, |vm, a| vm.files.is_file(&a[0]).into()),
        ("findFirstFile", 1, 1, |vm, a| {
            vm.files.find_first(&a[0]).unwrap_or_default().into()
        }),
        ("findNextFile", 1, 1, |vm, _| {
            vm.files.find_next().unwrap_or_default().into()
        }),
        ("getFileCount", 1, 1, |vm, a| {
            Value::from(vm.files.count(&a[0]) as i32)
        }),
        ("getFileCRC", 1, 1, |vm, a| match vm.files.read(&a[0]) {
            Ok(bytes) => Value::from(crate::archive::sum(&bytes) as i32),
            Err(_) => Value::from(-1),
        }),
        ("deleteFile", 1, 1, |vm, a| {
            vm.files.remove(&a[0]).is_ok().into()
        }),
        ("renameFile", 2, 2, |vm, a| {
            vm.files.rename(&a[0], &a[1]).is_ok().into()
        }),
        ("getFileModifyTime", 1, 1, |vm, a| {
            let changed = vm.files.changed(&a[0]);
            changed
                .and_then(|time| vm.platform.local_time(time))
                .unwrap_or_default()
                .into()
        }),
        ("isWriteableFileName", 1, 1, |vm, a| {
            vm.files.is_writable(&a[0]).into()
        }),
        ("fileExt", 1, 1, |_, a| {
            let name = file_name(&a[0]);
            name.rfind('.').map_or("", |i| &name[i..]).into()
        }),
        ("fileBase", 1, 1, |_, a| {
            let name = file_name(&a[0]);
            name[..name.rfind('.').unwrap_or(name.len())].into()
        }),
        ("filePath", 1, 1, |_, a| {
            a[0].rsplit_once('/').map_or("", |(path, _)| path).into()
        }),
        ("getModPaths", 0, 0, |vm, _| vm.files.mods().into()),
        ("setModPaths", 1, 1, |vm, a| {
            if let Err(e) = vm.files.set_mods(&a[0]) {
                vm.print(Level::Error, format!("setModPaths: {e}"));
            }
            Value::default()
        }),
    ]
}
