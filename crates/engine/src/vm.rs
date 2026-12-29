//! The TorqueScript virtual machine. It knows nothing about Tribes: engine
//! functions are registered from outside, and objects live in the host.
//!
//! Script mistakes never stop the game. They print to the console, count
//! towards the coverage report and evaluate to an empty string, as in Torque.
mod builtins;
pub use builtins::random;
pub(crate) mod lexer;
pub(crate) use lexer::escape;
pub(crate) mod number;
mod parser;
mod run;
mod tags;

use super::{
    draw::{NoPlatform, Platform},
    hash::Table,
    vfs::Vfs,
};
use parser::{Function, Name, Statement};
use run::{Flow, Variable, Want};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, VecDeque},
    rc::Rc,
};
use tags::Tags;

/// Statements one outermost call may run before it is taken for an endless
/// loop. Loading every stock datablock stays far below this.
pub(super) const MAX_STEPS: u64 = 50_000_000;
const MAX_CALLS: u32 = 200;
const CONSOLE_LINES: usize = 10_000;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Text(Rc<str>),
    Int(u32),
    Float(f64),
}
impl Default for Value {
    fn default() -> Self {
        Self::Text("".into())
    }
}
impl Value {
    pub fn into_text(self) -> Rc<str> {
        match self.to(Want::Text) {
            Self::Text(s) => s,
            _ => unreachable!("text was requested"),
        }
    }
    /// Engine functions return signed integers.
    fn returned(self, want: Want) -> Self {
        match self {
            Self::Int(n) if want == Want::Float => Self::Float(f64::from(n as i32)),
            value => value,
        }
    }
}
macro_rules! value_from {
    ($($from:ty => |$v:ident| $value:expr),* $(,)?) => {
        $(impl From<$from> for Value {
            fn from($v: $from) -> Self { $value }
        })*
    };
}
value_from! {
    () => |_none| Self::default(),
    &str => |s| Self::Text(s.into()),
    String => |s| Self::Text(s.into()),
    Rc<str> => |s| Self::Text(s),
    bool => |b| Self::Int(u32::from(b)),
    i32 => |n| Self::Int(n as u32),
    u32 => |n| Self::Int(n),
    usize => |n| Self::Int(n as u32),
    f64 => |n| Self::Float(n),
    f32 => |n| Self::Float(f64::from(n)),
}

pub struct Creation<'a> {
    pub class: &'a str,
    pub name: &'a str,
    /// The datablock whose fields are copied first.
    pub parent: Option<&'a str>,
    pub args: &'a [Rc<str>],
    pub datablock: bool,
}

/// The game's objects. Methods that can run script callbacks take the whole
/// machine, so an implementation must not hold on to an object across them.
pub trait Objects: Sized + 'static {
    /// Find by ID or name.
    fn find(&self, text: &str) -> Option<u32>;
    /// The most specific namespace. `Vm::link` gives the ones above it.
    fn namespace(&self, id: u32) -> Rc<str>;
    fn field(vm: &mut Vm<Self>, id: u32, name: &str, index: &str) -> Rc<str>;
    fn set_field(vm: &mut Vm<Self>, id: u32, name: &str, index: &str, value: &str);
    /// Make an object that is not registered yet.
    fn create(vm: &mut Vm<Self>, request: &Creation) -> Option<u32>;
    /// Register it, in `group` if given. False discards it.
    fn add(vm: &mut Vm<Self>, id: u32, group: Option<u32>) -> bool;
}

/// An engine function. For a method the first argument is the object.
pub type Native<H> = fn(&mut Vm<H>, &[Rc<str>]) -> Value;

enum Code<H: Objects> {
    Script(Rc<Function>),
    Native {
        run: Native<H>,
        min: usize,
        max: usize,
    },
}
impl<H: Objects> Clone for Code<H> {
    fn clone(&self) -> Self {
        match self {
            Self::Script(f) => Self::Script(f.clone()),
            &Self::Native { run, min, max } => Self::Native { run, min, max },
        }
    }
}
struct Entry<H: Objects> {
    package: Option<Name>,
    code: Code<H>,
}
type Entries<H> = Table<Name, Vec<Entry<H>>>;

#[derive(Default)]
struct Frame {
    locals: HashMap<Name, Variable>,
    /// Where the running function was defined, for `Parent::` calls.
    namespace: Option<Name>,
    package: Option<Name>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Level {
    Info,
    Warning,
    Error,
}

/// Which game the scripts are for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Language {
    /// Tribes 2 and later Torque.
    Second,
    /// The first Tribes, from before there were objects in scripts.
    First,
}

pub struct Vm<H: Objects> {
    pub host: H,
    pub files: Vfs,
    language: Language,
    pub platform: &'static dyn Platform,
    pub console: VecDeque<(Level, String)>,
    /// Also write console lines to the terminal.
    pub echo: bool,
    /// Calls the engine or scripts do not provide, with how often each ran.
    pub missing: BTreeMap<String, u32>,
    functions: Table<Name, Entries<H>>,
    parents: Table<Name, Name>,
    packages: BTreeSet<Name>,
    active: Vec<Name>,
    globals: BTreeMap<Name, Variable>,
    frames: Vec<Frame>,
    tags: Tags,
    /// Texts of the first Tribes, with their numbers.
    numbered: BTreeMap<Name, (u32, Option<Name>)>,
    /// The same texts by their numbers. The last script decides.
    number_texts: HashMap<u32, Name>,
    random: u32,
    /// The last text a script computed. A function without `return` gives it
    /// back, and stock scripts depend on that.
    last: Rc<str>,
    calls: u32,
    steps: u64,
    halted: bool,
    /// `exec` can load settings without running anything they call.
    no_calls: bool,
}

/// The number in a tag. Other text stays as it is.
pub fn tag_number(tag: &str) -> Rc<str> {
    match tags::Tags::number(tag) {
        "" => tag.into(),
        number => number.into(),
    }
}
impl<H: Objects> Vm<H> {
    pub fn new(host: H, files: Vfs) -> Self {
        let language = if files.is_first() {
            Language::First
        } else {
            Language::Second
        };
        let mut vm = Self {
            language,
            numbered: BTreeMap::new(),
            number_texts: HashMap::new(),
            host,
            files,
            platform: &NoPlatform,
            console: VecDeque::new(),
            echo: false,
            missing: BTreeMap::new(),
            functions: Table::default(),
            parents: Table::default(),
            packages: BTreeSet::new(),
            active: Vec::new(),
            globals: BTreeMap::new(),
            frames: Vec::new(),
            tags: Tags::default(),
            random: 1,
            last: "".into(),
            calls: 0,
            steps: MAX_STEPS,
            halted: false,
            no_calls: false,
        };
        builtins::register(&mut vm);
        vm
    }
    pub fn print(&mut self, level: Level, text: String) {
        if self.echo {
            eprintln!("{text}");
        }
        if self.console.len() == CONSOLE_LINES {
            self.console.pop_front();
        }
        self.console.push_back((level, text));
    }

    /// Register an engine function, or a method when `namespace` is a class.
    /// `min` and `max` count all arguments, including a method's object.
    pub fn register(
        &mut self,
        namespace: &str,
        name: &str,
        min: usize,
        max: usize,
        run: Native<H>,
    ) {
        let code = Code::Native { run, min, max };
        self.insert(parser::lower(namespace), parser::lower(name), None, code);
    }
    fn define(&mut self, f: &Rc<Function>) {
        self.packages.extend(f.package.clone());
        let code = Code::Script(f.clone());
        self.insert(f.namespace.clone(), f.name.clone(), f.package.clone(), code);
    }
    fn insert(&mut self, namespace: Name, name: Name, package: Option<Name>, code: Code<H>) {
        let entries = self.functions.entry(namespace).or_default();
        let versions = entries.entry(name).or_default();
        match versions.iter_mut().find(|e| e.package == package) {
            Some(entry) => entry.code = code,
            None => versions.push(Entry { package, code }),
        }
    }
    /// Look for missing methods of `namespace` in `parent`. The first parent
    /// stays: the original refuses to move a namespace that is in use.
    pub fn link(&mut self, namespace: &str, parent: &str) {
        let (namespace, parent) = (parser::lower(namespace), parser::lower(parent));
        // A loop would make every failed lookup endless.
        let mut above = Some(&parent);
        while let Some(name) = above {
            if *name == namespace {
                return;
            }
            above = self.parents.get(name);
        }
        let old = self.parents.entry(namespace.clone());
        let old = old.or_insert_with(|| parent.clone()).clone();
        if old != parent {
            let text =
                format!("Attempting to re-link namespace {namespace} from {old} to {parent}.");
            self.print(Level::Warning, text);
        }
    }

    /// A namespace and those it falls back to. The name must be lower case.
    pub fn ancestry<'a>(&'a self, namespace: &'a str) -> impl Iterator<Item = &'a str> {
        let above = |name: &&str| self.parents.get(*name).map(|parent| &**parent);
        std::iter::successors(Some(namespace), above)
    }

    /// 0 for normal functions, then packages in the order they were activated.
    fn rank(&self, package: &Option<Name>) -> Option<usize> {
        match package {
            None => Some(0),
            Some(package) => self.active.iter().position(|a| a == package).map(|i| i + 1),
        }
    }
    /// Find the version to run: the newest active package first, then the
    /// normal function, then the parent namespace. `below` skips packages from
    /// that rank up in the first namespace.
    fn lookup(&self, namespace: &Name, name: &str, below: usize) -> Option<(Name, &Entry<H>)> {
        let mut namespace = Some(namespace);
        let mut below = below;
        while let Some(current) = namespace {
            let versions = self.functions.get(current).and_then(|n| n.get(name));
            let best = versions
                .into_iter()
                .flatten()
                .filter_map(|e| Some((self.rank(&e.package).filter(|r| *r < below)?, e)))
                .max_by_key(|(rank, _)| *rank);
            if let Some((_, entry)) = best {
                return Some((current.clone(), entry));
            }
            namespace = self.parents.get(current);
            below = usize::MAX;
        }
        None
    }

    /// Call a global function, as the engine does for its own callbacks.
    pub fn call(&mut self, name: &str, args: &[Rc<str>]) -> Rc<str> {
        self.outermost(|vm| {
            vm.call_named(None, &name.to_ascii_lowercase(), args)
                .into_text()
        })
    }
    pub(crate) fn has_in(&self, namespace: &str, name: &str) -> bool {
        let namespace = parser::lower(namespace);
        let found = self.lookup(&namespace, &name.to_ascii_lowercase(), usize::MAX);
        found.is_some()
    }
    /// Call a function by its namespace.
    pub(crate) fn call_in(&mut self, namespace: &str, name: &str, args: &[Rc<str>]) -> Rc<str> {
        let (namespace, name) = (parser::lower(namespace), parser::lower(name));
        self.outermost(|vm| vm.call_named(Some(&namespace), &name, args).into_text())
    }
    /// Call a method on an object. The object is passed as the first argument.
    pub fn call_method(&mut self, id: u32, name: &str, args: &[Rc<str>]) -> Rc<str> {
        let object: Rc<str> = id.to_string().into();
        let args: Vec<_> = [object.clone()]
            .into_iter()
            .chain(args.iter().cloned())
            .collect();
        self.outermost(|vm| {
            vm.call_on(&object, &name.to_ascii_lowercase(), &args)
                .into_text()
        })
    }
    /// True if the object's scripts or class provide this method.
    pub fn has_method(&self, id: u32, name: &str) -> bool {
        let namespace = parser::lower(&self.host.namespace(id));
        self.lookup(&namespace, &name.to_ascii_lowercase(), usize::MAX)
            .is_some()
    }
    /// Give each call from the engine a fresh allowance of steps. A callback
    /// inside a running script shares that script's allowance.
    fn outermost<T>(&mut self, run: impl FnOnce(&mut Self) -> T) -> T {
        if self.calls == 0 {
            self.steps = MAX_STEPS;
            self.halted = false;
        }
        self.calls += 1;
        let result = run(self);
        self.calls -= 1;
        result
    }

    /// Steps that the last call from the engine took.
    pub(super) fn steps_of_last_call(&self) -> u64 {
        MAX_STEPS.saturating_sub(self.steps)
    }
    pub(super) fn has_function(&self, name: &str) -> bool {
        let name = name.to_ascii_lowercase();
        self.lookup(&"".into(), &name, usize::MAX).is_some()
    }
    /// Whether the engine itself has this function, or this method of a class.
    pub(super) fn has_native(&self, class: &str, name: &str) -> bool {
        let named = self.functions.get(&*class.to_ascii_lowercase());
        let versions = named.and_then(|named| named.get(&*name.to_ascii_lowercase()));
        versions.is_some_and(|all| all.iter().any(|e| matches!(e.code, Code::Native { .. })))
    }

    fn call_named(&mut self, namespace: Option<&Name>, name: &str, args: &[Rc<str>]) -> Value {
        if self.no_calls {
            return Value::default();
        }
        let global: Name = "".into();
        let found = match namespace {
            Some(namespace) if &**namespace == "parent" => {
                let frame = self.frames.last();
                let Some((start, below)) = frame.and_then(|frame| {
                    let namespace = frame.namespace.clone()?;
                    // Once its package is off, only the parents remain.
                    Some((namespace, self.rank(&frame.package).unwrap_or(0)))
                }) else {
                    return self.unknown(&format!("parent::{name}"), "");
                };
                self.lookup(&start, name, below)
            }
            Some(namespace) => self.lookup(namespace, name, usize::MAX),
            None => self.lookup(&global, name, usize::MAX),
        };
        match found.map(|(namespace, e)| (namespace, e.package.clone(), e.code.clone())) {
            Some((namespace, package, code)) => self.invoke(name, namespace, package, code, args),
            None => match namespace {
                Some(namespace) => self.unknown(&format!("{namespace}::{name}"), ""),
                None => self.unknown(name, ""),
            },
        }
    }
    fn call_on(&mut self, object: &str, name: &str, args: &[Rc<str>]) -> Value {
        if self.no_calls {
            return Value::default();
        }
        let Some(id) = self.host.find(object) else {
            let text =
                format!("Unable to find object: '{object}' attempting to call function '{name}'");
            self.print(Level::Warning, text);
            return Value::Text(self.last.clone());
        };
        let namespace = parser::lower(&self.host.namespace(id));
        let found = self.lookup(&namespace, name, usize::MAX);
        match found.map(|(namespace, e)| (namespace, e.package.clone(), e.code.clone())) {
            Some((namespace, package, code)) => self.invoke(name, namespace, package, code, args),
            None => self.unknown(
                &format!("{namespace}.{name}"),
                &format!(" on object {object}"),
            ),
        }
    }
    fn unknown(&mut self, name: &str, context: &str) -> Value {
        *self.missing.entry(name.into()).or_default() += 1;
        self.print(Level::Warning, format!("Unknown command {name}{context}."));
        Value::default()
    }
    fn invoke(
        &mut self,
        name: &str,
        namespace: Name,
        package: Option<Name>,
        code: Code<H>,
        args: &[Rc<str>],
    ) -> Value {
        if self.halted {
            return Value::default();
        }
        let function = match code {
            Code::Script(function) => function,
            Code::Native { run, min, max } => {
                if (min..=max).contains(&args.len()) {
                    // The first game has no methods, only names with colons.
                    if namespace.is_empty() || self.language == Language::First {
                        return run(self, args);
                    }
                    // Scripts may name the object. Methods always get its ID.
                    let Some(id) = self.host.find(&args[0]) else {
                        let text = format!("{namespace}::{name} - no object '{}'.", args[0]);
                        self.print(Level::Warning, text);
                        return Value::default();
                    };
                    let mut args = args.to_vec();
                    args[0] = id.to_string().into();
                    return run(self, &args);
                }
                let text = format!("{namespace}::{name} - wrong number of arguments.");
                self.print(Level::Warning, text);
                return Value::default();
            }
        };
        if self.calls >= MAX_CALLS {
            self.halted = true;
            let text = format!("Script stopped: calls nested too deeply in {name}.");
            self.print(Level::Error, text);
            return Value::default();
        }
        if function.body.is_empty() {
            return Value::default();
        }
        let values = args.iter().cloned().map(Variable::Text);
        self.frames.push(Frame {
            locals: function.params.iter().cloned().zip(values).collect(),
            namespace: Some(namespace),
            package,
        });
        self.calls += 1;
        let flow = self.run(&function.body);
        self.calls -= 1;
        self.frames.pop();
        Value::Text(match flow {
            Flow::Return(value) => value,
            _ => self.last.clone(),
        })
    }

    /// Run a script file. False if it is missing or has a syntax error.
    pub fn exec(&mut self, path: &str, no_calls: bool) -> bool {
        // The first game leaves out the ending.
        let with_ending = format!("{path}.cs");
        let path = if self.language == Language::First && !path.contains('.') {
            &with_ending
        } else {
            path
        };
        let bytes = match self.files.read(path) {
            Ok(bytes) => bytes,
            Err(_) => {
                self.print(Level::Error, format!("Missing file: {path}!"));
                return false;
            }
        };
        self.exec_source(path, &from_bytes(&bytes), no_calls)
    }
    /// Run a script that is not in the mod folders, such as the boot script.
    pub fn exec_source(&mut self, name: &str, source: &str, no_calls: bool) -> bool {
        let statements = match parser::parse(source, self.language) {
            Ok(statements) => statements,
            Err(e) => {
                self.print(Level::Error, format!("{name}: {e}"));
                return false;
            }
        };
        self.print(Level::Info, format!("Executing {name}."));
        // Files of the first game have local variables of their own.
        let has_locals = self.language == Language::First;
        if has_locals {
            self.frames.push(Frame::default());
        }
        self.run_top(&statements, no_calls);
        if has_locals {
            self.frames.pop();
        }
        true
    }
    /// Run code given as text. It shares the caller's local variables.
    pub fn eval_text(&mut self, source: &str) -> Rc<str> {
        match parser::parse(source, self.language) {
            Ok(statements) => self.run_top(&statements, false),
            Err(e) => {
                self.print(Level::Error, format!("<input>: {e}"));
                "".into()
            }
        }
    }
    fn run_top(&mut self, statements: &[Statement], no_calls: bool) -> Rc<str> {
        // `eval` and `exec` can recurse without calling a script function.
        if self.calls >= MAX_CALLS {
            self.halted = true;
        }
        let outer = std::mem::replace(&mut self.no_calls, no_calls);
        let flow = self.outermost(|vm| vm.run(statements));
        self.no_calls = outer;
        match flow {
            Flow::Return(value) => value,
            _ => self.last.clone(),
        }
    }

    fn variable(&self, name: &str) -> Option<&Variable> {
        if name.starts_with('$') {
            return self.globals.get(name);
        }
        self.frames.last()?.locals.get(name)
    }
    fn set_variable(&mut self, name: &str, value: Variable) {
        let scope = if name.starts_with('$') {
            // Globals are sorted so that `export` writes them in order.
            if let Some(slot) = self.globals.get_mut(name) {
                *slot = value;
            } else {
                self.globals.insert(name.into(), value);
            }
            return;
        } else {
            self.frames.last_mut()
        };
        match scope {
            Some(frame) => {
                if let Some(slot) = frame.locals.get_mut(name) {
                    *slot = value;
                } else {
                    frame.locals.insert(name.into(), value);
                }
            }
            None => {
                let text = format!("Accessing local variable in global scope... failed: {name}");
                self.print(Level::Warning, text);
            }
        }
    }
    /// Read a global, with or without its `$`.
    pub fn global(&self, name: &str) -> Rc<str> {
        let key = format!("${}", name.trim_start_matches('$')).to_ascii_lowercase();
        match self.globals.get(&*key) {
            Some(value) => value.read(Want::Text).into_text(),
            None => "".into(),
        }
    }
    pub fn set_global(&mut self, name: &str, value: impl Into<Value>) {
        let key = format!("${}", name.trim_start_matches('$')).to_ascii_lowercase();
        self.set_variable(&key, value.into().into());
    }

    /// A tag as it arrives over the network: its number, a space and its text,
    /// with `%1` to `%9` filled in. None if the text is not a tag.
    pub fn expand_tag(&self, tag: &str, args: &[Rc<str>]) -> Option<String> {
        self.tags.expand(tag, args)
    }
    /// The number behind a name like `IDGUI_MAIN_MENU` in the first Tribes.
    pub(crate) fn number_named(&self, name: &str) -> Option<u32> {
        let found = self.numbered.get(name.to_ascii_lowercase().as_str())?;
        Some(found.0)
    }
    /// The name that stands for such a number.
    pub(crate) fn name_of_number(&self, number: u32) -> Option<String> {
        let mut all = self.numbered.iter();
        let (name, _) = all.find(|(_, value)| value.0 == number)?;
        Some(name.to_ascii_uppercase())
    }
    /// The text for such a number, if it has one.
    pub(crate) fn numbered_text(&self, number: u32) -> Option<&Name> {
        self.number_texts.get(&number)
    }
    /// The number of a tag for this text.
    pub fn add_tag(&mut self, text: &str) -> Rc<str> {
        tag_number(&self.tags.add(text))
    }
    /// How many variables and tags there are.
    pub fn size(&self) -> usize {
        self.globals.len() + self.tags.len()
    }
    pub fn tagged(&self, tag: &str) -> Rc<str> {
        self.tags.get(tag)
    }

    fn activate(&mut self, package: &str) {
        let package = parser::lower(package);
        if !package.is_empty() && !self.active.contains(&package) {
            self.active.push(package);
        }
    }
    /// Also turns off every package activated later, as Torque does.
    fn deactivate(&mut self, package: &str) {
        let package = parser::lower(package);
        if let Some(i) = self.active.iter().position(|a| *a == package) {
            self.active.truncate(i);
        }
    }
}

/// Scripts are single-byte text. Each byte becomes the same character code.
pub(crate) fn from_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}
pub(crate) fn to_bytes(text: &str) -> Vec<u8> {
    text.chars()
        .map(|c| u8::try_from(c).unwrap_or(b'?'))
        .collect()
}

#[cfg(test)]
mod tests;
