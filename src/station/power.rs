//! Project a station's ancestor groups and their generators into power.cs.
//! Each outage snapshot gets a fresh initialization, independent of frame rate.
use crate::{
    interior::power::SupplyGroup,
    script::{
        runtime::{Fields, Native, Program, Val},
        Definitions,
    },
};
use std::sync::Arc;

pub(super) const GROUP: u32 = 20;
const GENERATOR: u32 = 10;
const LAST_GENERATOR: u32 = GENERATOR + u8::BITS - 1;
const DATA: u32 = 19;

#[derive(Debug, Clone)]
pub(super) struct Power {
    init: Arc<Program>,
    check: Arc<Program>,
}
#[derive(Clone, Copy, Default)]
pub(super) struct Feed {
    pub count: f32,
    pub own: bool,
}
impl Feed {
    pub fn bind(self, fields: &mut Fields, station: u32) {
        fields.put(station, "selfPower", Val::Num(u8::from(self.own) as f32));
        fields.put(GROUP, "powerCount", Val::Num(self.count));
    }
}
impl Power {
    pub fn read(defs: &Definitions) -> Result<Self, String> {
        Ok(Self {
            init: Program::objects(
                defs,
                "SimGroup::powerInit",
                &[
                    ("", GROUP, "SimGroup"),
                    ("", DATA, "Generator"),
                    ("", GENERATOR, "GameBase"),
                ],
            )?
            .into(),
            check: Program::load(defs, "GameBase::isPowered")?.into(),
        })
    }
    pub fn resolve(&self, path: &[SupplyGroup], disabled: u8) -> Result<(Feed, bool), String> {
        if path.is_empty() {
            return Err("missing station group".into());
        }
        let mut fields = Fields::default();
        for (i, g) in path.iter().enumerate() {
            fields.put(
                GROUP + i as u32,
                "providesPower",
                Val::Num(u8::from(g.permanent) as f32),
            );
        }
        let mut host = Groups { path, disabled };
        self.init
            .run(&mut host, &mut fields, &[Val::Object(GROUP), Val::Num(0.)])?;
        let leaf = GROUP + path.len() as u32 - 1;
        let count = fields
            .get(leaf, "powerCount")
            .ok_or("missing group power count")?
            .number()?;
        let feed = Feed { count, own: false };
        let mut fields = Fields::default();
        feed.bind(&mut fields, super::service::STATION);
        let powered = self
            .check
            .run(
                &mut host,
                &mut fields,
                &[Val::Object(super::service::STATION)],
            )?
            .ok_or("missing power decision")?
            .truth();
        Ok((feed, powered))
    }
    pub fn indicator(&self, path: &[SupplyGroup]) -> Result<[u32; 8], String> {
        // Evaluate each relevant outage combination once. Unrelated generators
        // must not change the lights on this station.
        let relevant = path.iter().fold(0, |bits, g| bits | g.sources);
        let mut table = [0; 8];
        for mask in 0..=u8::MAX {
            let subset = mask & relevant;
            let powered = if subset == mask {
                self.resolve(path, mask)?.1
            } else {
                table[(subset / 32) as usize] & (1u32 << (subset % 32)) != 0
            };
            if powered {
                table[(mask / 32) as usize] |= 1u32 << (mask % 32);
            }
        }
        Ok(table)
    }
    #[cfg(test)]
    pub fn fixture() -> Self {
        let mut defs = Definitions::default();
        defs.callbacks(
            r#"
        function SimGroup::powerInit(%g,%n){
            for(%i=0;%i<%g.getCount();%i++) if(!%g.getObject(%i).isDisabled()) %n++;
            %g.powerCount=%n;
        }
        function GameBase::isPowered(%obj){return %obj.getGroup().powerCount>0;}
        "#,
        )
        .unwrap();
        Self::read(&defs).unwrap()
    }
}

struct Groups<'a> {
    path: &'a [SupplyGroup],
    disabled: u8,
}
impl Native for Groups<'_> {
    fn method_table(&self, id: u32) -> u32 {
        match id {
            GROUP.. => GROUP,
            GENERATOR..=LAST_GENERATOR => GENERATOR,
            _ => id,
        }
    }
    fn lookup(&self, key: &str) -> Result<Val, String> {
        match key {
            "$typemasks::gamebaseobjecttype" => Ok(Val::Num(1.)),
            _ => Err(format!("unknown power variable {key}")),
        }
    }
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        match (id, name, args) {
            (Some(super::service::STATION), "getgroup", []) => Ok(Object(GROUP)),
            (Some(id), "gettype", []) => {
                Ok(Num(u8::from(self.method_table(id) == GENERATOR) as f32))
            }
            (Some(id), "getcount" | "getobject", _) if id >= GROUP => {
                let i = (id - GROUP) as usize;
                let group = self.path.get(i).ok_or("unknown power group")?;
                let children = (0..u8::BITS)
                    .filter(|bit| group.sources & (1 << bit) != 0)
                    .map(|bit| GENERATOR + bit)
                    .chain((i + 1 < self.path.len()).then_some(id + 1));
                match args {
                    [] if name == "getcount" => Ok(Num(children.count() as f32)),
                    [Num(n)] if name == "getobject" && *n >= 0. && n.fract() == 0. => children
                        .into_iter()
                        .nth(*n as usize)
                        .map(Object)
                        .ok_or("invalid power child".into()),
                    _ => Err(format!("invalid {name} arguments")),
                }
            }
            (Some(GENERATOR..=LAST_GENERATOR), "getdatablock", []) => Ok(Object(DATA)),
            (Some(id @ GENERATOR..=LAST_GENERATOR), "isdisabled", []) => Ok(Num(u8::from(
                self.disabled & (1 << (id - GENERATOR)) != 0,
            )
                as f32)),
            // Generator animation and audio are owned by the combat simulation.
            (Some(DATA), "gainpower" | "losepower", [Object(GENERATOR..=LAST_GENERATOR)]) => {
                Ok(Empty)
            }
            _ => Err(format!("unknown power call {id:?}.{name}")),
        }
    }
}

#[test]
#[ignore = "requires the local base game installer"]
fn original_and_edited_group_power_follow_the_live_generators() {
    let mut source = String::new();
    crate::Inventory::visit_scripts(std::path::Path::new(crate::INSTALLER), |path, data| {
        if path == "scripts/power.cs" {
            source = data.iter().copied().map(char::from).collect();
        }
    })
    .unwrap();
    let load = |script: &str| {
        let mut defs = Definitions::default();
        defs.callbacks(script).unwrap();
        Power::read(&defs).unwrap()
    };
    let power = load(&source);
    let group = |sources, permanent| SupplyGroup { sources, permanent };
    let path = [group(1, false), group(0, false), group(6, false)];
    for (mask, n, on) in [
        (0, 3., true),
        (1, 2., true),
        (5, 1., true),
        (7, 0., false),
        (3, 1., true),
    ] {
        let (feed, active) = power.resolve(&path, mask).unwrap();
        assert_eq!((feed.count, active), (n, on));
    }
    assert!(!power.resolve(&[group(0, false)], 0).unwrap().1);
    assert!(
        power
            .resolve(&[group(0, true), group(3, false)], 3)
            .unwrap()
            .1
    );
    let threshold = load(&source.replace("getGroup().powerCount > 0", "getGroup().powerCount > 1"));
    assert!(!threshold.resolve(&path, 5).unwrap().1);
    assert!(threshold.resolve(&path, 1).unwrap().1);
    let lamps = threshold.indicator(&path).unwrap();
    for mask in 0..=255usize {
        assert_eq!(
            lamps[mask / 32] & (1 << (mask % 32)) != 0,
            (mask & 7).count_ones() < 2
        );
    }
    let reverse = load(&source.replace("!%obj.isDisabled()", "%obj.isDisabled()"));
    assert_eq!(reverse.resolve(&path, 1).unwrap().0.count, 1.);
    let no_permanent = load(&source.replace("if(%this.providesPower)", "if(false)"));
    assert!(!no_permanent.resolve(&[group(0, true)], 0).unwrap().1);
}
