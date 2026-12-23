//! Weapon image state tables. Resolve names once at load, then follow indices
//! in simulation time. Scripted images can change their loaded flag on entry.
use crate::{
    combat::{EMPTY, FIRE, RELOAD, SPIN_DOWN, SPIN_UP},
    script::{Survey, Value},
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Spin {
    #[default]
    Hold,
    Stop,
    Up,
    Full,
    Down,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Sequence {
    #[default]
    Other,
    Activated,
    DiscSpin,
    Fire,
    Reload,
    Recoil,
}
#[derive(Clone, Copy, Debug, Default)]
struct Node {
    sound: u32,
    sequence: Sequence,
    duration: f32,
    timeout: Option<usize>,
    ammo: [Option<usize>; 2],
    trigger: [Option<usize>; 2],
    wet: [Option<usize>; 2],
    target: [Option<usize>; 2],
    loaded: [Option<usize>; 2],
    drain: f32,
    script: Option<usize>,
    wait: bool,
    allow_change: bool,
    spin: Spin,
    event: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    Projectile,
    Seeker,
    Scripted,
    // The pack owns its trigger until a callback or a new toggle changes it.
    Latched,
}
#[derive(Debug)]
pub(crate) struct Graph {
    mode: Mode,
    pub name: String,
    nodes: Vec<Node>,
    ready: usize,
    fire_slot: Option<usize>,
    pub random_flash: bool,
    pub cycle: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Cursor {
    pub pending_sound: u32,
    node: usize,
    pub wet: bool,
    pub locked: bool,
    left: f64,
    pub spin: f32,
    pub spin_time: f64,
    pub loop_time: f64,
}

impl Graph {
    pub fn read(
        s: &Survey,
        image: &str,
        bind_sound: impl FnMut(&str, u32) -> Result<u32, String>,
    ) -> Result<Self, String> {
        Self::parse(s, image, Mode::Projectile, bind_sound)
    }
    pub fn seeker(
        s: &Survey,
        image: &str,
        bind_sound: impl FnMut(&str, u32) -> Result<u32, String>,
    ) -> Result<Self, String> {
        Self::parse(s, image, Mode::Seeker, bind_sound)
    }
    pub fn current_script(&self, c: Cursor) -> Option<usize> {
        self.nodes[c.node].script
    }
    pub fn sustained(
        s: &Survey,
        image: &str,
        bind_sound: impl FnMut(&str, u32) -> Result<u32, String>,
    ) -> Result<Self, String> {
        Self::parse(s, image, Mode::Scripted, bind_sound)
    }
    #[cfg(test)]
    pub fn scripted(s: &Survey, image: &str) -> Result<Self, String> {
        Self::parse(s, image, Mode::Scripted, |_, _| Ok(0))
    }
    pub fn latched(s: &Survey, image: &str) -> Result<Self, String> {
        Self::parse(s, image, Mode::Latched, |_, _| Ok(0))
    }
    pub fn fire_slot(&self) -> Result<usize, String> {
        self.fire_slot
            .ok_or_else(|| "image has no firing state".into())
    }
    pub(crate) fn fire_sound(&self) -> u32 {
        self.nodes
            .iter()
            .find(|n| n.event == FIRE)
            .map_or(0, |n| n.sound)
    }
    pub fn firing_scripts(&self) -> impl Iterator<Item = usize> + '_ {
        self.nodes
            .iter()
            .filter(|n| n.event == FIRE)
            .filter_map(|n| n.script)
    }
    pub fn scripts(&self) -> impl Iterator<Item = usize> + '_ {
        self.nodes.iter().filter_map(|n| n.script)
    }
    fn parse(
        s: &Survey,
        image: &str,
        mode: Mode,
        mut bind_sound: impl FnMut(&str, u32) -> Result<u32, String>,
    ) -> Result<Self, String> {
        let scripted = !matches!(mode, Mode::Projectile | Mode::Seeker);
        // Derived weapon images can override individual indexed fields. Walk
        // child first so even a single override leaves sibling slots intact.
        let mut fields = BTreeMap::new();
        let mut seen = std::collections::BTreeSet::new();
        let mut next = Some(image);
        while let Some(name) = next {
            let key = name.to_ascii_lowercase();
            if !seen.insert(key.clone()) {
                return Err(format!("inherited state cycle in {image}"));
            }
            let Some([block]) = s.blocks.get(&key).map(Vec::as_slice) else {
                return Err(format!("missing or ambiguous {name}"));
            };
            for (key, value) in &block.fields {
                if key.starts_with("state") {
                    fields.entry(key.as_str()).or_insert(value);
                }
            }
            next = block.parent.as_deref();
        }
        let field = |key: &str, i: usize| fields.get(format!("state{key}[{i}]").as_str()).copied();
        let mut ids = BTreeMap::new();
        let mut slots = Vec::new();
        for i in 0..32 {
            if let Some(v) = field("name", i) {
                let Value::Text(name) = v else {
                    return Err(format!("invalid {image} state name {i}"));
                };
                if name.is_empty() || ids.insert(name.to_ascii_lowercase(), slots.len()).is_some() {
                    return Err(format!("empty or duplicate state {image}.{name}"));
                }
                slots.push(i);
            }
        }
        let id = |name: &str| {
            ids.get(&name.to_ascii_lowercase())
                .copied()
                .ok_or_else(|| format!("unknown state {image}.{name}"))
        };
        let ready = if scripted {
            ids.get("ready").copied().unwrap_or(0)
        } else {
            id("ready")?
        };
        if slots.first() != Some(&0) {
            return Err(format!("missing initial state in {image}"));
        }
        for &key in fields.keys() {
            if let Some((field, index)) = key.split_once('[') {
                let slot = index
                    .strip_suffix(']')
                    .and_then(|s| s.parse::<usize>().ok());
                if !slot.is_some_and(|i| slots.contains(&i)) {
                    return Err(format!("invalid state index {image}.{key}"));
                }
                if let Some(event) = field.strip_prefix("statetransitionon") {
                    if !matches!(
                        event,
                        "timeout"
                            | "ammo"
                            | "noammo"
                            | "loaded"
                            | "notloaded"
                            | "triggerdown"
                            | "triggerup"
                            | "wet"
                            | "notwet"
                            | "target"
                            | "notarget"
                    ) {
                        return Err(format!("unsupported transition {image}.{key}"));
                    }
                }
            }
        }
        let mut nodes = Vec::new();
        let mut fire = None;
        let mut random_flash = false;
        for (idx, &i) in slots.iter().enumerate() {
            let err = |key: &str| format!("invalid {image}.state{key}[{i}]");
            let flag = |key: &str, default: bool| match field(key, i) {
                None => Ok(default),
                Some(Value::Symbol(v)) if v.eq_ignore_ascii_case("true") => Ok(true),
                Some(Value::Symbol(v)) if v.eq_ignore_ascii_case("false") => Ok(false),
                Some(Value::Number(0.)) => Ok(false),
                Some(Value::Number(1.)) => Ok(true),
                _ => Err(err(key)),
            };
            let edge = |key: &str| match field(&format!("transitionon{key}"), i) {
                None => Ok(None),
                Some(Value::Text(name)) => id(name).map(Some),
                _ => Err(err(key)),
            };
            let duration = match field("timeoutvalue", i) {
                None => 0.,
                Some(Value::Number(n)) if (0.001..=3600.).contains(n) => *n as f32,
                _ => return Err(err("timeoutvalue")),
            };
            let timeout = edge("timeout")?;
            if duration > 0. && timeout.is_none() {
                return Err(err("transitionontimeout"));
            }
            let spin = match field("spinthread", i) {
                None => Spin::Hold,
                Some(Value::Symbol(v)) => match v.to_ascii_lowercase().as_str() {
                    "stop" => Spin::Stop,
                    "spinup" => Spin::Up,
                    "spindown" => Spin::Down,
                    "fullspeed" => Spin::Full,
                    _ => return Err(err("spinthread")),
                },
                _ => return Err(err("spinthread")),
            };
            if matches!(spin, Spin::Up | Spin::Down) && duration == 0. {
                return Err(err("timeoutvalue"));
            }
            let drain = match field("energydrain", i) {
                None => 0.,
                Some(Value::Number(v)) if scripted && (0.0..=f32::MAX as f64).contains(v) => {
                    *v as f32
                }
                _ => return Err(err("energydrain")),
            };
            let script = match field("script", i) {
                None => None,
                Some(Value::Text(_)) => Some(i),
                _ => return Err(err("script")),
            };
            let event = if flag("fire", false)? {
                random_flash = flag("sequencerandomflash", false)?;
                // A scripted image can fire several times per trigger cycle.
                // Single-shot consumers still require a unique fire slot.
                if (!scripted && fire.is_some())
                    || (!scripted && duration == 0.)
                    || !matches!(field("script", i), Some(Value::Text(_)))
                {
                    return Err(err("fire"));
                }
                fire.get_or_insert(idx);
                FIRE
            } else if mode == Mode::Seeker && script.is_some() {
                // WetFire has an entry callback but no stateFire flag.
                FIRE
            } else if !scripted && script.is_some() {
                return Err(err("script"));
            } else if Some(&idx) == ids.get("dryfire") {
                EMPTY
            } else if Some(&idx) == ids.get("reload") {
                RELOAD
            } else {
                match spin {
                    Spin::Up => SPIN_UP,
                    Spin::Down => SPIN_DOWN,
                    _ => 0,
                }
            };
            let sound = match field("sound", i) {
                Some(Value::Symbol(name)) => bind_sound(name, event)?,
                None => 0,
                _ => return Err(err("sound")),
            };
            nodes.push(Node {
                sound,
                sequence: match field("sequence", i) {
                    Some(Value::Text(s)) if s.eq_ignore_ascii_case("DiscSpin") => {
                        Sequence::DiscSpin
                    }
                    Some(Value::Text(s)) if s.eq_ignore_ascii_case("Activated") => {
                        Sequence::Activated
                    }
                    Some(Value::Text(s)) if s.eq_ignore_ascii_case("Fire") => Sequence::Fire,
                    Some(Value::Text(s)) if s.eq_ignore_ascii_case("Reload") => Sequence::Reload,
                    Some(Value::Text(s)) if s.eq_ignore_ascii_case("Recoil") => Sequence::Recoil,
                    _ => Sequence::Other,
                },
                duration,
                timeout,
                ammo: [edge("noammo")?, edge("ammo")?],
                wet: [edge("notwet")?, edge("wet")?],
                target: [edge("notarget")?, edge("target")?],
                trigger: [edge("triggerup")?, edge("triggerdown")?],
                loaded: [edge("notloaded")?, edge("loaded")?],
                drain,
                script,
                // Provisional engine defaults for fields omitted by the scripts.
                wait: flag("waitfortimeout", !scripted)?,
                allow_change: flag("allowimagechange", true)?,
                spin,
                event,
            });
        }
        let cycle = if let Some(i) = fire {
            let reload = nodes[i].timeout.filter(|&j| nodes[j].event == RELOAD);
            nodes[i].duration + reload.map_or(0., |j| nodes[j].duration)
        } else if scripted {
            0.
        } else {
            return Err(format!("no firing state in {image}"));
        };
        let graph = Self {
            mode,
            name: image.into(),
            nodes,
            ready,
            fire_slot: fire.map(|i| slots[i]),
            random_flash,
            cycle,
        };
        // Reject instantaneous cycles for all supported input combinations.
        for ammo in [false, true] {
            for loaded in [false, true] {
                for down in [false, true] {
                    for (wet, locked) in
                        [(false, false), (false, true), (true, false), (true, true)]
                    {
                        for start in 0..graph.nodes.len() {
                            let mut seen = 0u32;
                            let mut next = Some(start);
                            while let Some(j) = next {
                                if seen & (1 << j) != 0 {
                                    return Err(format!("instantaneous state cycle in {image}"));
                                }
                                seen |= 1 << j;
                                let n = graph.nodes[j];
                                // A latched callback can change the input that
                                // closes a cycle. Check those paths at runtime.
                                next = if (n.wait && n.duration > 0.)
                                    || (mode == Mode::Latched && n.script.is_some())
                                {
                                    None
                                } else {
                                    n.condition(ammo, loaded, down, wet, locked)
                                        .or(if n.duration == 0. { n.timeout } else { None })
                                        .filter(|&k| !scripted || k != j || n.timeout.is_some())
                                };
                            }
                        }
                    }
                }
            }
        }
        Ok(graph)
    }
    pub fn start(&self, equipped: bool) -> Cursor {
        let node = if equipped { self.ready } else { 0 };
        Cursor {
            node,
            pending_sound: 0,
            wet: false,
            locked: false,
            left: self.nodes[node].duration as f64,
            spin: 0.,
            spin_time: 0.,
            loop_time: 0.,
        }
    }
    pub fn sound(&self, c: Cursor) -> u32 {
        self.nodes[c.node].sound
    }
    pub fn can_change(&self, c: Cursor) -> bool {
        self.nodes[c.node].allow_change
    }
    pub fn sequence(&self, c: Cursor) -> (Sequence, f32) {
        let node = self.nodes[c.node];
        if node.duration <= 0. {
            return (node.sequence, 0.);
        }
        (
            node.sequence,
            (1. - c.left as f32 / node.duration).clamp(0., 1.),
        )
    }
    pub fn cooldown(&self, c: Cursor) -> f32 {
        let node = self.nodes[c.node];
        match node.event {
            FIRE => c.left as f32 + (self.cycle - node.duration),
            RELOAD => c.left as f32,
            _ => 0.,
        }
    }
    pub fn advance(&self, c: &mut Cursor, dt: f32, ammo: bool, down: bool, pending: bool) -> u32 {
        let mut budget = dt as f64;
        let mut events = 0;
        for _ in 0..64 {
            if pending && self.can_change(*c) {
                break;
            }
            let Some((event, _)) = self.transition(c, &mut budget, ammo, ammo, down) else {
                break;
            };
            events |= event;
            if event == FIRE {
                break;
            }
        }
        self.finish(c, budget);
        events
    }

    // Latched energy packs see no-ammo immediately when this step's
    // drain crosses minEnergy, even if no simulation time remains.
    pub fn advance_energy(
        &self,
        c: &mut Cursor,
        dt: f32,
        energy: f32,
        minimum: f32,
        down: bool,
        mut enter: impl FnMut(usize) -> Result<bool, String>,
    ) -> Result<f32, String> {
        let mut trigger = down;
        let mut run = |time, ammo| {
            let input = trigger;
            self.advance_scripted(c, time, ammo, false, input, |slot| {
                trigger = enter(slot)?;
                Ok((false, trigger))
            })
        };
        let available = energy >= minimum;
        let remaining = (energy - run(dt, available)?).max(0.);
        if available && remaining < minimum {
            run(0., false)?;
        }
        Ok(remaining)
    }

    // Run the entry callback before evaluating the new state's conditions.
    // A callback may change the loaded flag or release the trigger.
    pub fn advance_scripted(
        &self,
        c: &mut Cursor,
        dt: f32,
        ammo: bool,
        mut loaded: bool,
        mut down: bool,
        mut enter: impl FnMut(usize) -> Result<(bool, bool), String>,
    ) -> Result<f32, String> {
        let mut budget = dt as f64;
        let mut drain = 0.;
        for _ in 0..64 {
            let before = budget;
            let rate = self.nodes[c.node].drain as f64;
            let transition = self.transition(c, &mut budget, ammo, loaded, down);
            drain += rate * (before - budget);
            let Some((_, script)) = transition else {
                self.finish(c, budget);
                return Ok((drain + rate * budget) as f32);
            };
            if let Some(slot) = script {
                let (new_loaded, trigger) = enter(slot)?;
                loaded = new_loaded;
                if self.mode == Mode::Latched {
                    down = trigger;
                } else if trigger != down {
                    // A held weapon samples the physical trigger next tick.
                    drain += self.nodes[c.node].drain as f64 * budget;
                    self.elapse(c, &mut budget);
                    self.finish(c, budget);
                    return Ok(drain as f32);
                }
            }
        }
        Err("image callback transition limit".into())
    }
    fn transition(
        &self,
        c: &mut Cursor,
        budget: &mut f64,
        ammo: bool,
        loaded: bool,
        down: bool,
    ) -> Option<(u32, Option<usize>)> {
        let n = self.nodes[c.node];
        let mut next = if !n.wait || c.left <= 0. {
            n.condition(ammo, loaded, down, c.wet, c.locked)
        } else {
            None
        };
        if next.is_none() {
            n.timeout?;
            self.elapse(c, budget);
            if c.left > 1e-7 {
                return None;
            }
            next = n
                .condition(ammo, loaded, down, c.wet, c.locked)
                .or(n.timeout);
        }
        let j = next?;
        if j == c.node && n.timeout.is_none() {
            return None;
        }
        let target = self.nodes[j];
        if target.sound != 0 {
            c.pending_sound = target.sound;
        }
        c.loop_time = 0.;
        c.node = j;
        c.left = target.duration as f64;
        match target.spin {
            Spin::Stop => c.spin = 0.,
            Spin::Full => c.spin = 1.,
            _ => {}
        }
        Some((target.event, target.script))
    }
    fn elapse(&self, c: &mut Cursor, budget: &mut f64) {
        let n = self.nodes[c.node];
        let elapsed = c.left.min(*budget);
        c.left -= elapsed;
        *budget -= elapsed;
        let before = c.spin;
        match n.spin {
            Spin::Up => c.spin = (c.spin + elapsed as f32 / n.duration).min(1.),
            Spin::Down => c.spin = (c.spin - elapsed as f32 / n.duration).max(0.),
            _ => {}
        }
        c.spin_time += elapsed * f64::from(before + c.spin) * 0.5;
    }
    fn finish(&self, c: &mut Cursor, budget: f64) {
        if self.nodes[c.node].timeout.is_none() {
            c.loop_time += budget;
        }
        c.spin_time += budget * f64::from(c.spin);
    }
}
impl Node {
    fn condition(
        self,
        ammo: bool,
        loaded: bool,
        down: bool,
        wet: bool,
        locked: bool,
    ) -> Option<usize> {
        self.ammo[ammo as usize]
            .or(self.loaded[loaded as usize])
            .or(self.trigger[down as usize])
            .or(self.wet[wet as usize])
            .or(self.target[locked as usize])
    }
}

#[cfg(test)]
pub(crate) fn fixtures() -> [Graph; 11] {
    // Compact synthetic tables exercise both repeating and reloading images.
    fn table(fire: f32, reload: f32, dry: f32) -> Graph {
        let idle = Node {
            allow_change: true,
            ..Node::default()
        };
        let timed = |duration, timeout| Node {
            duration,
            timeout: Some(timeout),
            wait: true,
            ..Node::default()
        };
        let repeating = reload == 0.;
        let nodes = vec![
            Node {
                allow_change: !repeating,
                ..timed(0.5, 1)
            },
            Node {
                ammo: [Some(4), None],
                trigger: [None, Some(if repeating { 6 } else { 2 })],
                spin: Spin::Stop,
                ..idle
            },
            if repeating {
                Node {
                    event: FIRE,
                    trigger: [Some(7), None],
                    ammo: [Some(8), None],
                    spin: Spin::Full,
                    ..timed(fire, 2)
                }
            } else {
                Node {
                    event: FIRE,
                    ..timed(fire, 3)
                }
            },
            Node {
                event: RELOAD,
                ..timed(reload, 1)
            },
            Node {
                ammo: [None, Some(1)],
                trigger: [None, Some(5)],
                ..idle
            },
            Node {
                event: EMPTY,
                allow_change: true,
                ..timed(dry, 4)
            },
            Node {
                event: SPIN_UP,
                spin: Spin::Up,
                allow_change: true,
                wait: false,
                trigger: [Some(7), None],
                ..timed(0.5, 2)
            },
            Node {
                event: SPIN_DOWN,
                spin: Spin::Down,
                allow_change: true,
                ..timed(1., 1)
            },
            Node {
                event: SPIN_DOWN,
                spin: Spin::Down,
                allow_change: true,
                ..timed(0.5, 4)
            },
        ];
        Graph {
            mode: Mode::Projectile,
            name: "TestWeapon".into(),
            nodes,
            ready: 1,
            fire_slot: Some(2),
            random_flash: repeating,
            cycle: fire + reload,
        }
    }
    [
        table(1.25, 0.5, 1.),
        table(0.15, 0., 0.5),
        table(0.4, 0.5, 1.5),
        table(0.8, 2., 1.5),
        table(0.1, 0.6, 1.5),
        table(0.3, 0., 0.3),
        table(0.5, 0.5, 0.5),
        table(0.5, 0.5, 0.5),
        table(0.5, 2., 1.),
        table(0.4, 2.5, 1.),
        table(0.5, 0., 1.),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_state_inheritance_merges_indexed_fields_and_rejects_cycles() {
        let mut s = Survey::default();
        s.add(
            "test",
            br#"
        datablock ShapeBaseImageData(Base) {
          stateName[0]="Ready"; stateTransitionOnTriggerDown[0]="Fire";
          stateName[4]="Fire"; stateFire[4]=true; stateScript[4]="onFire";
          stateTimeoutValue[4]=0.2; stateTransitionOnTimeout[4]="Ready";
        };
        datablock ShapeBaseImageData(Child):Base {stateTimeoutValue[4]=0.4;};
        datablock ShapeBaseImageData(Loop):Loop {};
        "#,
        )
        .unwrap();
        let child = Graph::read(&s, "Child", |_, _| Ok(0)).unwrap();
        assert_eq!(child.cycle, 0.4);
        assert_eq!(child.fire_slot(), Ok(4));
        assert!(Graph::read(&s, "Loop", |_, _| Ok(0))
            .unwrap_err()
            .contains("cycle"));
    }
    #[test]
    fn sustained_fire_exits_on_energy_loss_and_release() {
        let mut survey = Survey::default();
        survey.add("held",br#"datablock TestImage(Held){
            stateName[0]="Ready";stateTransitionOnNoAmmo[0]="Empty";stateTransitionOnTriggerDown[0]="Fire";
            stateName[1]="Fire";stateScript[1]="begin";stateFire[1]=true;stateEnergyDrain[1]=2;
            stateTransitionOnTriggerUp[1]="Stop";stateTransitionOnNoAmmo[1]="Stop";
            stateName[2]="Stop";stateScript[2]="end";stateTransitionOnTimeout[2]="Ready";
            stateName[3]="Empty";stateTransitionOnAmmo[3]="Ready";
        };"#).unwrap();
        let g = Graph::sustained(&survey, "Held", |_, _| Ok(0)).unwrap();
        let mut cursor = g.start(true);
        let mut calls = Vec::new();
        let mut step = |energy, down| {
            g.advance_energy(&mut cursor, 0.25, energy, 1., down, |i| {
                calls.push(i);
                Ok(down)
            })
            .unwrap()
        };
        assert_eq!(step(2., true), 1.5);
        assert_eq!(step(1.5, true), 1.);
        assert_eq!(step(1., true), 0.5);
        assert_eq!(step(0.5, true), 0.5);
        assert_eq!(step(2., true), 1.5);
        assert_eq!(step(1.5, false), 1.5);
        assert_eq!(calls, [1, 2, 1, 2]);
    }

    #[test]
    fn trigger_only_image_returns_to_idle_and_rejects_timeout_cycles() {
        let parse = |destination: &str| {
            let mut survey = Survey::default();
            survey.add("pack",format!(r#"datablock TestImage(Switch) {{
                stateName[0]="Idle"; stateTransitionOnTriggerDown[0]="On";
                stateName[1]="On"; stateScript[1]="start"; stateTransitionOnTriggerUp[1]="Off";
                stateName[2]="Off"; stateScript[2]="stop"; stateTransitionOnTimeout[2]="{destination}";
            }};"#).as_bytes()).unwrap();
            Graph::scripted(&survey, "Switch")
        };
        assert!(parse("On").unwrap_err().contains("cycle"));
        let graph = parse("Idle").unwrap();
        assert!(graph.fire_slot().is_err());
        let mut c = graph.start(false);
        let mut calls = Vec::new();
        for down in [true, true, false, false, true, false] {
            graph
                .advance_scripted(&mut c, 0., true, false, down, |i| {
                    calls.push(i);
                    Ok((false, down))
                })
                .unwrap();
            assert_eq!(c.node, usize::from(down));
        }
        assert_eq!(calls, [1, 2, 1, 2]);
    }

    #[test]
    fn paired_scripted_fire_survives_trigger_release() {
        let mut survey = crate::script::Survey::default();
        survey
            .add(
                "pair",
                br#"datablock TurretImageData(Pair){
            stateName[0]="Ready";stateTransitionOnTriggerDown[0]="First";
            stateName[1]="First";stateFire[1]=true;stateScript[1]="onFire";
            stateTimeoutValue[1]=0.2;stateTransitionOnTimeout[1]="Second";
            stateName[4]="Second";stateFire[4]=true;stateScript[4]="onFire";
            stateTimeoutValue[4]=0.2;stateTransitionOnTimeout[4]="Ready";
        };"#,
            )
            .unwrap();
        assert!(Graph::read(&survey, "Pair", |_, _| Ok(0)).is_err());
        let graph = Graph::scripted(&survey, "Pair").unwrap();
        assert_eq!(graph.firing_scripts().collect::<Vec<_>>(), [1, 4]);
        let mut cursor = graph.start(false);
        let mut calls = vec![];
        for (dt, down) in [(0., true), (0.19, false), (0.01, false), (0.2, false)] {
            graph
                .advance_scripted(&mut cursor, dt, true, true, down, |slot| {
                    calls.push(slot);
                    Ok((true, down))
                })
                .unwrap();
        }
        assert_eq!(calls, [1, 4]);
    }

    #[test]
    fn scripted_drain_follows_elapsed_time_and_independent_loaded_flag() {
        let mut survey = Survey::default();
        survey
            .add(
                "test",
                br#"datablock TestImage(Sample) {
            stateName[0]="Ready";stateTransitionOnAmmo[0]="Scan";
            stateName[1]="Scan";stateTransitionOnLoaded[1]="Fire";
            stateTimeoutValue[1]=0.01;stateTransitionOnTimeout[1]="Scan";
            stateEnergyDrain[1]=2;stateScript[1]="scan";
            stateName[2]="Fire";stateFire[2]=true;stateScript[2]="fire";
            stateEnergyDrain[2]=8;stateTimeoutValue[2]=0.02;
            stateTransitionOnTimeout[2]="Fire";stateTransitionOnNotLoaded[2]="Scan";
        };"#,
            )
            .unwrap();
        let graph = Graph::scripted(&survey, "Sample").unwrap();
        let mut c = graph.start(false);
        let mut calls = Vec::new();
        let cost = graph
            .advance_scripted(&mut c, 0.035, true, false, true, |i| {
                calls.push(i);
                Ok((calls.len() >= 2, true))
            })
            .unwrap();
        assert_eq!(calls, [1, 1, 2, 2]);
        assert!((cost - (0.01 * 2. + 0.025 * 8.)).abs() < 1e-6);
        let cost = graph
            .advance_scripted(&mut c, 0.005, true, false, true, |i| {
                assert_eq!(i, 1);
                Ok((false, true))
            })
            .unwrap();
        assert!((cost - 0.005 * 2.).abs() < 1e-6);
    }

    fn read(target: &str) -> Result<Graph, String> {
        let source = format!(
            r#"
            datablock TestImage(Sample) {{
                stateName[0]="Ready";
                stateSound[0]=Hum;
                stateTransitionOnTriggerDown[0]="{target}";
                stateName[7]="Launch";
                stateSound[7]=Report;
                stateScript[7]="onFire";
                stateFire[7]=true;
                stateSequence[7]="fIrE";
                stateSequenceRandomFlash[7]=true;
                stateAllowImageChange[7]=false;
                stateTimeoutValue[7]=0.1;
                stateTransitionOnTimeout[7]="Ready";
                stateName[11]="Delay";
                stateTimeoutValue[11]=0.02;
                stateTransitionOnTimeout[11]="launch";
            }};
        "#
        );
        let mut survey = Survey::default();
        survey.add("test", source.as_bytes())?;
        Graph::read(&survey, "Sample", |name, event| {
            match (name.to_ascii_lowercase().as_str(), event) {
                ("hum", 0) => Ok(1),
                ("report", FIRE) => Ok(2),
                _ => Err("unexpected state sound".into()),
            }
        })
    }

    #[test]
    fn script_target_controls_timing_and_sparse_fire_slot() {
        let direct = read("Launch").unwrap();
        let delayed = read("DELAY").unwrap();
        assert_eq!(direct.fire_slot(), Ok(7));
        assert!(direct.random_flash);
        let mut c = direct.start(true);
        assert_eq!(direct.advance(&mut c, 0.008, true, true, false), FIRE);
        assert!(!direct.can_change(c));
        assert_eq!(direct.sequence(c), (Sequence::Fire, 0.));
        direct.advance(&mut c, 0.025, true, false, false);
        assert!((direct.sequence(c).1 - 0.25).abs() < 0.001);
        let mut c = delayed.start(true);
        for expected in [0, 0, FIRE] {
            assert_eq!(delayed.advance(&mut c, 0.008, true, true, false), expected);
        }
    }
    #[test]
    fn state_sounds_follow_sparse_slots_and_silent_delays() {
        let g = read("delay").unwrap();
        let mut c = g.start(true);
        assert_eq!(g.sound(c), 1);
        for (dt, want) in [(0.01, 0), (0.01, 2), (0.05, 2), (0.05, 1)] {
            g.advance(&mut c, dt, true, want != 1, false);
            assert_eq!(g.sound(c), want);
        }
    }
    #[test]
    fn water_edges_follow_the_current_medium_and_reject_wet_cycles() {
        let table = |wet: &str| {
            let mut survey = Survey::default();
            let src = format!(
                r#"datablock TestImage(Sample) {{
                stateName[0]="Ready";
                stateTransitionOnTriggerDown[0]="Check";
                stateName[1]="Check";
                stateTransitionOnWet[1]="{wet}";
                stateTransitionOnNotWet[1]="Launch";
                stateName[2]="Blocked";
                stateTimeoutValue[2]=0.25;
                stateTransitionOnTimeout[2]="Ready";
                stateName[3]="Launch";
                stateFire[3]=true;
                stateScript[3]="onFire";
                stateTimeoutValue[3]=0.1;
                stateTransitionOnTimeout[3]="Ready";
            }};"#
            );
            survey.add("test", src.as_bytes()).unwrap();
            Graph::read(&survey, "Sample", |_, _| Ok(0))
        };
        assert!(table("Check").unwrap_err().contains("cycle"));
        let g = table("Blocked").unwrap();
        let mut cursor = g.start(true);
        cursor.wet = true;
        assert_eq!(g.advance(&mut cursor, 0.01, true, true, false), 0);
        cursor.wet = false;
        assert_eq!(g.advance(&mut cursor, 0.2, true, true, false), 0);
        assert_eq!(g.advance(&mut cursor, 0.05, true, true, false), FIRE);
    }

    #[test]
    fn broken_and_cyclic_edges_are_errors() {
        assert!(read("missing").unwrap_err().contains("unknown state"));
        assert!(read("ready").unwrap_err().contains("cycle"));
    }
}
