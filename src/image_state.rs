//! Weapon image state tables. Resolve names once at load, then follow indices
//! in simulation time. The supported images are always loaded when stocked.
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
    loaded: Option<usize>,
    wait: bool,
    allow_change: bool,
    spin: Spin,
    event: u32,
}

#[derive(Debug)]
pub(crate) struct Graph {
    nodes: Vec<Node>,
    ready: usize,
    pub fire_slot: usize,
    pub random_flash: bool,
    pub cycle: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Cursor {
    node: usize,
    left: f64,
    pub spin: f32,
    pub spin_time: f64,
    pub loop_time: f64,
}

impl Graph {
    pub fn read(
        s: &Survey,
        image: &str,
        mut bind_sound: impl FnMut(&str, u32) -> Result<u32, String>,
    ) -> Result<Self, String> {
        let Some([block]) = s.blocks.get(&image.to_ascii_lowercase()).map(Vec::as_slice) else {
            return Err(format!("missing or ambiguous {image}"));
        };
        if block.parent.is_some() {
            return Err(format!("unsupported inherited state table {image}"));
        }
        let field = |key: &str, i: usize| block.fields.get(&format!("state{key}[{i}]"));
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
        let ready = id("ready")?;
        if slots.first() != Some(&0) {
            return Err(format!("missing initial state in {image}"));
        }
        for key in block.fields.keys().filter(|k| k.starts_with("state")) {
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
                        "timeout" | "ammo" | "noammo" | "loaded" | "triggerdown" | "triggerup"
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
            if (duration > 0.) != timeout.is_some() {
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
            let event = if flag("fire", false)? {
                random_flash = flag("sequencerandomflash", false)?;
                if fire.replace(idx).is_some()
                    || duration == 0.
                    || !matches!(field("script", i), Some(Value::Text(_)))
                {
                    return Err(err("fire"));
                }
                FIRE
            } else if field("script", i).is_some() {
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
                trigger: [edge("triggerup")?, edge("triggerdown")?],
                loaded: edge("loaded")?,
                // Provisional engine defaults for fields omitted by the scripts.
                wait: flag("waitfortimeout", true)?,
                allow_change: flag("allowimagechange", true)?,
                spin,
                event,
            });
        }
        let fire = fire.ok_or_else(|| format!("no firing state in {image}"))?;
        let mut cycle = nodes[fire].duration;
        if let Some(reload) = nodes[fire].timeout.filter(|&j| nodes[j].event == RELOAD) {
            cycle += nodes[reload].duration;
        }
        let graph = Self {
            nodes,
            ready,
            fire_slot: slots[fire],
            random_flash,
            cycle,
        };
        // Reject instantaneous cycles for all supported input combinations.
        for ammo in [false, true] {
            for down in [false, true] {
                for start in 0..graph.nodes.len() {
                    let mut seen = 0u32;
                    let mut next = Some(start);
                    while let Some(j) = next {
                        if seen & (1 << j) != 0 {
                            return Err(format!("instantaneous state cycle in {image}"));
                        }
                        seen |= 1 << j;
                        let n = graph.nodes[j];
                        next = if n.wait && n.duration > 0. {
                            None
                        } else {
                            n.condition(ammo, down)
                        };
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
        // At most one shot per simulation tick. Timed transitions carry
        // fractional time into the next state until the shot is committed.
        for _ in 0..64 {
            let n = self.nodes[c.node];
            if pending && n.allow_change {
                break;
            }
            let mut next = if !n.wait || c.left <= 0. {
                n.condition(ammo, down)
            } else {
                None
            };
            if next.is_none() {
                if n.timeout.is_none() {
                    break;
                }
                let elapsed = c.left.min(budget);
                c.left -= elapsed;
                budget -= elapsed;
                let before = c.spin;
                match n.spin {
                    Spin::Up => c.spin = (c.spin + elapsed as f32 / n.duration).min(1.),
                    Spin::Down => c.spin = (c.spin - elapsed as f32 / n.duration).max(0.),
                    _ => {}
                }
                c.spin_time += elapsed * f64::from(before + c.spin) * 0.5;
                if c.left > 1e-7 {
                    break;
                }
                next = n.condition(ammo, down).or(n.timeout);
            }
            let Some(j) = next else { break };
            let target = self.nodes[j];
            c.loop_time = 0.;
            c.node = j;
            c.left = target.duration as f64;
            match target.spin {
                Spin::Stop => c.spin = 0.,
                Spin::Full => c.spin = 1.,
                _ => {}
            }
            events |= target.event;
            if target.event == FIRE {
                break;
            }
        }
        if self.nodes[c.node].timeout.is_none() {
            c.loop_time += budget;
        }
        c.spin_time += budget * f64::from(c.spin);
        events
    }
}
impl Node {
    fn condition(self, ammo: bool, down: bool) -> Option<usize> {
        self.ammo[ammo as usize]
            .or(if ammo { self.loaded } else { None })
            .or(self.trigger[down as usize])
    }
}

#[cfg(test)]
pub(crate) fn fixtures() -> [Graph; 4] {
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
            nodes,
            ready: 1,
            fire_slot: 2,
            random_flash: repeating,
            cycle: fire + reload,
        }
    }
    [
        table(1.25, 0.5, 1.),
        table(0.15, 0., 0.5),
        table(0.4, 0.5, 1.5),
        table(0.8, 2., 1.5),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(direct.fire_slot, 7);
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
    fn broken_and_cyclic_edges_are_errors() {
        assert!(read("missing").unwrap_err().contains("unknown state"));
        assert!(read("ready").unwrap_err().contains("cycle"));
    }
}
