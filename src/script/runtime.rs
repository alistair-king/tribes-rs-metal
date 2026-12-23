//! Shared callback interpreter. Locals belong to a call, object fields to
//! the caller's transaction. Engine bindings decide what can be committed.
use super::{
    function::{Expr, Function, Statement},
    Definitions,
};
use crate::collision::V;
use std::collections::BTreeMap;

/// Ordered SimSet membership, shared by mission groups and AI objective queues.
pub(super) fn sim_set(
    list: &mut Vec<u32>,
    id: u32,
    name: &str,
    args: &[Val],
) -> Result<Val, String> {
    use Val::*;
    match (name, args) {
        ("getcount", []) => return Ok(Num(list.len() as f32)),
        ("getobject", [Num(i)]) if *i >= 0. => {
            return Ok(Object(
                *list.get(*i as usize).ok_or("invalid SimSet index")?,
            ))
        }
        ("clear", []) => list.clear(),
        ("add", [Object(child)]) => {
            if !list.contains(child) {
                list.push(*child)
            }
        }
        _ => return Err(format!("unhandled SimSet {id}.{name} {args:?}")),
    }
    Ok(Empty)
}

/// Deterministic offline getRandom() sample. The caller owns the seed so a
/// failed script can discard its draws along with the rest of the transaction.
pub(crate) fn random_unit(seed: &mut u32) -> Val {
    *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
    Val::Num((*seed >> 8) as f32 / 16777216.)
}
// Torque getRandom(max) includes both endpoints.
pub(crate) fn random_to(seed: &mut u32, max: f32) -> Result<Val, String> {
    if !(0. ..=16777215.).contains(&max) || max.fract() != 0. {
        return Err("invalid random upper bound".into());
    }
    Ok(Val::Num((random_unit(seed).number()? * (max + 1.)).floor()))
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Val {
    Empty,
    Num(f32),
    // Preserve integer masks whose low bits would be lost in a float.
    Mask(i32),
    Text(String),
    Object(u32),
    Vector(V),
    Rotation(V),
    // ContainerRayCast returns an object reference followed by point and normal.
    Ray(u32, V, V),
}
impl Val {
    fn mask(bits: i32) -> Self {
        if bits as f32 as f64 == bits as f64 {
            Self::Num(bits as f32)
        } else {
            Self::Mask(bits)
        }
    }
    pub(crate) fn bits(&self) -> Result<i32, String> {
        if let Self::Mask(n) = self {
            return Ok(*n);
        }
        let n = self.number()? as f64;
        if !(i32::MIN as f64..=i32::MAX as f64).contains(&n) {
            return Err("mask operand outside signed 32-bit range".into());
        }
        Ok(n as i32)
    }
    pub fn truth(&self) -> bool {
        !matches!(self, Self::Num(0.) | Self::Mask(0) | Self::Empty)
            && !matches!(self,Self::Text(s) if s.is_empty() || s=="0")
    }
    // Torque numeric comparisons read the leading number in a transform.
    // Keep strict scalar validation for native arguments and arithmetic.
    fn comparison_number(&self) -> Result<f32, String> {
        match self {
            Self::Text(s) if s.trim().is_empty() => Ok(0.),
            Self::Text(s) => s
                .split_whitespace()
                .next()
                .and_then(|word| word.parse::<f32>().ok())
                .filter(|n| n.is_finite())
                .ok_or_else(|| format!("expected leading number, got {s}")),
            Self::Vector(v) if v.0.is_finite() => Ok(v.0),
            _ => self.number(),
        }
    }
    pub fn number(&self) -> Result<f32, String> {
        match self {
            Self::Num(n) => Ok(*n),
            Self::Object(id) | Self::Ray(id, ..) => Ok(*id as f32),
            Self::Empty => Ok(0.),
            Self::Text(s) => s
                .parse::<f32>()
                .ok()
                .filter(|n| n.is_finite())
                .ok_or_else(|| format!("expected numeric text, got {s}")),
            _ => Err("expected number".into()),
        }
    }
    pub fn text(&self) -> Result<String, String> {
        match self {
            Self::Text(s) => Ok(s.clone()),
            Self::Ray(id, V(x, y, z), V(a, b, c)) => Ok(format!("{id} {x} {y} {z} {a} {b} {c}")),
            Self::Num(n) => Ok(n.to_string()),
            Self::Mask(n) => Ok(n.to_string()),
            Self::Object(id) => Ok(id.to_string()),
            Self::Empty => Ok(String::new()),
            _ => Err("expected scalar".into()),
        }
    }
    fn boolean(v: bool) -> Self {
        Self::Num(u8::from(v) as f32)
    }
}
#[derive(Clone, Debug, Default)]
pub(crate) struct Fields {
    objects: BTreeMap<(u32, String), Val>,
    // Writes are visible to all frames sharing this execution state.
    globals: BTreeMap<String, Val>,
}
impl Fields {
    // A spawned object outlives its creating callback. Move only its dynamic
    // fields so reusing the host's temporary ID cannot share timers or counters.
    pub fn take_object(&mut self, id: u32) -> Self {
        let mut object = Self::default();
        self.objects.retain(|(receiver, key), value| {
            if *receiver != id {
                return true;
            }
            object.put(id, key, value.clone());
            false
        });
        object
    }
    pub fn bind_objects(&mut self, defaults: &Self) {
        self.objects.extend(defaults.objects.clone());
    }
    pub fn import_globals(&mut self, source: &Self, prefix: &str) {
        let prefix = prefix.to_ascii_lowercase();
        for (key, val) in source
            .globals
            .range(prefix.clone()..)
            .take_while(|(k, _)| k.starts_with(&prefix))
        {
            self.globals.insert(key.clone(), val.clone());
        }
    }
    pub fn globals_only(&self) -> Self {
        Self {
            globals: self.globals.clone(),
            ..Default::default()
        }
    }
    pub fn global_value(&self, key: &str) -> Option<&Val> {
        self.globals.get(&key.to_ascii_lowercase())
    }
    pub fn global(&mut self, key: &str, value: Val) {
        self.globals.insert(key.to_ascii_lowercase(), value);
    }
    pub fn put(&mut self, id: u32, key: &str, value: Val) {
        self.objects.insert((id, key.to_ascii_lowercase()), value);
    }
    pub fn get(&self, id: u32, key: &str) -> Option<&Val> {
        self.objects.get(&(id, key.to_ascii_lowercase()))
    }
}

pub(crate) trait Native {
    // Keep unresolved calls diagnostic by default. A host may tolerate
    // known calls on unassigned locals from the supplied scripts.
    fn ignore_missing_method(&self, _caller: &str, _local: &str, _method: &str) -> bool {
        false
    }

    // Instances of one class can share a linked method table. The script
    // still receives the actual object ID, including for field access.
    // Script globals can hold a datablock's name rather than its object ID.
    fn named_receiver(&self, _name: &str) -> Option<u32> {
        None
    }
    fn method_table(&self, id: u32) -> u32 {
        id
    }
    fn script_call(&mut self, _name: &str, _args: &[Val]) {}
    fn lookup(&self, name: &str) -> Result<Val, String> {
        Err(format!("unbound {name}"))
    }
    fn field(&self, object: &Val, key: &str) -> Result<Val, String> {
        Err(format!("unbound field {object:?}.{key}"))
    }
    // Inventory methods and direct indexed field access must see the same
    // staged values during a callback.
    fn call_method(
        &mut self,
        id: u32,
        name: &str,
        args: &[Val],
        _fields: &mut Fields,
    ) -> Result<Val, String> {
        self.call(Some(id), name, args)
    }
    fn call(&mut self, _receiver: Option<u32>, name: &str, _args: &[Val]) -> Result<Val, String> {
        Err(format!("unsupported native call {name}"))
    }
    fn create(&mut self, _class: Val, _fields: BTreeMap<&str, Val>) -> Result<Val, String> {
        Err("unsupported object creation".into())
    }
}
impl Native for () {}

// Each linked receiver has its own namespace chain. Parent:: is lexical, while
// %this.method() starts again at the receiver's most specific namespace.
#[derive(Debug)]
struct Dispatch {
    id: u32,
    chain: Vec<String>,
}
impl Dispatch {
    fn resolve(&self, defs: &Definitions, caller: Option<&str>, method: &str) -> Option<String> {
        let start = if let Some(caller) = caller {
            let (owner, _) = caller.rsplit_once("::")?;
            self.chain.iter().position(|s| s == owner)? + 1
        } else {
            0
        };
        self.chain[start..]
            .iter()
            .map(|ns| format!("{ns}::{method}"))
            .find(|key| defs.functions.contains_key(key))
    }
}
#[derive(Debug)]
pub(crate) struct Program {
    name: String,
    entry: Function,
    named: BTreeMap<String, u32>,
    methods: BTreeMap<u32, BTreeMap<String, String>>,
    parents: BTreeMap<String, BTreeMap<String, String>>,
    helpers: BTreeMap<String, Function>,
    globals: BTreeMap<String, Val>,
}

impl Program {
    fn parse(defs: &Definitions, name: &str) -> Result<Function, String> {
        if defs.ambiguous.contains(name) {
            return Err(format!("ambiguous function {name}"));
        }
        let tokens = defs
            .functions
            .get(name)
            .ok_or_else(|| format!("missing {name}"))?;
        Function::registered(&tokens.iter().map(String::as_str).collect::<Vec<_>>())
            .map_err(|e| format!("{name}: {e}"))
    }
    pub fn load(defs: &Definitions, name: &str) -> Result<Self, String> {
        let name = name.to_ascii_lowercase();
        let entry = Self::parse(defs, &name)?;
        Self::link(defs, name, entry)
    }
    pub fn link(defs: &Definitions, name: String, entry: Function) -> Result<Self, String> {
        Self::build(defs, name, entry, Vec::new(), &[], &[])
    }
    pub fn datablock(
        defs: &Definitions,
        id: u32,
        block: &str,
        method: &str,
    ) -> Result<Self, String> {
        Self::datablock_with_deferred(defs, id, block, method, &[])
    }
    pub fn objects(
        defs: &Definitions,
        callback: &str,
        objects: &[(&str, u32, &str)],
    ) -> Result<Self, String> {
        Self::objects_with_deferred(defs, callback, objects, &[])
    }
    // Dynamic call() can only reach functions linked into this program.
    pub fn with_callbacks(
        defs: &Definitions,
        name: &str,
        objects: &[(&str, u32, &str)],
        callbacks: &[&str],
    ) -> Result<Self, String> {
        let name = name.to_ascii_lowercase();
        let mut entry = Self::parse(defs, &name)?;
        for callback in callbacks {
            entry.calls.insert(callback.to_ascii_lowercase());
        }
        Self::build(defs, name, entry, Vec::new(), objects, &[])
    }
    // Object class strings may list successive namespaces (class then superClass).
    // A named host stub does not implicitly inherit a game mode.
    pub fn objects_with_deferred(
        defs: &Definitions,
        callback: &str,
        objects: &[(&str, u32, &str)],
        deferred: &[&str],
    ) -> Result<Self, String> {
        let name = callback.to_ascii_lowercase();
        let entry = Self::parse(defs, &name)?;
        Self::build(defs, name, entry, Vec::new(), objects, deferred)
    }
    // A mission callback can visit multiple classes and datablocks in one
    // traversal. All inherit the base SimObject methods.
    pub fn scene(
        defs: &Definitions,
        callback: &str,
        blocks: &[(u32, &str)],
        classes: &[(u32, &str)],
    ) -> Result<Self, String> {
        Self::scene_deferred(defs, callback, blocks, classes, &[])
    }
    pub fn scene_deferred(
        defs: &Definitions,
        callback: &str,
        blocks: &[(u32, &str)],
        classes: &[(u32, &str)],
        deferred: &[&str],
    ) -> Result<Self, String> {
        Self::named_scene(defs, callback, blocks, classes, &[], deferred)
    }
    pub fn named_scene(
        defs: &Definitions,
        callback: &str,
        blocks: &[(u32, &str)],
        classes: &[(u32, &str)],
        named: &[(&str, u32, &str)],
        deferred: &[&str],
    ) -> Result<Self, String> {
        let name = callback.to_ascii_lowercase();
        let entry = Self::parse(defs, &name)?;
        let mut receivers = Vec::new();
        for &(id, block) in blocks {
            receivers.push(Self::dispatch(defs, id, block)?);
        }
        for &(id, class) in classes {
            let mut chain = vec![class.to_ascii_lowercase()];
            if class.eq_ignore_ascii_case("Player") {
                chain.push("shapebase".into());
            }
            receivers.push(Dispatch { id, chain });
        }
        let mut ids = std::collections::BTreeSet::new();
        for receiver in &mut receivers {
            if !ids.insert(receiver.id) {
                return Err("duplicate scene receiver".into());
            }
            receiver.chain.push("simobject".into());
        }
        Self::build(defs, name, entry, receivers, named, deferred)
    }
    // A trigger owns the entry function, but calls methods on the station datablock.
    pub fn bound_callback(
        defs: &Definitions,
        id: u32,
        block: &str,
        callback: &str,
        named: &[(&str, u32, &str)],
    ) -> Result<Self, String> {
        let name = callback.to_ascii_lowercase();
        let entry = Self::parse(defs, &name)?;
        Self::build(
            defs,
            name,
            entry,
            vec![Self::dispatch(defs, id, block)?],
            named,
            &[],
        )
    }
    fn dispatch(defs: &Definitions, id: u32, block: &str) -> Result<Dispatch, String> {
        use super::Value;
        let name = block.to_ascii_lowercase();
        let mut chain = vec![name.clone()];
        if let Some(Value::Symbol(class) | Value::Text(class)) =
            defs.survey.optional_field(block, "className")?
        {
            chain.push(class.to_ascii_lowercase());
        }
        let native = defs.survey.blocks[&name][0].class.to_ascii_lowercase();
        chain.push(native.clone());
        if matches!(
            native.as_str(),
            "linearprojectiledata"
                | "linearflareprojectiledata"
                | "tracerprojectiledata"
                | "grenadeprojectiledata"
                | "seekerprojectiledata"
                | "sniperprojectiledata"
        ) {
            chain.push("projectiledata".into());
        }
        if native == "turretimagedata" {
            chain.push("shapebaseimagedata".into());
        }
        if native == "turretdata" {
            chain.push("staticshapedata".into());
        }
        let vehicle = matches!(
            native.as_str(),
            "flyingvehicledata" | "wheeledvehicledata" | "hovervehicledata"
        );
        if vehicle {
            chain.push("vehicledata".into());
        }
        if vehicle
            || matches!(
                native.as_str(),
                "staticshapedata" | "playerdata" | "turretdata"
            )
        {
            chain.push("shapebasedata".into());
            chain.push("gamebasedata".into());
        }
        let mut seen = std::collections::BTreeSet::new();
        chain.retain(|n| !n.is_empty() && seen.insert(n.clone()));
        Ok(Dispatch { id, chain })
    }
    // Deferred global calls go through Native so the caller can stage world
    // effects until the callback has successfully returned.
    pub fn datablock_with_deferred(
        defs: &Definitions,
        id: u32,
        block: &str,
        method: &str,
        deferred: &[&str],
    ) -> Result<Self, String> {
        Self::datablock_with_objects(defs, id, block, method, &[], deferred)
    }
    pub fn datablock_with_objects(
        defs: &Definitions,
        id: u32,
        block: &str,
        method: &str,
        objects: &[(&str, u32, &str)],
        deferred: &[&str],
    ) -> Result<Self, String> {
        let dispatch = Self::dispatch(defs, id, block)?;
        let name = dispatch
            .resolve(defs, None, &method.to_ascii_lowercase())
            .ok_or_else(|| format!("missing {method} in {:?}", dispatch.chain))?;
        let entry = Self::parse(defs, &name)?;
        Self::build(defs, name, entry, vec![dispatch], objects, deferred)
    }
    fn build(
        defs: &Definitions,
        name: String,
        entry: Function,
        mut receivers: Vec<Dispatch>,
        objects: &[(&str, u32, &str)],
        deferred: &[&str],
    ) -> Result<Self, String> {
        let mut named = BTreeMap::new();
        for &(object, id, class) in objects {
            if receivers.iter().any(|d| d.id == id)
                || (!object.is_empty() && named.insert(object.to_ascii_lowercase(), id).is_some())
            {
                return Err(format!("duplicate script receiver {object} ({id})"));
            }
            let chain = class.split(' ').map(str::to_ascii_lowercase).collect();
            receivers.push(Dispatch { id, chain });
        }
        let mut methods = BTreeMap::<u32, BTreeMap<String, String>>::new();
        for receiver in &receivers {
            methods.insert(receiver.id, BTreeMap::new());
        }
        let mut parents = BTreeMap::<String, BTreeMap<String, String>>::new();
        let mut pending = std::collections::BTreeSet::new();
        let mut link_calls =
            |owner: &str, code: &Function, pending: &mut std::collections::BTreeSet<String>| {
                for key in &code.calls {
                    if deferred.contains(&key.as_str()) {
                        continue;
                    }
                    if let Some(method) = key.strip_prefix('.') {
                        for dispatch in &receivers {
                            if let Some(target) = dispatch.resolve(defs, None, method) {
                                methods
                                    .entry(dispatch.id)
                                    .or_default()
                                    .insert(method.to_owned(), target.clone());
                                pending.insert(target);
                            }
                        }
                    } else if let Some(method) = key.strip_prefix("parent::") {
                        let original = owner.rsplit('/').next().unwrap();
                        let previous = defs
                            .packages
                            .parents
                            .get(owner)
                            .filter(|_| original.rsplit("::").next() == Some(method));
                        if let Some(target) = previous.cloned().or_else(|| {
                            receivers
                                .iter()
                                .find_map(|d| d.resolve(defs, Some(original), method))
                        }) {
                            parents
                                .entry(owner.to_owned())
                                .or_default()
                                .insert(key.clone(), target.clone());
                            pending.insert(target);
                        }
                    } else if defs.functions.contains_key(key) {
                        pending.insert(key.clone());
                    }
                }
            };
        link_calls(&name, &entry, &mut pending);
        let mut helpers = BTreeMap::new();
        while let Some(key) = pending.pop_first() {
            if key == name || helpers.contains_key(&key) {
                continue;
            }
            if helpers.len() >= 128 {
                return Err("script link limit exceeded".into());
            }
            let function = Self::parse(defs, &key)?;
            link_calls(&key, &function, &mut pending);
            helpers.insert(key, function);
        }
        Ok(Self {
            name,
            entry,
            helpers,
            named,
            methods,
            parents,
            globals: defs
                .globals
                .iter()
                .filter_map(|(key, v)| {
                    let value = match v {
                        super::Value::Number(n) if (*n as f32).is_finite() => Val::Num(*n as f32),
                        super::Value::Text(s) => Val::Text(s.clone()),
                        super::Value::Symbol(s) if s.eq_ignore_ascii_case("true") => Val::Num(1.),
                        super::Value::Symbol(s) if s.eq_ignore_ascii_case("false") => Val::Num(0.),
                        super::Value::Symbol(s) => Val::Text(s.clone()),
                        _ => return None,
                    };
                    Some((key.clone(), value))
                })
                .collect(),
        })
    }
    #[cfg(test)]
    pub fn test(source: &str) -> Self {
        Self {
            name: "test".into(),
            named: Default::default(),
            methods: Default::default(),
            parents: Default::default(),
            entry: Function::parse(&super::lex(source).unwrap()).unwrap(),
            helpers: Default::default(),
            globals: Default::default(),
        }
    }
    pub fn run(
        &self,
        native: &mut dyn Native,
        fields: &mut Fields,
        args: &[Val],
    ) -> Result<Option<Val>, String> {
        self.run_with_budget(native, fields, args, 8192)
    }
    // Console commands pad omitted arguments and ignore extra ones.
    pub fn forward(
        &self,
        native: &mut dyn Native,
        fields: &mut Fields,
        args: &[Val],
    ) -> Result<(), String> {
        let mut args = args.to_vec();
        args.resize(self.entry.args.len(), Val::Empty);
        self.run(native, fields, &args)?;
        Ok(())
    }
    pub(crate) fn run_with_budget(
        &self,
        native: &mut dyn Native,
        fields: &mut Fields,
        args: &[Val],
        mut fuel: usize,
    ) -> Result<Option<Val>, String> {
        self.invoke(
            &self.name,
            args,
            &mut Context {
                native,
                fields,
                fuel: &mut fuel,
                depth: 0,
                nesting: 0,
            },
        )
        .map_err(|e| format!("{}: {e}", self.name))
    }
    fn invoke(&self, name: &str, args: &[Val], ctx: &mut Context) -> Result<Option<Val>, String> {
        let function = if name == self.name {
            &self.entry
        } else {
            self.helpers
                .get(name)
                .ok_or_else(|| format!("unlinked function {name}"))?
        };
        if ctx.depth >= 12 {
            return Err("script call depth exceeded".into());
        }
        // Host entry points are checked. Script calls may omit trailing
        // arguments or forward more than a parent method declares.
        if ctx.depth == 0 && args.len() != function.args.len() {
            return Err("wrong number of arguments".into());
        }
        ctx.native.script_call(name, args);
        let locals = function
            .args
            .iter()
            .cloned()
            .zip(args.iter().cloned().chain(std::iter::repeat(Val::Empty)))
            .collect();
        ctx.depth += 1;
        let result = Frame {
            program: self,
            name,
            locals,
            ctx,
        }
        .run(&function.body);
        ctx.depth -= 1;
        match result? {
            Flow::Next => Ok(None),
            Flow::Return(value) => Ok(Some(value)),
            _ => Err("unexpected loop control".into()),
        }
    }
}
struct Context<'a> {
    native: &'a mut dyn Native,
    fields: &'a mut Fields,
    fuel: &'a mut usize,
    depth: usize,
    nesting: usize,
}
enum Flow {
    Next,
    Break,
    Continue,
    Return(Val),
}
struct Frame<'a, 'b> {
    program: &'a Program,
    name: &'a str,
    locals: BTreeMap<String, Val>,
    ctx: &'a mut Context<'b>,
}
enum Destination {
    Variable,
    Field(u32),
    Missing,
}
impl Frame<'_, '_> {
    fn method(&mut self, id: u32, method: &str, mut args: Vec<Val>) -> Result<Val, String> {
        if let Some(target) = self
            .program
            .methods
            .get(&self.ctx.native.method_table(id))
            .and_then(|table| table.get(method))
        {
            args.insert(0, Val::Object(id));
            return self
                .program
                .invoke(target, &args, self.ctx)
                .map(|v| v.unwrap_or(Val::Empty))
                .map_err(|e| format!("{target}: {e}"));
        }
        self.ctx
            .native
            .call_method(id, method, &args, self.ctx.fields)
    }
    fn spend(&mut self) -> Result<(), String> {
        *self.ctx.fuel = self
            .ctx
            .fuel
            .checked_sub(1)
            .ok_or("script instruction limit exceeded")?;
        Ok(())
    }
    fn receiver(&self, key: &str, value: Val) -> Result<u32, String> {
        match value {
            Val::Object(id) | Val::Ray(id, ..) => Ok(id),
            Val::Text(name) => self
                .ctx
                .native
                .named_receiver(&name)
                .ok_or_else(|| format!("unbound receiver {key} ({name})")),
            _ => Err(format!("unbound receiver {key}")),
        }
    }
    fn member(&self, obj: &Val, key: &str) -> Result<Val, String> {
        // An unassigned local has no object to supply a dynamic field.
        if matches!(obj, Val::Empty | Val::Num(0.)) || matches!(obj,Val::Text(s) if s.is_empty()) {
            return Ok(Val::Empty);
        }
        // getWord returns object IDs as text. Datablock names still use
        // the host's own field lookup even if they also dispatch methods.
        if let Val::Text(name) = obj {
            if let Ok(id) = name.parse::<u32>() {
                if self.ctx.native.named_receiver(name) == Some(id) {
                    return self.member(&Val::Object(id), key);
                }
            }
        }
        if let Val::Object(id) = obj {
            if let Some(v) = self.ctx.fields.get(*id, key) {
                return Ok(v.clone());
            }
        }
        self.ctx.native.field(obj, key)
    }
    fn indexed(&mut self, name: &str, index: &Expr) -> Result<String, String> {
        let suffix = self.eval(index)?.text()?.to_ascii_lowercase();
        if suffix.len() > 256 {
            return Err("index too long".into());
        }
        Ok(format!("{name}[{suffix}]"))
    }
    // Resolve receiver and subscript once, before evaluating the right side.
    fn location(&mut self, target: &Expr) -> Result<(Destination, String), String> {
        let (base, index) = match target {
            Expr::Name(key) => (key, None),
            Expr::Index(key, index) => (key, Some(index)),
            Expr::Member(object, key, index) => {
                let dest = match self.eval(object)? {
                    Val::Object(id) => Destination::Field(id),
                    Val::Empty | Val::Num(0.) => Destination::Missing,
                    Val::Text(s) if s.is_empty() => Destination::Missing,
                    _ => return Err("invalid update receiver".into()),
                };
                let field = match index {
                    Some(i) => self.indexed(key, i)?,
                    None => key.clone(),
                };
                return Ok((dest, field));
            }
            _ => return Err("invalid update target".into()),
        };
        let (id, key) = match base.rsplit_once('.') {
            Some((object, field)) => {
                let dest = match self.read(object)? {
                    Val::Empty | Val::Num(0.) => Destination::Missing,
                    Val::Text(s) if s.is_empty() => Destination::Missing,
                    Val::Object(id) | Val::Ray(id, ..) => Destination::Field(id),
                    v => Destination::Field(self.receiver(object, v)?),
                };
                (dest, field)
            }
            None => (Destination::Variable, base.as_str()),
        };
        Ok((
            id,
            match index {
                Some(i) => self.indexed(key, i)?,
                None => key.to_owned(),
            },
        ))
    }
    fn read(&self, name: &str) -> Result<Val, String> {
        let base = name.split('[').next().unwrap();
        if let Some((object, _)) = base.rsplit_once('.') {
            let obj = self
                .read(object)
                .map_err(|e| format!("receiver {object}: {e}"))?;
            return self
                .member(&obj, &name[object.len() + 1..])
                .map_err(|e| format!("receiver {object}: {e}"));
        }
        if let Some(&id) = self.program.named.get(name) {
            return Ok(Val::Object(id));
        }
        let value = if name.starts_with('$') {
            self.ctx
                .fields
                .globals
                .get(name)
                .or_else(|| self.program.globals.get(name))
        } else {
            self.locals.get(name)
        };
        match value {
            Some(v) => Ok(v.clone()),
            // Locals belong to this frame, including indexed locals. An
            // unset local reads as the empty string (zero numerically).
            None if name.starts_with('%') => Ok(Val::Empty),
            None => self.ctx.native.lookup(name),
        }
    }
    fn run(&mut self, body: &[Statement]) -> Result<Flow, String> {
        if self.ctx.nesting >= 64 {
            return Err("script nesting limit exceeded".into());
        }
        self.ctx.nesting += 1;
        let result = self.run_inner(body);
        self.ctx.nesting -= 1;
        result
    }
    fn run_inner(&mut self, body: &[Statement]) -> Result<Flow, String> {
        for stmt in body {
            self.spend()?;
            match stmt {
                Statement::Eval(expr) => {
                    self.eval(expr)?;
                }
                Statement::Return(expr) => {
                    return Ok(Flow::Return(match expr {
                        Some(e) => self.eval(e)?,
                        None => Val::Empty,
                    }))
                }
                Statement::If(test, yes, no) => {
                    let branch = if self.eval(test)?.truth() { yes } else { no };
                    match self.run(branch)? {
                        Flow::Next => {}
                        other => return Ok(other),
                    }
                }
                Statement::Switch {
                    value,
                    strings,
                    cases,
                    default,
                } => {
                    let selected = self.eval(value)?;
                    let mut branch = default;
                    'cases: for (keys, body) in cases {
                        for key in keys {
                            let label = self.eval(key)?;
                            let matched = if *strings {
                                selected.text()?.eq_ignore_ascii_case(&label.text()?)
                            } else {
                                selected.comparison_number()? == label.comparison_number()?
                            };
                            if matched {
                                branch = body;
                                break 'cases;
                            }
                        }
                    }
                    match self.run(branch)? {
                        Flow::Next => {}
                        other => return Ok(other),
                    }
                }
                Statement::Break => return Ok(Flow::Break),
                Statement::Continue => return Ok(Flow::Continue),
                Statement::Loop { test, body, step } => {
                    while self.eval(test)?.truth() {
                        match self.run(body)? {
                            Flow::Break => break,
                            Flow::Return(value) => return Ok(Flow::Return(value)),
                            Flow::Next | Flow::Continue => {}
                        }
                        self.run(step)?;
                    }
                }
            }
        }
        Ok(Flow::Next)
    }
    fn eval(&mut self, expr: &Expr) -> Result<Val, String> {
        if self.ctx.nesting >= 64 {
            return Err("script nesting limit exceeded".into());
        }
        self.ctx.nesting += 1;
        let result = self.eval_inner(expr);
        self.ctx.nesting -= 1;
        result
    }
    fn eval_inner(&mut self, expr: &Expr) -> Result<Val, String> {
        self.spend()?;
        match expr {
            Expr::Update(target, op, rhs) => {
                let (id, key) = self.location(target)?;
                let value = if let Some(op) = op {
                    let old = match id {
                        Destination::Field(id) => self.member(&Val::Object(id), &key)?,
                        Destination::Variable => self.read(&key)?,
                        Destination::Missing => Val::Empty,
                    };
                    arithmetic(op, old, self.eval(rhs)?)?
                } else {
                    self.eval(rhs)?
                };
                // An empty receiver has no object storage. Preserve RHS effects.
                if matches!(id, Destination::Missing) {
                    return Ok(value);
                }
                if let Destination::Field(id) = id {
                    self.ctx.fields.put(id, &key, value.clone());
                } else if key.starts_with('$') {
                    self.ctx.fields.globals.insert(key, value.clone());
                } else if key.starts_with('%') {
                    self.locals.insert(key, value.clone());
                } else {
                    return Err(format!("unsupported assignment {key}"));
                }
                Ok(value)
            }
            Expr::Number(n) => Ok(Val::Num(*n)),
            Expr::Mask(n) => Ok(Val::mask(*n)),
            Expr::Complement(e) => Ok(Val::mask(!self.eval(e)?.bits()?)),
            Expr::Text(s) => Ok(Val::Text(s.clone())),
            Expr::Name(name) => match name.as_str() {
                "true" => Ok(Val::Num(1.)),
                "false" => Ok(Val::Num(0.)),
                _ => self.read(name),
            },
            Expr::Index(base, index) => {
                let name = self.indexed(base, index)?;
                self.read(&name)
            }
            Expr::Choose(test, yes, no) => {
                let branch = if self.eval(test)?.truth() { yes } else { no };
                self.eval(branch)
            }
            Expr::Method(object, name, args) => {
                let receiver = self.eval(object)?;
                let id = self.receiver(name, receiver)?;
                let args = args
                    .iter()
                    .map(|a| self.eval(a))
                    .collect::<Result<Vec<_>, _>>()?;
                self.method(id, name, args)
            }
            Expr::Member(obj, key, index) => {
                let obj = self.eval(obj)?;
                if let Some(i) = index {
                    let field = self.indexed(key, i)?;
                    self.member(&obj, &field)
                } else {
                    self.member(&obj, key)
                }
            }
            Expr::Not(e) => Ok(Val::boolean(!self.eval(e)?.truth())),
            Expr::Call(name, args) => {
                let args = args
                    .iter()
                    .map(|arg| self.eval(arg))
                    .collect::<Result<Vec<_>, _>>()?;
                let target = if name.starts_with("parent::")
                    && (!self.program.methods.is_empty()
                        || self.program.parents.contains_key(self.name))
                {
                    self.program
                        .parents
                        .get(self.name)
                        .and_then(|m| m.get(name))
                        .ok_or_else(|| format!("unresolved {name} from {}", self.name))?
                } else {
                    name
                };
                if target == &self.program.name || self.program.helpers.contains_key(target) {
                    return self
                        .program
                        .invoke(target, &args, self.ctx)
                        .map(|v| v.unwrap_or(Val::Empty))
                        .map_err(|e| format!("{target}: {e}"));
                }
                if let Some((obj, method)) = name.rsplit_once('.').filter(|(obj, _)| {
                    obj.starts_with('%')
                        || (obj.starts_with('$')
                            && self
                                .ctx
                                .fields
                                .global_value(obj.split('.').next().unwrap())
                                .is_some_and(|v| matches!(v, Val::Object(_) | Val::Ray(..))))
                        || self
                            .program
                            .named
                            .contains_key(obj.split('.').next().unwrap())
                }) {
                    // A zero object reference is the empty objective in AIChooseObjective.
                    let receiver = self.read(obj)?;
                    if matches!(receiver, Val::Num(0.))
                        || (receiver == Val::Empty
                            && self
                                .ctx
                                .native
                                .ignore_missing_method(self.name, obj, method))
                    {
                        return Ok(Val::Empty);
                    }
                    self.method(self.receiver(obj, receiver)?, method, args)
                } else {
                    match (name.as_str(), args.as_slice()) {
                        ("call", [Val::Text(callback), args @ ..]) => {
                            let target = callback.to_ascii_lowercase();
                            self.program
                                .invoke(&target, args, self.ctx)
                                .map(|v| v.unwrap_or(Val::Empty))
                                .map_err(|e| format!("{target}: {e}"))
                        }
                        ("strstr", [value, needle]) => {
                            let text = value.text()?;
                            Ok(Val::Num(
                                text.find(&needle.text()?)
                                    .map_or(-1., |i| text[..i].chars().count() as f32),
                            ))
                        }
                        ("getfieldcount", [value]) => {
                            let s = value.text()?;
                            Ok(Val::Num(if s.is_empty() {
                                0.
                            } else {
                                s.split('\t').count() as f32
                            }))
                        }
                        ("getfield", [value, i]) if i.number()? >= 0. => Ok(Val::Text(
                            value
                                .text()?
                                .split('\t')
                                .nth(i.number()? as usize)
                                .unwrap_or("")
                                .into(),
                        )),
                        ("strlen", [v]) => Ok(Val::Num(v.text()?.chars().count() as f32)),
                        ("getsubstr", [v, start, len])
                            if start.number()? >= 0. && len.number()? >= 0. =>
                        {
                            Ok(Val::Text(
                                v.text()?
                                    .chars()
                                    .skip(start.number()? as usize)
                                    .take(len.number()? as usize)
                                    .collect(),
                            ))
                        }
                        ("strupr", [s]) => Ok(Val::Text(s.text()?.to_ascii_uppercase())),
                        ("trim", [s]) => Ok(Val::Text(s.text()?.trim_ascii().into())),
                        ("mceil", [n]) => Ok(Val::Num(n.number()?.ceil())),
                        ("mabs", [n]) => Ok(Val::Num(n.number()?.abs())),
                        ("mfloor", [n]) => Ok(Val::Num(n.number()?.floor())),
                        ("mcos", [Val::Num(x)]) => Ok(Val::Num(x.cos())),
                        ("setword", [s, Val::Num(i), word])
                            if (0. ..=65535.).contains(i) && i.fract() == 0. =>
                        {
                            let text = s.text()?;
                            let replacement = word.text()?;
                            let mut words: Vec<_> = text.split_whitespace().collect();
                            let index = *i as usize;
                            if words.len() <= index {
                                words.resize(index + 1, "");
                            }
                            words[index] = &replacement;
                            Ok(Val::Text(words.join(" ")))
                        }
                        ("getword", [Val::Ray(id, ..), Val::Num(0.)])
                        | ("firstword", [Val::Ray(id, ..)]) => Ok(Val::Object(*id)),
                        ("firstword", [Val::Text(s)]) => words(s, 0., 0.),
                        ("getwords", [ray @ Val::Ray(..), Val::Num(i), Val::Num(j)]) => {
                            words(&ray.text()?, *i, *j)
                        }
                        ("getword", [ray @ Val::Ray(..), Val::Num(i)]) => {
                            words(&ray.text()?, *i, *i)
                        }
                        ("getword", [Val::Vector(v), Val::Num(i)]) => {
                            words(&vector_text(*v).text()?, *i, *i)
                        }
                        ("getwords", [Val::Vector(v), Val::Num(i), Val::Num(j)]) => {
                            words(&vector_text(*v).text()?, *i, *j)
                        }
                        ("getwordcount", [Val::Vector(_)]) => Ok(Val::Num(3.)),
                        ("getwordcount", [v]) => {
                            Ok(Val::Num(v.text()?.split_whitespace().count() as f32))
                        }
                        ("getword", [Val::Empty, Val::Num(i)]) => words("", *i, *i),
                        ("getword", [Val::Text(s), Val::Num(i)]) => words(s, *i, *i),
                        ("getwords", [Val::Text(s), Val::Num(i), Val::Num(j)]) => words(s, *i, *j),
                        ("macos", [x]) => Ok(Val::Num(x.number()?.clamp(-1., 1.).acos())),
                        ("mradtodeg", [Val::Num(x)]) => Ok(Val::Num(x.to_degrees())),
                        ("vectorsub", [a, b]) => Ok(vector_text(as_vector(a)? - as_vector(b)?)),
                        ("vectoradd", [a, b]) => {
                            Ok(vector_text(vector_operand(a)? + vector_operand(b)?))
                        }
                        ("vectorscale", [a, b]) => Ok(vector_text(as_vector(a)? * b.number()?)),
                        ("vectororthobasis", [rotation]) => {
                            let [x, y, z, angle] = crate::interior::vector(&rotation.text()?)
                                .map_err(|_| "invalid axis angle")?;
                            let [a, b, c] = basis(V(x, y, z), angle)?;
                            Ok(Val::Text(format!(
                                "{} {} {}",
                                vector_text(a).text()?,
                                vector_text(b).text()?,
                                vector_text(c).text()?
                            )))
                        }
                        ("getboxcenter", [Val::Text(bounds)]) => {
                            let [x, y, z, a, b, c] =
                                crate::interior::vector(bounds).map_err(|_| "invalid world box")?;
                            Ok(vector_text((V(x, y, z) + V(a, b, c)) * 0.5))
                        }
                        ("vectordist", [a, b]) => {
                            let result = (position_operand(a)? - position_operand(b)?).length();
                            if !result.is_finite() {
                                return Err("invalid vector distance".into());
                            }
                            Ok(Val::Num(result))
                        }
                        ("vectordot", [a, b]) => {
                            Ok(Val::Num(vector_operand(a)?.dot(vector_operand(b)?)))
                        }
                        ("vectorcross", [a, b]) => {
                            Ok(vector_text(as_vector(a)?.cross(as_vector(b)?)))
                        }
                        ("vectornormalize", [a]) => {
                            let v = vector_operand(a)?;
                            let length = v.length();
                            Ok(vector_text(if length > 0. { v * (1. / length) } else { v }))
                        }
                        ("matrixmulpoint" | "matrixmulvector", [Val::Text(matrix), point])
                            if name == "matrixmulpoint"
                                || matrix.split_whitespace().count() == 7 =>
                        {
                            let [x, y, z, a, b, c, r] =
                                crate::interior::vector(matrix).map_err(|_| "invalid transform")?;
                            let [i, j, k] = basis(V(a, b, c), r)?;
                            let V(dx, dy, dz) = as_vector(point)?;
                            let origin = if name == "matrixmulpoint" {
                                V(x, y, z)
                            } else {
                                V::default()
                            };
                            Ok(vector_text(origin + i * dx + j * dy + k * dz))
                        }
                        ("vectorlen", [v]) => {
                            // The original VectorLen zeroes all components before
                            // scanning up to three floats, including scalar comparisons.
                            let vector = match v {
                                Val::Num(n) => V(*n, 0., 0.),
                                Val::Text(text) => {
                                    let mut xyz = [0.; 3];
                                    for (n, word) in xyz.iter_mut().zip(text.split_whitespace()) {
                                        *n =
                                            word.parse().map_err(|_| "invalid vector component")?;
                                    }
                                    V(xyz[0], xyz[1], xyz[2])
                                }
                                _ => vector_operand(v)?,
                            };
                            let length = vector.length();
                            if !length.is_finite() {
                                return Err("invalid vector length".into());
                            }
                            Ok(Val::Num(length))
                        }
                        _ => self.ctx.native.call(None, name, &args),
                    }
                }
            }
            Expr::New(class, fields) => {
                let class = self.eval(class)?;
                let mut initial = Vec::with_capacity(fields.len());
                for (name, index, expr) in fields {
                    let key = match index {
                        Some(i) => self.indexed(name, i)?,
                        None => name.clone(),
                    };
                    initial.push((key, self.eval(expr)?));
                }
                let values = initial
                    .iter()
                    .map(|(key, v)| (key.as_str(), v.clone()))
                    .collect();
                self.ctx.native.create(class, values)
            }
            Expr::Binary(op, a, b) => {
                let left = self.eval(a)?;
                if (*op == "&&" && !left.truth()) || (*op == "||" && left.truth()) {
                    return Ok(Val::boolean(left.truth()));
                }
                let right = self.eval(b)?;
                match *op {
                    "&&" | "||" => return Ok(Val::boolean(right.truth())),
                    "$=" => {
                        return Ok(Val::boolean(
                            left.text()?.eq_ignore_ascii_case(&right.text()?),
                        ))
                    }
                    "!$=" => {
                        return Ok(Val::boolean(
                            !left.text()?.eq_ignore_ascii_case(&right.text()?),
                        ))
                    }
                    "," | "@" | "SPC" | "TAB" | "NL" => {
                        let sep = match *op {
                            "," => ",",
                            "SPC" => " ",
                            "TAB" => "\t",
                            "NL" => "\n",
                            _ => "",
                        };
                        let s = left.text()? + sep + &right.text()?;
                        if s.len() > 4096 {
                            return Err("string limit exceeded".into());
                        }
                        return Ok(Val::Text(s));
                    }
                    _ => {}
                }
                if matches!(*op, "|" | "&" | "<<" | ">>") {
                    let (a, b) = (left.bits()?, right.bits()?);
                    let bits = match *op {
                        "|" => a | b,
                        "&" => a & b,
                        "<<" => a.checked_shl(b as u32).ok_or("invalid left shift")?,
                        _ => a.checked_shr(b as u32).ok_or("invalid right shift")?,
                    };
                    return Ok(Val::mask(bits));
                }
                if !matches!(*op, "==" | "!=" | "<" | ">" | "<=" | ">=") {
                    return arithmetic(op, left, right);
                }
                let scalar = |v: &Val| match v {
                    Val::Mask(n) => Ok(*n as f64),
                    _ => v.comparison_number().map(f64::from),
                };
                let (a, b) = (scalar(&left)?, scalar(&right)?);
                match *op {
                    "<" => Ok(Val::boolean(a < b)),
                    ">" => Ok(Val::boolean(a > b)),
                    "<=" => Ok(Val::boolean(a <= b)),
                    ">=" => Ok(Val::boolean(a >= b)),
                    "==" => Ok(Val::boolean(a == b)),
                    "!=" => Ok(Val::boolean(a != b)),
                    _ => unreachable!(),
                }
            }
        }
    }
}
fn arithmetic(op: &str, left: Val, right: Val) -> Result<Val, String> {
    let numeric = |v: Val| match v {
        Val::Text(s) if s.trim().is_empty() => Ok(0.),
        _ => v.number(),
    };
    let (a, b) = (numeric(left)?, numeric(right)?);
    let n = match op {
        "+" => a + b,
        "-" => a - b,
        "*" => a * b,
        "/" => a / b,
        _ => return Err(format!("unsupported operator {op}")),
    };
    if !n.is_finite() {
        return Err("non-finite result".into());
    }
    Ok(Val::Num(n))
}

// Torque's axis-angle convention is clockwise. Return right, forward and up.
pub(crate) fn basis(axis: V, angle: f32) -> Result<[V; 3], String> {
    let length = axis.length();
    let axes = [V(1., 0., 0.), V(0., 1., 0.), V(0., 0., 1.)];
    if angle == 0. {
        return Ok(axes);
    }
    if !angle.is_finite() || !length.is_finite() || length < 1e-6 {
        return Err("invalid rotation".into());
    }
    let axis = axis * (1. / length);
    let (sin, cos) = angle.sin_cos();
    Ok(axes.map(|v| v * cos + v.cross(axis) * sin + axis * (v.dot(axis) * (1. - cos))))
}
// TR2 throwObject uses playerVel and newVel before assigning them.
// Limit the unset-local conversion to script math, keeping native arguments strict.
fn vector_operand(v: &Val) -> Result<V, String> {
    if matches!(v, Val::Empty) {
        Ok(V::default())
    } else {
        as_vector(v)
    }
}
// VectorDist also accepts the position portion of a Torque transform.
pub(super) fn position_operand(value: &Val) -> Result<V, String> {
    if let Val::Text(s) = value {
        if let Ok([x, y, z, _, _, _, _]) = crate::interior::vector(s) {
            return Ok(V(x, y, z));
        }
    }
    vector_operand(value)
}
pub(crate) fn as_vector(value: &Val) -> Result<V, String> {
    if let Val::Vector(v) = value {
        return Ok(*v);
    }
    let [x, y, z] = crate::interior::vector(&value.text()?).map_err(|_| "invalid vector")?;
    Ok(V(x, y, z))
}
pub(crate) fn vector_text(V(x, y, z): V) -> Val {
    Val::Text(format!("{x} {y} {z}"))
}
fn words(s: &str, start: f32, end: f32) -> Result<Val, String> {
    if !(0. ..=65535.).contains(&start)
        || !(start..=65535.).contains(&end)
        || start.fract() != 0.
        || end.fract() != 0.
    {
        return Err("invalid word range".into());
    }
    Ok(Val::Text(
        s.split_whitespace()
            .skip(start as usize)
            .take((end - start) as usize + 1)
            .collect::<Vec<_>>()
            .join(" "),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn define(defs: &mut Definitions, name: &str, source: &str) {
        defs.functions.insert(
            name.into(),
            super::super::lex(source)
                .unwrap()
                .into_iter()
                .map(str::to_owned)
                .collect(),
        );
    }

    #[test]
    fn vehicle_overrides_reach_vehicle_and_shape_base_callbacks() {
        let mut defs = Definitions::default();
        defs.survey
            .add("test", b"datablock WheeledVehicleData(Truck){};")
            .unwrap();
        defs.callbacks("function Truck::run(%data){return Parent::run(%data)+1;} function VehicleData::run(%data){return %data.protect()*2;} function ShapeBaseData::protect(%data){return 3;}").unwrap();
        let code = Program::datablock(&defs, 7, "Truck", "run").unwrap();
        assert_eq!(
            code.run(&mut (), &mut Fields::default(), &[Val::Object(7)])
                .unwrap(),
            Some(Val::Num(7.))
        );
    }

    #[test]
    fn turrets_inherit_static_shape_damage_and_shape_base_callbacks() {
        let mut defs = Definitions::default();
        defs.survey
            .add("test", b"datablock TurretData(Device){};")
            .unwrap();
        defs.callbacks("function TurretData::run(%data){return Parent::run(%data)+1;} function StaticShapeData::run(%data){return Parent::run(%data)*2;} function ShapeBaseData::run(%data){return 3;}").unwrap();
        let code = Program::datablock(&defs, 7, "Device", "run").unwrap();
        assert_eq!(
            code.run(&mut (), &mut Fields::default(), &[Val::Object(7)])
                .unwrap(),
            Some(Val::Num(7.))
        );
    }
    #[test]
    fn inherited_methods_use_lexical_parent_and_dynamic_receiver() {
        let mut defs = Definitions::default();
        defs.survey
            .add("test", b"datablock StaticShapeData(Unit){className=Kind;};")
            .unwrap();
        defs.callbacks(
            r#"
            function Unit::run(%this,%n){return Parent::run(%this,%n+1);}
            function Kind::run(%this,%n){return Parent::run(%this,%n*2);}
            function ShapeBaseData::run(%this,%n){
                %this.value=%n;
                return %this.offset(1)+identity(%this).offset(2);
            }
            function identity(%obj){return %obj;}
            function Kind::offset(%this,%v){return 1000;}
            function Unit::offset(%this,%v){return %this.value+%v;}
        "#,
        )
        .unwrap();
        let code = Program::datablock(&defs, 7, "UNIT", "Run").unwrap();
        let mut fields = Fields::default();
        assert_eq!(
            code.run(&mut (), &mut fields, &[Val::Object(7), Val::Num(3.)])
                .unwrap(),
            Some(Val::Num(19.))
        );
        assert_eq!(fields.get(7, "value"), Some(&Val::Num(8.)));
    }
    #[test]
    fn assignments_in_conditions_store_comparisons_and_return_the_result() {
        let code = Program::test(
            r#"(){
            %i=-1; %hits=0;
            if(%weaps[%i++]=3>0) %hits++;
            if(%weaps[%i++]=0>0) %hits++;
            %a=%b=%hits+=2;
            return %weaps[0] TAB %weaps[1] TAB %hits TAB %a TAB %b;
        }"#,
        );
        assert_eq!(
            code.run(&mut (), &mut Fields::default(), &[]).unwrap(),
            Some(Val::Text("1\t0\t3\t3\t3".into()))
        );
    }

    #[test]
    fn updates_return_the_new_value_and_resolve_targets_once() {
        let mut defs = Definitions::default();
        defs.callbacks(
            r#"
            function pick(%obj){ %obj.calls++; return %obj; }
            function run(%obj){
                %i=-1;
                %a[%i++]=4;
                %a[%i++]=8;
                %v=%a[%i--]++ * 2;
                $slot=0;
                pick(%obj).n[$slot++]=%v;
                %saved=pick(%obj).n[$slot]--;
                if(false && %i++) return -1;
                return %i TAB %a[0] TAB %a[1] TAB %saved TAB $slot TAB %obj.calls;
            }
        "#,
        )
        .unwrap();
        let mut fields = Fields::default();
        fields.put(7, "calls", Val::Num(0.));
        let value = Program::load(&defs, "run")
            .unwrap()
            .run(&mut (), &mut fields, &[Val::Object(7)])
            .unwrap();
        assert_eq!(value, Some(Val::Text("0\t5\t8\t9\t1\t2".into())));
        assert_eq!(fields.get(7, "n[1]"), Some(&Val::Num(9.)));
        for source in ["(){1++;}", "(){foo()--;}", "(){(%x+2)++;}", "(){%x++++;}"] {
            assert!(
                Function::parse(&super::super::lex(source).unwrap()).is_err(),
                "{source}"
            );
        }
    }

    #[test]
    fn masks_preserve_signed_bits_and_distinguish_logical_operators() {
        let eval = |source: &str| Program::test(source).run(&mut (), &mut Fields::default(), &[]);
        assert_eq!(eval("(){return 0xffffffff;}").unwrap(), Some(Val::Num(-1.)));
        assert_eq!(
            eval("(){return 0X2 | 0x5 & 0x1;}").unwrap(),
            Some(Val::Num(3.))
        );
        assert_eq!(
            eval("(){return (0xfffffffe & 3) && (0x4 | 2) == 6;}").unwrap(),
            Some(Val::Num(1.))
        );
        assert_eq!(
            eval("(){return (0x40000000 | 1) == 0x40000001;}").unwrap(),
            Some(Val::Num(1.))
        );
        assert_eq!(
            eval("(){return 0x40000001 & 1;}").unwrap(),
            Some(Val::Num(1.))
        );
        assert_eq!(eval("(){return 1 << 2 + 1;}").unwrap(), Some(Val::Num(8.)));
        assert_eq!(
            eval("(){return (1 << 31) >> 31;}").unwrap(),
            Some(Val::Num(-1.))
        );
        assert!(eval("(){return 1 << 32;}").is_err());
        assert!(eval("(){return 1 >> -1;}").is_err());
        for i in 0..32 {
            let script = format!("(){{%team=1 << {i};return ~%team;}}");
            assert_eq!(
                eval(&script).unwrap().unwrap().bits().unwrap(),
                !(1i32 << i)
            );
        }
        assert!(eval("(){return 2147483648 & 1;}")
            .unwrap_err()
            .contains("range"));
        for n in ["0x", "0x100000000"] {
            let source = format!("(){{return {n};}}");
            assert!(Function::parse(&super::super::lex(&source).unwrap()).is_err());
        }
    }

    #[test]
    fn named_and_datablock_methods_share_fields_but_resolve_by_receiver() {
        let mut defs = Definitions::default();
        defs.survey
            .add("test", b"datablock StaticShapeData(Unit){className=Kind;};")
            .unwrap();
        defs.callbacks(
            r#"
            function run(%unit){
                Game.unit=%unit;
                %game=GAME;
                %game.count=1;
                return game.score()+Game.unit.score()+%game.score();
            }
            function Mode::score(%self){
                %self.count=%self.count+1;
                return %self.count;
            }
            function Unit::score(%self){return Parent::score(%self)+10;}
            function Kind::score(%self){return Game.count;}
            function repeat(){Game.work();Game.work();}
            function once(){Game.work();}
            function Mode::work(%self){%i=0;while(%i<600){%i=%i+1;}}
        "#,
        )
        .unwrap();
        let link =
            |name| Program::bound_callback(&defs, 7, "Unit", name, &[("Game", 8, "Mode")]).unwrap();
        let mut fields = Fields::default();
        assert_eq!(
            link("run")
                .run(&mut (), &mut fields, &[Val::Object(7)])
                .unwrap(),
            Some(Val::Num(17.))
        );
        assert_eq!(fields.get(8, "count"), Some(&Val::Num(3.)));
        link("once").run(&mut (), &mut fields, &[]).unwrap();
        let error = link("repeat").run(&mut (), &mut fields, &[]).unwrap_err();
        assert!(error.contains("instruction limit"), "{error}");
        assert!(Program::bound_callback(&defs, 7, "Unit", "run", &[("Game", 7, "Mode")]).is_err());
    }

    #[test]
    fn dispatch_rejects_missing_parents_and_bounds_recursive_methods() {
        let mut defs = Definitions::default();
        defs.survey
            .add("test", b"datablock ShapeBaseImageData(Unit){};")
            .unwrap();
        defs.callbacks("function Unit::run(%this){return Parent::run(%this);} function Unit::loop(%this){return %this.loop();}").unwrap();
        for (method, error) in [("run", "unresolved parent::run"), ("loop", "depth")] {
            let code = Program::datablock(&defs, 7, "Unit", method).unwrap();
            let err = code
                .run(&mut (), &mut Fields::default(), &[Val::Object(7)])
                .unwrap_err();
            assert!(err.contains(error), "{err}");
        }
    }
    #[test]
    fn helper_calls_isolate_locals_and_share_object_fields() {
        let mut defs = Definitions::default();
        define(&mut defs,"root","(%obj){%n=7; if (update(%obj,2) && (true || unknown())) return %obj.count[%n]+%n; return 0;}");
        define(
            &mut defs,
            "update",
            "(%other,%n){%i=7; %other.COUNT[%i]=twice(%n);return true;}",
        );
        define(&mut defs, "twice", "(%arg){return %arg*2;}");
        define(&mut defs, "unrelated", "(){while(true)unsupported();}");
        let code = Program::load(&defs, "Root").unwrap();
        let mut fields = Fields::default();
        assert_eq!(
            code.run(&mut (), &mut fields, &[Val::Object(4)]).unwrap(),
            Some(Val::Num(11.))
        );
        assert_eq!(fields.get(4, "count[7]"), Some(&Val::Num(4.)));
        assert_eq!(fields.get(5, "count[7]"), None);
    }

    #[test]
    fn script_arguments_and_collision_masks() {
        let mut defs = Definitions::default();
        defs.callbacks(
            r#"
            function query(%a,%b) { return combine(%a | %b | 8,1,2) + combine(3); }
            function combine(%bits,%optional) { return %bits + %optional; }
        "#,
        )
        .unwrap();
        let code = Program::load(&defs, "query").unwrap();
        let mut fields = Fields::default();
        assert_eq!(
            code.run(&mut (), &mut fields, &[Val::Num(3.), Val::Num(2.)])
                .unwrap(),
            Some(Val::Num(15.))
        );
        assert!(code
            .run(&mut (), &mut fields, &[])
            .unwrap_err()
            .contains("arguments"));
    }
    #[test]
    fn ray_words_preserve_the_receiver_and_cosine_uses_radians() {
        let ray = Val::Ray(17, V(1., -2., 3.), V(0., 0., 1.));
        for (src, expected) in [
            ("(%r){return getWord(%r,0);}", Val::Object(17)),
            ("(%r){return getWord(%r,2);}", Val::Text("-2".into())),
            ("(%r){return mCos(1.05);}", Val::Num(1.05_f32.cos())),
        ] {
            assert_eq!(
                Program::test(src)
                    .run(&mut (), &mut Fields::default(), std::slice::from_ref(&ray))
                    .unwrap(),
                Some(expected)
            );
        }
    }
    #[test]
    fn station_basis_and_translation_are_clockwise() {
        let code = Program::test(
            r#"(){
            %axes=VectorOrthoBasis("0 0 1 1.57079633");
            %shift=VectorScale(getWords(%axes,3,5),-0.25);
            return VectorAdd("4 5 6", %shift);
        }"#,
        );
        let value = code
            .run(&mut (), &mut Fields::default(), &[])
            .unwrap()
            .unwrap();
        assert!((as_vector(&value).unwrap() - V(3.75, 5., 6.)).length() < 1e-5);
        assert!(basis(V::default(), 1.).is_err());
    }
    #[test]
    fn calls_are_bounded_and_unavailable_operations_fail() {
        for (source, error) in [
            ("(){return test();}", "depth"),
            ("(){return 1/0;}", "non-finite"),
            ("(){return mystery();}", "mystery"),
            ("(){return %missing.value();}", "receiver"),
            ("(){return test()+test();}", "depth"),
        ] {
            let code = Program::test(source);
            let message = code.run(&mut (), &mut Fields::default(), &[]).unwrap_err();
            assert!(message.contains(error), "{message}");
        }
    }

    #[test]
    fn scalar_fields_and_hud_overflow_round_trip() {
        let code = Program::test(
            r#"(%s){
 %list=%s TAB 7;
 return getFieldCount(7) TAB getField(7,0) TAB strlen(%list) TAB (getSubStr(%list,0,255) @ getSubStr(%list,255,512));
 }"#,
        );
        let text = "abc".repeat(100);
        assert_eq!(
            code.run(&mut (), &mut Fields::default(), &[Val::Text(text.clone())])
                .unwrap(),
            Some(Val::Text(format!("1\t7\t302\t{text}\t7")))
        );
    }

    #[test]
    fn globals_and_indices_share_writes_only_inside_the_supplied_state() {
        let mut defs = Definitions::default();
        defs.globals
            .insert("$demo::calls".into(), super::super::Value::Number(0.));
        define(&mut defs, "index", "(){$Demo::Calls++;return 2;}");
        define(
            &mut defs,
            "root",
            r#"(){
            %values[1+1]=3;
            %values[index()]*=2;
            $demo::items["A.B"]=%values[2];
            return $demo::calls + $Demo::Items["a.b"];
        }"#,
        );
        let code = Program::load(&defs, "root").unwrap();
        let run = |state: &mut Fields| code.run(&mut (), state, &[]).unwrap();
        let mut state = Fields::default();
        assert_eq!(run(&mut state), Some(Val::Num(7.)));
        assert_eq!(run(&mut state), Some(Val::Num(8.)));
        assert_eq!(run(&mut Fields::default()), Some(Val::Num(7.)));
    }

    #[test]
    fn loops_handle_nested_break_continue_return_and_empty_bodies() {
        let code = Program::test(
            r#"(){
            %sum=-1;
            for(%i=0;%i<6;%i++){
                if(%i==1) continue;
                %j=3;
                while(%j>0){
                    %j--;
                    if(%j==0)break;
                    %sum+=%i;
                }
                if(%i>=3)return %sum SPC "done";
            }
            return "missed";
        }"#,
        );
        assert_eq!(
            code.run(&mut (), &mut Fields::default(), &[]).unwrap(),
            Some(Val::Text("9 done".into()))
        );
        for source in ["(){while(true){}}", "(){for(;;){continue;}}"] {
            assert!(Program::test(source)
                .run(&mut (), &mut Fields::default(), &[])
                .unwrap_err()
                .contains("instruction limit"));
        }
    }

    #[test]
    fn switches_execute_only_the_matching_case() {
        let code = Program::test(
            r#"(%n,%name){
            switch$(%name){case "Disc" or "Plasma": %n+=1; case "Laser": unknown(); default: %n=0;}
            switch(%n){case 5 OR 3:return "ok";default:return "other";}
        }"#,
        );
        let run = |name: &str| {
            code.run(
                &mut (),
                &mut Fields::default(),
                &[Val::Num(2.), Val::Text(name.into())],
            )
            .unwrap()
        };
        assert_eq!(run("PLASMA"), Some(Val::Text("ok".into())));
        assert_eq!(run("disc"), Some(Val::Text("ok".into())));
        assert_eq!(run("x"), Some(Val::Text("other".into())));
    }

    #[test]
    fn matrix_vector_ignores_translation() {
        let p = Program::test(r#"(){return MatrixMulVector("10 20 30 0 0 1 1.5707963","2 0 3");}"#);
        let v = p
            .run(&mut (), &mut Fields::default(), &[])
            .unwrap()
            .unwrap();
        assert!((as_vector(&v).unwrap() - V(0., -2., 3.)).length() < 1e-5);
    }

    #[test]
    fn matrix_point_rotates_before_translation() {
        let program =
            Program::test(r#"(){return MatrixMulPoint("10 20 30 0 0 1 1.5707963","2 0 3");}"#);
        let point = program
            .run(&mut (), &mut Fields::default(), &[])
            .unwrap()
            .unwrap();
        assert!((as_vector(&point).unwrap() - V(10., 18., 33.)).length() < 1e-5);
    }

    #[test]
    fn unset_locals_are_empty_but_unknown_globals_still_need_bindings() {
        let run = |source| Program::test(source).run(&mut (), &mut Fields::default(), &[]);
        assert_eq!(run("(){return %unset;}").unwrap(), Some(Val::Empty));
        assert_eq!(run("(){return %unset.rate[1];}").unwrap(), Some(Val::Empty));
        assert!(run("(){return %unset.rate();}").is_err());
        assert_eq!(
            run("(){%n=%unset[2]+3;return %n;}").unwrap(),
            Some(Val::Num(3.))
        );
        assert!(run("(){return $missing;}").is_err());
    }

    #[test]
    fn setword_preserves_the_other_components() {
        let p = Program::test("(%s,%i){return setWord(%s,%i,0);}");
        let run = |i| {
            p.run(
                &mut (),
                &mut Fields::default(),
                &[Val::Text("1 -2 3".into()), Val::Num(i)],
            )
        };
        assert_eq!(run(2.).unwrap(), Some(Val::Text("1 -2 0".into())));
        assert!(run(-1.).is_err());
        assert!(run(0.5).is_err());
    }
    #[test]
    fn constructor_indices_use_callback_locals_and_expression_order() {
        struct Host;
        impl Native for Host {
            fn create(&mut self, _: Val, fields: BTreeMap<&str, Val>) -> Result<Val, String> {
                assert_eq!(fields["threshold[1]"], Val::Num(3.));
                assert_eq!(fields["entry[2,1]"], Val::Num(2.));
                Ok(Val::Object(40))
            }
        }
        let p = Program::test(
            "(){%i=1; return new ScriptObject(){threshold[%i]=3; entry[%i++,1]=%i;};}",
        );
        assert_eq!(
            p.run(&mut Host, &mut Fields::default(), &[]).unwrap(),
            Some(Val::Object(40))
        );
    }
    #[test]
    fn native_vector_word_access_matches_text() {
        let p = Program::test(r#"(%v){return getWord(%v,2) SPC getWords(%v,0,1);}"#);
        for v in [Val::Vector(V(-3., 4., 0.5)), Val::Text("-3 4 0.5".into())] {
            assert_eq!(
                p.run(&mut (), &mut Fields::default(), &[v]).unwrap(),
                Some(Val::Text("0.5 -3 4".into()))
            );
        }
    }
    #[test]
    fn vector_length_zero_fills_missing_components() {
        let p = Program::test(r#"(%v){ return VectorLen(%v > 2) SPC VectorLen(%v); }"#);
        for (value, expected) in [(Val::Text("3 4".into()), "1 5"), (Val::Num(-3.), "0 3")] {
            assert_eq!(
                p.run(&mut (), &mut Fields::default(), &[value]).unwrap(),
                Some(Val::Text(expected.into()))
            );
        }
    }
    #[test]
    fn bonus_math_accepts_missing_fields_and_native_vectors() {
        let p = Program::test(
            r#"(%v){%empty="";return mCeil(mAbs(-2.1))+VectorLen(%v)+VectorLen(%empty.velocity);}"#,
        );
        assert_eq!(
            p.run(
                &mut (),
                &mut Fields::default(),
                &[Val::Vector(V(3., 4., 0.))]
            )
            .unwrap(),
            Some(Val::Num(8.))
        );
    }
    #[test]
    fn transform_distance_and_unset_eye_direction() {
        let p = Program::test(
            r#"(){return VectorDist("1 2 3 0 0 1 0","4 6 3")+VectorDot("0 0 1",%unset);}"#,
        );
        assert_eq!(
            p.run(&mut (), &mut Fields::default(), &[]).unwrap(),
            Some(Val::Num(5.))
        );
    }
    #[test]
    fn unset_throw_vectors_have_zero_length() {
        let p = Program::test("(){return VectorAdd(VectorNormalize(%unset),%other);}");
        let v = p
            .run(&mut (), &mut Fields::default(), &[])
            .unwrap()
            .unwrap();
        assert_eq!(as_vector(&v).unwrap(), V::default());
        assert!(as_vector(&Val::Empty).is_err());
        assert!(vector_operand(&Val::Text("invalid".into())).is_err());
    }
    #[test]
    fn empty_dropper_compares_as_zero() {
        let p = Program::test("(%player,%dropper){ return %player != %dropper && %dropper == 0; }");
        assert_eq!(
            p.run(
                &mut (),
                &mut Fields::default(),
                &[Val::Object(2), Val::Text(String::new())]
            )
            .unwrap(),
            Some(Val::Num(1.))
        );
    }
    #[test]
    fn unset_receiver_does_not_create_a_phantom_object() {
        let p = Program::test("(){%v.score=(%n=4);%v.count++;return %n+%v.score;}");
        let mut f = Fields::default();
        assert_eq!(p.run(&mut (), &mut f, &[]).unwrap(), Some(Val::Num(4.)));
        assert!(f.objects.is_empty());
    }
    #[test]
    fn empty_score_counts_are_zero_in_arithmetic() {
        let p = Program::test(r#"(){%count="";%count+=1;return %count + "";}"#);
        assert_eq!(
            p.run(&mut (), &mut Fields::default(), &[]).unwrap(),
            Some(Val::Num(1.))
        );
        assert!(Val::Text(String::new()).number().is_err());
    }
    #[test]
    fn transform_numeric_comparison_preserves_the_full_value() {
        let p = Program::test("(%t){if(%t == -1) return 0; if(%t > 2) return %t;}");
        let value = Val::Text("12 9 22 0 0 1 0".into());
        assert!(value.number().is_err());
        assert_eq!(
            p.run(
                &mut (),
                &mut Fields::default(),
                std::slice::from_ref(&value)
            )
            .unwrap(),
            Some(value)
        );
        assert_eq!(
            p.run(&mut (), &mut Fields::default(), &[Val::Num(-1.)])
                .unwrap(),
            Some(Val::Num(0.))
        );
        assert!(Val::Text("nan 1".into()).comparison_number().is_err());
    }
    #[test]
    fn instruction_budget_is_shared_across_frames() {
        let code = Program::test("(%n){if(%n<=0)return 1;return test(%n-1)+test(%n-1);}");
        let run = |n| code.run(&mut (), &mut Fields::default(), &[Val::Num(n)]);
        assert_eq!(run(4.).unwrap(), Some(Val::Num(16.)));
        assert!(run(10.).unwrap_err().contains("instruction limit"));
    }
}
