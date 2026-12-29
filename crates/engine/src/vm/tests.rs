use super::*;
use crate::install;
use std::path::{Path, PathBuf};

/// The smallest object store that can exercise the machine.
#[derive(Default)]
struct World {
    objects: BTreeMap<u32, Object>,
    next: u32,
}
#[derive(Default, Clone)]
struct Object {
    name: Rc<str>,
    class: Rc<str>,
    group: Option<u32>,
    fields: BTreeMap<String, Rc<str>>,
}
impl Objects for World {
    fn find(&self, text: &str) -> Option<u32> {
        if text.starts_with(|c: char| c.is_ascii_digit()) {
            return Some(number::to_int(text)).filter(|id| self.objects.contains_key(id));
        }
        let named = |o: &Object| !text.is_empty() && o.name.eq_ignore_ascii_case(text);
        self.objects
            .iter()
            .find(|(_, o)| named(o))
            .map(|(id, _)| *id)
    }
    fn namespace(&self, id: u32) -> Rc<str> {
        let object = &self.objects[&id];
        if object.name.is_empty() {
            object.class.clone()
        } else {
            object.name.clone()
        }
    }
    fn field(vm: &mut Vm<Self>, id: u32, name: &str, index: &str) -> Rc<str> {
        let object = &vm.host.objects[&id];
        match name {
            "group" => object.group.map_or("".into(), |id| id.to_string().into()),
            _ => object
                .fields
                .get(&format!("{name}{index}"))
                .cloned()
                .unwrap_or_default(),
        }
    }
    fn set_field(vm: &mut Vm<Self>, id: u32, name: &str, index: &str, value: &str) {
        let object = vm.host.objects.get_mut(&id).unwrap();
        object.fields.insert(format!("{name}{index}"), value.into());
    }
    fn create(vm: &mut Vm<Self>, request: &Creation) -> Option<u32> {
        if request.class == "Missing" {
            vm.print(Level::Error, "Unable to instantiate Missing".into());
            return None;
        }
        // Declaring a datablock again changes the one that exists.
        if let Some(id) = vm.host.find(request.name).filter(|_| request.datablock) {
            return Some(id);
        }
        let parent = request.parent.and_then(|p| vm.host.find(p));
        let mut object = parent.map_or_else(Object::default, |id| vm.host.objects[&id].clone());
        object.name = request.name.into();
        object.class = request.class.into();
        vm.host.next += 1;
        let id = vm.host.next + 1000;
        vm.host.objects.insert(id, object);
        if !request.name.is_empty() {
            vm.link(request.name, request.class);
        }
        Some(id)
    }
    fn add(vm: &mut Vm<Self>, id: u32, group: Option<u32>) -> bool {
        vm.host.objects.get_mut(&id).unwrap().group = group;
        if vm.has_method(id, "onAdd") {
            vm.call_method(id, "onAdd", &[]);
        }
        true
    }
}

struct Folder(PathBuf);
impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}
fn machine(name: &str) -> (Vm<World>, Folder) {
    let dir = std::env::temp_dir().join(format!("tribes-vm-{name}-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("game/base/scripts")).unwrap();
    let files = Vfs::open(&dir.join("game"), &dir.join("user")).unwrap();
    (Vm::new(World::default(), files), Folder(dir))
}
/// Evaluate each expression inside a function and compare its text.
fn check(vm: &mut Vm<World>, table: &[(&str, &str)]) {
    for (code, expected) in table {
        let result = vm.eval_text(&format!("function test() {{ {code} }} return test();"));
        assert_eq!(&*result, *expected, "{code}\n{:?}", vm.console.back());
    }
}
fn warnings(vm: &Vm<World>) -> Vec<&str> {
    let lines = vm.console.iter().filter(|(level, _)| *level != Level::Info);
    lines.map(|(_, text)| &**text).collect()
}

#[test]
fn numbers_print_like_the_original() {
    for (n, expected) in [
        (0., "0"),
        (0.1, "0.1"),
        (100000., "100000"),
        (999999.5, "1e+06"),
        (1234567.5, "1.23457e+06"),
        (0.0001, "0.0001"),
        (0.00001234, "1.234e-05"),
        (-2.5, "-2.5"),
        (1. / 3., "0.333333"),
        (1e100, "1e+100"),
        (f64::INFINITY, "inf"),
    ] {
        assert_eq!(number::format_g(n), expected);
    }
    for (text, float, int) in [
        ("12abc", 12., 12),
        (" -3.75 rest", -3.75, -3),
        ("1e3x", 1000., 1),
        ("1e", 1., 1),
        (".5", 0.5, 0),
        ("abc", 0., 0),
        ("", 0., 0),
        ("0x10", 0., 0),
        ("true", 0., 0),
    ] {
        assert_eq!(number::to_float(text), float, "{text}");
        assert_eq!(number::to_int(text) as i32, int, "{text}");
    }
}

#[test]
fn expressions_convert_like_the_original() {
    let (mut vm, _dir) = machine("expressions");
    check(
        &mut vm,
        &[
            // Precedence. Joining binds tighter than comparison, not addition.
            ("return 1 + 2 * 3;", "7"),
            ("return 1 @ 2 + 3;", "15"),
            ("return 10 - 4 - 3;", "3"),
            ("return -2 * 3;", "-6"),
            ("return \"a\" @ \"b\" $= \"AB\";", "1"),
            ("return 1 + 1 == 2 && 3 > 2;", "1"),
            ("return !1 + 1;", "1"),
            ("return 1 ? 2 : 0 ? 3 : 4;", "3"),
            ("return 1 << 4 | 1;", "17"),
            ("%a = 5; return %a++ + 1;", "7"),
            ("%a = %b = 4; return %a @ %b;", "44"),
            // Six digits as text, more as a number.
            ("return 1000000;", "1000000"),
            ("return 1000000 + 0;", "1e+06"),
            ("%a = 1234567; return %a;", "1234567"),
            ("%a = 1234567; %a++; return %a;", "1.23457e+06"),
            ("%a = 0.1; return %a == 0.1;", "0"),
            ("%a = 0.5; return %a == 0.5;", "1"),
            // Integers are unsigned inside and signed as text.
            ("return ~0;", "-1"),
            ("return ~0 + 0;", "4.29497e+09"),
            ("return -7 % 5;", "4"),
            ("return 7 % 0;", "0"),
            ("return 7.9 % 4;", "3"),
            ("return 0xff & 15;", "15"),
            // Conditions are numeric, so ordinary text is false.
            ("if (\"yes\") return 1; return 0;", "0"),
            ("if (\"true\") return 1; return 0;", "1"),
            ("%a = \"true\"; if (%a) return 1; return 0;", "0"),
            ("if (0.5) return 1; return 0;", "1"),
            ("return 0.5 && 1;", "0"),
            ("return 5 && 3;", "3"),
            ("return 5 || 3;", "5"),
            ("return !\"text\";", "1"),
            ("return \"3 4 5\" + 1;", "4"),
            ("return \"10\" == 10.0;", "1"),
            ("return \"abc\" == \"xyz\";", "1"),
            ("return %unset @ \"|\" @ (%unset + 0);", "|0"),
            ("return 1 / 0;", "inf"),
            // Text operators, arrays and bare words.
            ("return a SPC b TAB c NL d;", "a b\tc\nd"),
            ("%a[1, 2] = x; return %a[1, 2] @ %a1_2;", "xx"),
            ("%a[\"Key\"] = 1; return %a[key];", "1"),
            ("$g::a = 1; return $G::A;", "1"),
            ("return \"\\x41\\t\\c2\\\"\";", "A\t\x03\""),
            ("return true + true;", "2"),
        ],
    );
}

#[test]
fn statements_run_like_the_original() {
    let (mut vm, _dir) = machine("statements");
    check(
        &mut vm,
        &[
            ("for (%i = 0; %i < 5; %i++) { if (%i == 1) continue; if (%i == 3) break; %s = %s @ %i; } return %s;", "02"),
            ("while (%i < 3) %i++; return %i;", "3"),
            ("do { %i++; } while (%i < 0); return %i;", "1"),
            ("for (;;) return done;", "done"),
            ("switch (2) { case 1 or 2: return a; default: return b; }", "a"),
            ("switch$ (\"X\") { case \"y\": return a; case \"x\": return b; }", "b"),
            ("switch (9) { case 1: return a; } return none;", "none"),
            // A break inside a switch leaves the loop around it.
            ("for (%i = 0; %i < 5; %i++) { switch (%i) { case 2: break; } } return %i;", "2"),
            ("if (1) { if (0) return a; else return b; }", "b"),
            ("%x = 7; eval(\"%x = %x + 1;\"); return %x;", "8"),
            ("return eval(\"return 5;\");", "5"),
            ("call(\"setIt\", 3); return $it;", ""),
        ],
    );
    assert_eq!(vm.missing["setit"], 1);
    // The value is evaluated again for every label.
    vm.eval_text("function next() { return $n++; }");
    check(
        &mut vm,
        &[(
            "switch (next()) { case 9: return a; case 2: return b; }",
            "b",
        )],
    );
}

#[test]
fn string_functions() {
    let (mut vm, _dir) = machine("strings");
    check(
        &mut vm,
        &[
            ("return getWord(\"a b c\", 1) @ getWord(\"a\", 5) @ getWord(\"a\", -1);", "b"),
            ("return getWords(\"a b c d\", 1, 2);", "b c"),
            ("return getWords(\"a b c d\", 2);", "c d"),
            ("return getWords(\"a b\", 1, 9);", "b"),
            ("return getWordCount(\"a b \") SPC getWordCount(\" a\") SPC getWordCount(\"\");", "2 2 0"),
            ("return setWord(\"a b c\", 1, \"X\");", "a X c"),
            ("return setWord(\"a\", 3, \"X\");", "a   X"),
            ("return removeWord(\"a b c\", 1) @ \"|\" @ removeWord(\"a b\", 1);", "a c|a"),
            ("return removeWord(\"a b\", 4);", "a b"),
            ("return getField(\"a b\\tc\", 1) @ getRecordCount(\"a\\nb\");", "c2"),
            ("return firstWord(\"a b c\") @ restWords(\"a b c\");", "ab c"),
            ("return getSubStr(\"hello\", 1, 3) @ getSubStr(\"hi\", 5, 1);", "ell"),
            ("return strpos(\"abcabc\", \"c\", 3) SPC strstr(\"abc\", \"z\");", "5 -1"),
            ("return strlen(\"abc\") + 1;", "4"),
            ("return strcmp(\"a\", \"b\") + 0;", "-1"),
            ("return strreplace(\"aXbX\", \"X\", \"yy\") SPC stripChars(\"a-b_c\", \"-_\");", "ayybyy abc"),
            ("return strchr(\"a.b\", \".\") @ strcspn(\"abc\", \"c\") @ strupr(\"q\") @ trim(\"  t \");", ".b2Qt"),
            ("%s = nextToken(\"a,,b\", \"tok\", \",\"); return %tok SPC %s;", "a b"),
            ("%t = 'Hi %1'; return getTaggedString(%t) SPC buildTaggedString(%t, bob);", "Hi %1 Hi bob"),
            ("return 'same' $= 'same' && 'same' !$= 'Other';", "1"),
            ("return detag('x' SPC \"rest of it\") @ detag(\"plain\");", "rest of itplain"),
            ("return fileBase(\"a/b.c.cs\") SPC fileExt(\"a.x/b.cs\") SPC filePath(\"a/b/c.cs\");", "b.c .cs a/b"),
            ("return expandEscape(\"a\\t\\\"\");", "a\\t\\\""),
            ("return collapseEscape(\"a\\\\tb\");", "a\tb"),
        ],
    );
}

#[test]
fn math_functions() {
    let (mut vm, _dir) = machine("math");
    check(
        &mut vm,
        &[
            ("return mFloor(2.7) @ mFloor(-2.2) @ mCeil(2.1);", "2-33"),
            ("return mFloatLength(3.14159, 2) SPC mFormatFloat(12.34, \"%5.1f|\");", "3.14  12.3|"),
            ("return mFloatLength(0.5, -1);", "0.500000000"),
            ("return mAbs(-2) SPC mSqrt(9) SPC mPow(2, 10) SPC mMod(7, 4);", "2 3 1024 3"),
            ("return mRadToDeg(mAtan(1, 1));", "45"),
            ("return VectorAdd(\"1 2 3\", \"0.5\") @ \"|\" @ VectorScale(\"1 2 3\", 2);", "1.5 2 3|2 4 6"),
            ("return VectorLen(\"3 4 0\") + VectorDot(\"1 2 3\", \"1 1 1\");", "11"),
            ("return VectorCross(\"1 0 0\", \"0 1 0\") @ \"|\" @ VectorNormalize(\"0 0 5\");", "0 0 1|0 0 1"),
            ("return VectorDist(\"1 1 1\", \"1 1 4\") SPC getBoxCenter(\"0 0 0 2 4 6\");", "3 1 2 3"),
            // The standard first values of this generator from seed 1.
            ("setRandomSeed(1); getRandom(); return getRandomSeed();", "16807"),
            ("getRandom(); return getRandomSeed();", "282475249"),
            ("setRandomSeed(1); return getRandom(9);", "7"),
            ("for (%i = 0; %i < 500; %i++) { %r = getRandom(3, 1); if (%r < 1 || %r > 3) return bad; %seen[%r] = 1; } return %seen1 + %seen2 + %seen3;", "3"),
        ],
    );
}

/// The expected numbers come from the original executable.
#[test]
fn matrix_functions_match_the_original() {
    let (mut vm, _folder) = machine("matrix");
    for (call, expected) in [
        (
            "MatrixCreate(\"1 2 3\", \"0 0 2 0.5\")",
            "1 2 3 0 0 2 0.00872665",
        ),
        ("MatrixCreateFromEuler(\"0 0 1.5\")", "0 0 0 0 0 -1 1.5"),
        (
            "MatrixCreateFromEuler(\"0.3 -0.4 1.1\")",
            "0 0 0 -0.421365 0.168364 -0.891126 1.14087",
        ),
        (
            "MatrixMultiply(\"1 2 3 0 0 1 1.5708\", \"0 1 0 1 0 0 0.5\")",
            "2 2 3 0.240162 -0.240163 0.940555 1.63205",
        ),
        (
            "MatrixMultiply(\"1 2 3 0 0 1 4\", \"5 1 0 0 1 0 2.5\")",
            "-3.02502 5.13037 3 0.870436 -0.398362 0.289223 3.40479",
        ),
        (
            "MatrixMulVector(\"5 6 7 0.6 0 0.8 2\", \"1 2 3\")",
            "3.58779 0.0770039 1.05916",
        ),
        (
            "MatrixMulPoint(\"5 6 7 0.6 0 0.8 2\", \"1 2 3\")",
            "8.58779 6.077 8.05916",
        ),
        ("MatrixMulVector(\"0 0 0\", \"0 1 0\")", "0 1 0"),
        (
            "VectorOrthoBasis(\"0 0 1 1.5707963\")",
            "0 -1 0 1 0 0 0 0 1",
        ),
    ] {
        let found = vm.eval_text(&format!("return {call};"));
        let numbers =
            |text: &str| -> Vec<f64> { text.split(' ').map(|w| w.parse().unwrap()).collect() };
        let (a, b) = (numbers(&found), numbers(expected));
        assert_eq!(a.len(), b.len(), "{call}");
        let near = a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 2e-5);
        assert!(near, "{call}: {found}, not {expected}");
    }
}

#[test]
fn later_definitions_and_packages_override() {
    let (mut vm, _dir) = machine("packages");
    vm.eval_text(
        "function f(%x) { return base @ %x; }
         package one { function f(%x) { return one @ Parent::f(%x); } };
         package two { function f(%x) { return two @ Parent::f(%x); }
                       function added() { return added; } };",
    );
    let table = [
        ("", "base1"),
        ("activatePackage(two);", "twobase1"),
        // The newest package runs first, whatever order they were written in.
        ("activatePackage(ONE);", "onetwobase1"),
        ("activatePackage(two);", "onetwobase1"),
        // Changing the normal function keeps the packages on top.
        (
            "eval(\"function f(%x) { return fresh @ %x; }\");",
            "onetwofresh1",
        ),
        ("deactivatePackage(one);", "twofresh1"),
        ("activatePackage(one); deactivatePackage(two);", "fresh1"),
    ];
    for (change, expected) in table {
        vm.eval_text(change);
        assert_eq!(&*vm.call("F", &["1".into()]), expected, "{change}");
    }
    assert_eq!(&*vm.call("added", &[]), "");
    assert_eq!(vm.missing["added"], 1);
    check(
        &mut vm,
        &[("return isPackage(one) @ isPackage(three);", "10")],
    );
    // A package can replace an engine function and still reach it.
    vm.eval_text("package loud { function strlen(%s) { return Parent::strlen(%s) * 100; } }; activatePackage(loud);");
    check(&mut vm, &[("return strlen(\"abc\");", "300")]);
}

#[test]
fn objects_use_their_namespaces() {
    let (mut vm, _dir) = machine("objects");
    vm.register("SimObject", "getId", 1, 1, |vm, a| {
        vm.host.find(&a[0]).unwrap().into()
    });
    vm.link("Item", "SimObject");
    vm.eval_text(
        "function Item::onAdd(%this) { $log = $log @ %this.kind @ \",\"; }
         function Item::describe(%this, %x) { return item SPC %this.kind SPC %x; }
         function Flag::describe(%this, %x) { return flag SPC Parent::describe(%this, %x); }
         datablock Item(Base) { kind = \"base\"; size[1] = 4; };
         datablock Item(Derived) : Base { kind = \"derived\"; };",
    );
    check(
        &mut vm,
        &[
            // Fields are set before onAdd, and a group's before its children's.
            ("%o = new Item(Flag) { kind = \"outer\"; new Item() { kind = \"inner\"; }; }; $o = %o; return $log;", "base,derived,outer,inner,"),
            ("return $o.describe(1) @ \"|\" @ Flag.describe(2);", "flag item outer 1|flag item outer 2"),
            ("return $o.getId() == $o && isObject(Flag) && !isObject(nobody);", "1"),
            ("return Derived.kind @ Derived.size[1];", "derived4"),
            ("Flag.count += 2; Flag.count++; Flag.list[3] = a; return Flag.count @ Flag.list[3];", "3a"),
            ("%o = new Item(); %o.group = 0; return new Item() { kind = a @ b; }.kind;", "ab"),
            ("%x = new Missing() { a = 1; }; return %x;", "0"),
            ("return nobody.field @ nobody.method();", ""),
            ("return $o.undefined();", ""),
            ("return Item::describe($o, 5);", "item outer 5"),
        ],
    );
    assert_eq!(vm.missing["flag.undefined"], 1);
    assert_eq!(vm.missing.len(), 1);
    let id = vm.host.find("flag").unwrap();
    assert_eq!(
        &*vm.call_method(id, "describe", &["9".into()]),
        "flag item outer 9"
    );
}

#[test]
fn mistakes_are_reported_and_survived() {
    let (mut vm, dir) = machine("mistakes");
    vm.eval_text("function loop() { while (1) %i++; } function deep(%n) { return deep(%n + 1); }");
    vm.eval_text("function ok() { missing(); strlen(); return ok; }");
    vm.steps = 0;
    assert_eq!(&*vm.call("ok", &[]), "ok");
    assert_eq!(warnings(&vm).len(), 2);
    assert_eq!(&*vm.call("deep", &[]), "");
    assert!(warnings(&vm)[2].contains("nested too deeply"));
    assert_eq!(&*vm.call("loop", &[]), "");
    assert!(warnings(&vm)[3].contains("too long"));
    assert_eq!(&*vm.call("ok", &[]), "ok");
    // One bad line rejects the whole file, as in the original.
    let scripts = dir.0.join("game/base/scripts");
    std::fs::write(scripts.join("bad.cs"), "$a = 1;\nfunction x( { }\n").unwrap();
    std::fs::write(
        scripts.join("prefs.cs"),
        "$b = 2; $c = strlen(abc); new Item(N);",
    )
    .unwrap();
    vm.files.refresh();
    assert!(!vm.exec("scripts/bad.cs", false));
    assert!(vm
        .console
        .back()
        .unwrap()
        .1
        .contains("scripts/bad.cs: line 2"));
    assert_eq!(&*vm.global("a"), "");
    assert!(!vm.exec("scripts/none.cs", false));
    assert!(vm.exec("scripts/prefs.cs", true));
    assert_eq!(&*vm.global("$B"), "2");
    assert_eq!(&*vm.global("c"), "");
    assert!(vm.host.objects.is_empty());
    let nested = format!("$x = {}1{};", "(".repeat(5000), ")".repeat(5000));
    assert!(!vm.exec_source("nested", &nested, false));
}

#[test]
fn settings_survive_export() {
    let (mut vm, _dir) = machine("export");
    vm.eval_text(
        "$pref::name = \"a \\\"b\\\"\\n\\c3\\xe9\"; $pref::n = 1.5; $pref::list[2] = 7; $other = 1;
         export(\"$pref::*\", \"prefs/test.cs\", false);
         export(\"$oth*\", \"prefs/test.cs\", true);",
    );
    let before = vm.global("pref::name");
    vm.eval_text("deleteVariables(\"$pref::*\"); $other = 5;");
    assert_eq!(&*vm.global("pref::n"), "");
    assert!(vm.exec("prefs/test.cs", true));
    assert_eq!(vm.global("pref::name"), before);
    assert_eq!(&*vm.global("pref::n"), "1.5");
    assert_eq!(&*vm.global("pref::list2"), "7");
    assert_eq!(&*vm.global("other"), "1");
}

#[test]
#[ignore = "requires the local installer"]
fn every_stock_and_classic_script_parses() {
    let root = Path::new(crate::ROOT);
    let game = install::game_data(&root.join(crate::INSTALLER), &root.join("cache")).unwrap();
    let mut files = Vfs::open(&game, &root.join("tests/mods")).unwrap();
    let boot = files.read_root("console_start.cs").unwrap();
    parser::parse(&from_bytes(&boot), Language::Second).unwrap();
    for (mods, expected) in [("base", 516), ("Classic", 522)] {
        files.set_mods(mods).unwrap();
        let (mut failed, mut total) = (Vec::new(), 0);
        for pattern in ["*.cs", "*.gui", "*.mis"] {
            let mut next = files.find_first(pattern);
            while let Some(path) = next {
                let source = from_bytes(&files.read(&path).unwrap());
                if let Err(e) = parser::parse(&source, Language::Second) {
                    failed.push(format!("{path}: {e}"));
                }
                total += 1;
                next = files.find_next();
            }
        }
        assert_eq!(failed, [""; 0], "{mods}");
        assert_eq!(total, expected, "{mods}");
    }
}

/// Everything under `scripts/` except autoexec, in name order.
fn run_all_scripts(mods: &str) -> Vm<World> {
    let root = Path::new(crate::ROOT);
    let game = install::game_data(&root.join(crate::INSTALLER), &root.join("cache")).unwrap();
    let mut files = Vfs::open(&game, &root.join("tests/mods")).unwrap();
    files.set_mods(mods).unwrap();
    let mut paths: Vec<_> = files.find_first("scripts/*.cs").into_iter().collect();
    while let Some(path) = files.find_next() {
        paths.push(path);
    }
    paths.retain(|path| !path.contains("autoexec"));
    let mut vm = Vm::new(World::default(), files);
    for path in &paths {
        assert!(vm.exec(path, false), "{path}: {:?}", vm.console.back());
        assert!(!vm.halted, "{path}");
    }
    vm
}

#[test]
#[ignore = "requires the local installer"]
fn stock_and_mod_scripts_run() {
    let mut vm = run_all_scripts("base");
    let has = |vm: &Vm<World>, namespace: &str, name: &str| {
        let entries = vm.functions.get(namespace);
        entries.is_some_and(|entries| entries.contains_key(name))
    };
    assert!(has(&vm, "ctfgame", "flagcap"));
    assert!(
        !has(&vm, "", "classicloadmaprotationlist")
            && !vm.files.is_file("scripts/supportClassic.cs")
    );
    check(&mut vm, &[("return DiscProjectile.dryVelocity;", "90")]);

    let classic = run_all_scripts("Classic");
    assert!(has(&classic, "ctfgame", "flagcap"));
    let count = |vm: &Vm<World>| {
        vm.functions
            .values()
            .map(|named| named.len())
            .sum::<usize>()
    };
    assert!(count(&classic) > count(&vm));

    let mut vm = run_all_scripts("tweak");
    let stock =
        vm.eval_text("return DiscProjectile.explosion SPC DiscProjectile.radiusDamageType;");
    assert!(vm.exec("scripts/tweak.cs", false));
    check(
        &mut vm,
        &[
            ("return DiscProjectile.dryVelocity;", "180"),
            ("return DefaultGame::getServerStatusString(0);", "tweaked"),
        ],
    );
    // The fields the mod does not mention keep their stock values.
    let now = vm.eval_text("return DiscProjectile.explosion SPC DiscProjectile.radiusDamageType;");
    assert_eq!(now, stock);
    assert!(now.len() > 1);
}

#[test]
fn argument_counts_match_the_original() {
    let (vm, _dir) = machine("arguments");
    let mut original = HashMap::new();
    for line in include_str!("../calls.tsv").lines().skip(1) {
        let [class, name, _, min, max] = line.split('\t').collect::<Vec<_>>()[..] else {
            panic!("bad row {line}");
        };
        if class.is_empty() {
            let max = if max == "*" {
                usize::MAX
            } else {
                max.parse().unwrap()
            };
            original.insert(name.to_ascii_lowercase(), (min.parse().unwrap(), max));
        }
    }
    for (name, entries) in &vm.functions[""] {
        let Code::Native { min, max, .. } = entries[0].code else {
            panic!("{name} is not native");
        };
        assert_eq!(original.get(&**name), Some(&(min, max)), "{name}");
    }
}

/// Bounty places players with a function that lacks its `return`.
#[test]
fn functions_without_return_give_back_the_last_text() {
    let (mut vm, _folder) = machine("last");
    vm.eval_text(
        "function inner() { return \"spot\"; }
         function outer() { inner(); }
         function early() { %a = \"kept\"; if (1) return; }
         function counted() { %a = \"kept\"; %b = 5; %b++; }
         function argument(%a) { %b = 5; }
         function compared() { %a = \"kept\"; %b = \"x\" $= \"y\"; }
         function nothing() {}
         function lost() { %a = \"kept\"; return NoSuchObject.call(); }",
    );
    check(
        &mut vm,
        &[
            ("return outer();", "spot"),
            ("return early();", "kept"),
            ("return counted();", "kept"),
            ("return compared();", ""),
            ("return nothing();", ""),
            ("return lost();", "kept"),
        ],
    );
}

/// A machine for the first Tribes, with nothing else in it.
fn first_vm(name: &str) -> (PathBuf, Vm<World>) {
    let folder = std::env::temp_dir().join(format!("tribes-vm-{name}-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("base")).unwrap();
    std::fs::write(folder.join("base/scripts.vol"), "").unwrap();
    let files = Vfs::open(&folder, &folder).unwrap();
    (folder, Vm::new(World::default(), files))
}
#[test]
fn the_older_language() {
    let (folder, mut vm) = first_vm("first");
    vm.eval_text(
        r##"# A remark
        IDGUI_MAIN = 00100100, "gui\\Main.gui"; IDRGN_BEG = 00000001;
        PlayerData Light { speed = 40 * 9; center = { 0, 0.5, -1 }; anim[3] = { "side left", none }; };
        instant SimGroup "Mission" {
            size = "5 6";
            instant Marker { name = "a"; };
            instant Marker "One" { name = "b"; };
        };
        function Terrain::Flat::make(%a) {
            function Late::one() { return "late"; };
            return %a $+ Terrain::Flat @ "!";
        }
        function Pref::twice(%a) { return %a + %a @ "x"; }
        $pref::[Free] = Mission:: @ "x";
        $out = Terrain::Flat::make("a") @ Late::one() @ Pref::twice(2);
        $same = ("Yes" == yes) @ (1 == "1.0") @ (true == "True") @ ("" == "0") @ ("a" != "b");
        // As the original compares: with a number both sides count as numbers.
        $number = (!"1" == "") @ ("a" + 0 == "") @ ("" == 0) @ ("1e1" == 10) @ (True + 1 == 2);
        $yes = (True == "5") @ (False == "0") @ ("5" == True) @ (False == "") @ (True == "yes");
        $order = ("b" > "a") @ ("10" > "9") @ ("a" < 0) @ ("abc" >= "abd") @ (-1 < "");
        $third = 1 / 3;
        $short = ($third == 0.333333);
        if ("True") $true = 1;
        if ("no") $no = 1;"##,
    );
    assert!(
        vm.console.iter().all(|(level, _)| *level == Level::Info),
        "{:?}",
        vm.console
    );
    assert_eq!(&*vm.global("pref::free"), "Mission::x");
    assert_eq!(&*vm.global("out"), "aTerrain::Flat!late4x");
    assert_eq!(&*vm.global("same"), "11101");
    assert_eq!(&*vm.global("number"), "11111");
    assert_eq!(&*vm.global("yes"), "11100");
    assert_eq!(&*vm.global("order"), "11001");
    assert_eq!(&*vm.global("short"), "1");
    assert_eq!((&*vm.global("true"), &*vm.global("no")), ("1", ""));
    let (number, text) = &vm.numbered["idgui_main"];
    assert_eq!((*number, text.as_deref()), (100_100, Some("gui\\Main.gui")));
    assert_eq!(vm.numbered["idrgn_beg"], (1, None));
    let light = vm.host.find("Light").unwrap();
    let fields = &vm.host.objects[&light].fields;
    assert_eq!(&*fields["speed"], "360");
    assert_eq!(&*fields["center"], "0\t0.5\t-1");
    assert!(fields
        .iter()
        .any(|(name, value)| name.starts_with("anim") && &**value == "side left\tnone"));
    let mission = vm.host.find("Mission").unwrap();
    assert_eq!(&*vm.host.objects[&mission].fields["size"], "5 6");
    assert_eq!(
        vm.host.objects[&vm.host.find("One").unwrap()].group,
        Some(mission)
    );
    std::fs::remove_dir_all(folder).unwrap();
}
/// These were for a console that was gone before the game came out. Nothing runs
/// them. The ground editor in `ted.vol` has more of the kind.
const LEFT_OVER: [&str; 11] = [
    "changemission.cs",
    "keys.cs",
    "loadshow.cs",
    "trees.cs",
    // The patch came with a semicolon too many in these.
    "missions/canyoncrusade.dsc",
    "missions/darkaurora.dsc",
    "missions/midnightmayhem.dsc",
    "missions/olympusmons.dsc",
    "missions/onesmallstep.dsc",
    "missions/spartacus'sgauntlet.dsc",
    "missions/sulfurious.dsc",
];
#[test]
#[ignore = "requires the first game"]
fn all_scripts_and_missions_of_the_first_game_are_valid() {
    let game = crate::first::tests::installed();
    let mut files = Vfs::open(&game, Path::new("none")).unwrap();
    let mut volumes = Vec::new();
    let mut next = files.find_first("*.vol");
    while let Some(name) = next {
        volumes.push(name);
        next = files.find_next();
    }
    let mut counts = BTreeMap::new();
    let mut bad = Vec::new();
    let mut check = |place: &str, name: &str, bytes: Vec<u8>| {
        let (_, kind) = name.rsplit_once('.').unwrap();
        *counts.entry(kind.to_ascii_lowercase()).or_insert(0) += 1;
        if let Err(e) = parser::parse(&from_bytes(&bytes), Language::First) {
            bad.push((place.to_owned(), name.to_ascii_lowercase(), e));
        }
    };
    for volume in &volumes {
        let mut one = Vfs::open(&game, Path::new("none")).unwrap();
        let before = one.count("*.cs");
        one.mount_volume(volume).unwrap();
        let mut found = one.find_first("*.cs");
        for _ in 0..before {
            found = one.find_next();
        }
        while let Some(name) = found {
            check(volume, &name, one.read(&name).unwrap());
            found = one.find_next();
        }
    }
    for pattern in ["*.cs", "*.mis", "*.dsc"] {
        let mut found = files.find_first(pattern);
        while let Some(name) = found {
            check("", &name, files.read(&name).unwrap());
            found = files.find_next();
        }
    }
    bad.retain(|(place, _, _)| place != "ted.vol");
    let names: Vec<_> = bad.iter().map(|(_, name, _)| &**name).collect();
    assert_eq!(names, LEFT_OVER, "{bad:?}");
    assert_eq!((counts["cs"], counts["mis"]), (170, 72));
}
