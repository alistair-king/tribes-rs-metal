//! Bind the on-foot shield image and run ShapeBaseData::checkShields on a hit.
//! The native side supplies the energy pool and plays the requested effect.
use super::{equipment::PackOutput, Data, Definitions};
use crate::{
    image_state::{Cursor, Graph},
    script::runtime::{Fields, Native, Program, Val},
};
use std::collections::BTreeMap;
const IMAGE: u32 = 1;
const PLAYER: u32 = 2;
const CLIENT: u32 = 3;

#[derive(Debug)]
pub(crate) struct Shield {
    slot: f32,
    minimum: f32,
    graph: Graph,
    callbacks: BTreeMap<usize, Program>,
    mount: Program,
    unmount: Program,
    pub sound: String,
    armour: [Protection; 3],
}

#[derive(Debug, Copy, Clone)]
struct Protection {
    cost: f32,
    // One entry per armour damage slot.
    scales: [Option<f32>; LAVA + 1],
}

// The targeting utility has no damage type. Only damaging weapon slots
// precede the explosion and ground entries in the damage tables.
pub(crate) const EXPLOSION: usize = crate::combat::Weapon::Missile as usize + 1;
pub(crate) const MINE: usize = EXPLOSION + 1;
pub(crate) const SATCHEL: usize = MINE + 1;
pub(crate) const SHRIKE: usize = SATCHEL + 1;
pub(crate) const SENTRY: usize = SHRIKE + 1;
pub(crate) const AA: usize = SENTRY + 1;
pub(crate) const TURRET_PLASMA: usize = AA + 1;
pub(crate) const TURRET_MISSILE: usize = TURRET_PLASMA + 1;
pub(crate) const TURRET_ELF: usize = TURRET_MISSILE + 1;
pub(crate) const LANDSPIKE: usize = TURRET_ELF + 1;
pub(crate) const SPIDER: usize = LANDSPIKE + 1;
pub(crate) const GROUND: usize = SPIDER + 1;
pub(crate) const CRASH: usize = GROUND + 1;
pub(crate) const LAVA: usize = CRASH + 1;

impl Shield {
    pub(super) fn read(defs: &Definitions, kinds: [f64; LAVA + 1]) -> Result<Self, String> {
        let image = Data(defs, Data(defs, "ShieldPack").text("image")?);
        if image.flag("usesEnergy")? != 1 {
            return Err("shield image requires energy".into());
        }
        let graph = Graph::latched(&defs.survey, image.1)?;
        let bind = |method: &str| {
            Program::objects(
                defs,
                &format!("{}::{method}", image.1),
                &[(image.1, IMAGE, image.1)],
            )
        };
        let mut callbacks = BTreeMap::new();
        for slot in graph.scripts() {
            callbacks.insert(slot, bind(image.text(&format!("stateScript[{slot}]"))?)?);
        }
        let sound = super::pack::activation_sound(&image, super::pack::activation_slot(&image)?)?;
        let profile = |name: &str| -> Result<Protection, String> {
            let mut scales = [None; LAVA + 1];
            for (slot, id) in scales.iter_mut().zip(kinds) {
                let key = format!("shieldDamageScale[{id}]");
                if defs.survey.optional_field(name, &key)?.is_some() {
                    *slot = Some(Data(defs, name).positive(&key)?);
                }
            }
            Ok(Protection {
                cost: Data(defs, name).positive("energyPerDamagePoint")?,
                scales,
            })
        };
        Ok(Self {
            slot: super::pack::backpack_slot(defs)?,
            minimum: image.positive("minEnergy")?,
            graph,
            callbacks,
            mount: bind("onMount")?,
            unmount: bind("onUnmount")?,
            sound,
            armour: [
                profile("LightMaleHumanArmor")?,
                profile("MediumMaleHumanArmor")?,
                profile("HeavyMaleHumanArmor")?,
            ],
        })
    }
    pub(crate) fn bind(
        &self,
        fields: &mut Fields,
        data: u32,
        profile: usize,
        kinds: &[f32; LAVA + 1],
    ) {
        let protection = &self.armour[profile];
        fields.put(data, "energyPerDamagePoint", Val::Num(protection.cost));
        for (id, scale) in kinds.iter().zip(protection.scales) {
            fields.put(
                data,
                &format!("shieldDamageScale[{id}]"),
                scale.map_or(Val::Empty, Val::Num),
            );
        }
    }
    #[cfg(test)]
    pub(crate) fn fixture() -> Self {
        let mut armour = [Protection {
            cost: 10.,
            scales: [None; LAVA + 1],
        }; 3];
        armour[1].scales[0] = Some(0.5);
        let mut survey = crate::script::Survey::default();
        survey
            .add(
                "test",
                br#"datablock TestImage(Shield){
            stateName[0]="Idle"; stateTransitionOnTriggerDown[0]="On";
            stateName[1]="On"; stateScript[1]="enable"; stateTransitionOnTriggerUp[1]="Off";
            stateTransitionOnNoAmmo[1]="Off"; stateEnergyDrain[1]=1;
            stateName[2]="Off"; stateScript[2]="disable"; stateTransitionOnTimeout[2]="Idle";
        };"#,
            )
            .unwrap();
        let off =
            || Program::test("(%d,%p,%s){%p.setImageTrigger(%s,false); %p.isShielded=false;}");
        Self {
            graph: Graph::latched(&survey, "Shield").unwrap(),
            mount: Program::test("(%d,%p,%s){}"),
            unmount: off(),
            callbacks: BTreeMap::from([
                (1, Program::test("(%d,%p,%s){%p.isShielded=true;}")),
                (2, off()),
            ]),
            slot: 2.,
            minimum: 1.,
            sound: String::new(),
            armour,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Session {
    cursor: Cursor,
    trigger: bool,
    fields: Fields,
    pub output: PackOutput,
}
struct Host<'a> {
    trigger: &'a mut bool,
    slot: f32,
    output: &'a mut PackOutput,
}
impl Native for Host<'_> {
    fn call(&mut self, id: Option<u32>, name: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        match (id, name, args) {
            (None, "isdemo", []) => return Ok(Num(0.)),
            (None, "messageclient", [Object(CLIENT), Text(_), ..]) => {
                self.output.messages.push(args.to_vec())
            }
            (None, "commandtoclient", [Object(CLIENT), Text(cmd)]) => {
                self.output.commands.push(cmd.clone())
            }
            (Some(PLAYER), "setimagetrigger", [Num(slot), value]) if *slot == self.slot => {
                *self.trigger = value.truth()
            }
            _ => return Err(format!("unsupported shield call {name} {args:?}")),
        }
        Ok(Empty)
    }
}
fn callback(
    slot: f32,
    program: &Program,
    trigger: &mut bool,
    fields: &mut Fields,
    output: &mut PackOutput,
) -> Result<(), String> {
    program.run(
        &mut Host {
            trigger,
            slot,
            output,
        },
        fields,
        &[Val::Object(IMAGE), Val::Object(PLAYER), Val::Num(slot)],
    )?;
    Ok(())
}
impl Session {
    pub fn mount(config: &Shield) -> Result<Self, String> {
        let mut session = Self {
            cursor: config.graph.start(false),
            trigger: false,
            fields: Fields::default(),
            output: PackOutput::default(),
        };
        session.fields.put(PLAYER, "client", Val::Object(CLIENT));
        callback(
            config.slot,
            &config.mount,
            &mut session.trigger,
            &mut session.fields,
            &mut session.output,
        )?;
        Ok(session)
    }
    pub fn unmount(&mut self, config: &Shield) -> Result<(), String> {
        callback(
            config.slot,
            &config.unmount,
            &mut self.trigger,
            &mut self.fields,
            &mut self.output,
        )
    }
    pub fn active(&self) -> bool {
        self.fields
            .get(PLAYER, "isShielded")
            .is_some_and(Val::truth)
    }
    pub fn trigger(&self) -> bool {
        self.trigger
    }
    pub fn advance(
        &mut self,
        config: &Shield,
        dt: f32,
        down: bool,
        energy: &mut f32,
    ) -> Result<(), String> {
        let mut next = self.clone();
        next.trigger = down;
        let remaining = config.graph.advance_energy(
            &mut next.cursor,
            dt,
            *energy,
            config.minimum,
            down,
            |slot| {
                callback(
                    config.slot,
                    &config.callbacks[&slot],
                    &mut next.trigger,
                    &mut next.fields,
                    &mut next.output,
                )?;
                Ok(next.trigger)
            },
        )?;
        *self = next;
        *energy = remaining;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depleted_pack_releases_trigger_and_invalid_cycle_rolls_back() {
        let mut config = Shield::fixture();
        let mut state = Session::mount(&config).unwrap();
        let mut energy = config.minimum;
        state.advance(&config, 0., true, &mut energy).unwrap();
        assert!(state.active());
        state.advance(&config, 0.008, true, &mut energy).unwrap();
        assert!(!state.active() && !state.trigger());
        let depleted = energy;
        state.advance(&config, 0.008, true, &mut energy).unwrap();
        assert!(!state.active() && !state.trigger());
        assert_eq!(energy, depleted);
        config
            .callbacks
            .insert(2, Program::test("(%d,%p,%s){%p.isShielded=false;}"));
        let error = state
            .advance(&config, 0.008, true, &mut energy)
            .unwrap_err();
        assert!(error.contains("transition limit"));
        assert!(!state.active() && !state.trigger());
        assert_eq!(energy, depleted);
    }

    #[test]
    #[ignore = "requires the local base game installer"]
    fn edited_shield_callbacks_and_table_control_protection_and_drain() {
        let mut files = BTreeMap::new();
        crate::Inventory::visit_scripts(std::path::Path::new(crate::INSTALLER), |name, data| {
            if Definitions::selected(name) {
                files.insert(name.to_owned(), data.to_vec());
            }
        })
        .unwrap();
        let path = "scripts/packs/shieldpack.cs";
        let source = String::from_utf8(files[path].clone()).unwrap();
        let mut load = |script: String| {
            files.insert(path.to_owned(), script.into_bytes());
            Shield::read(&Definitions::load(&files).unwrap(), [0.; LAVA + 1]).unwrap()
        };
        let (_, settings) =
            crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
        let feedback = settings.equipment.as_ref().unwrap();
        let broken = load(source.replace("%obj.isShielded = true;", "%obj.unavailable();"));
        let mut state = Session::mount(&broken).unwrap();
        let mut energy = 30.;
        assert!(state.advance(&broken, 0.25, true, &mut energy).is_err());
        assert!(state.output.is_empty());
        assert!(!state.active() && !state.trigger());
        assert_eq!(energy, 30.);

        let config = load(
            source
                .replace("Shield pack on.", "Test shield engaged.")
                .replace("%obj.isShielded = true;", "%obj.isShielded = false;")
                .replace("stateEnergyDrain[1] = 9;", "stateEnergyDrain[1] = 18;"),
        );
        let mut state = Session::mount(&config).unwrap();
        state.advance(&config, 0.25, true, &mut energy).unwrap();
        assert!(state.trigger() && !state.active());
        assert_eq!(
            feedback.client_notice(&state.output.messages).unwrap().line,
            "Test shield engaged."
        );
        assert_eq!(energy, 25.5);
        let config = load(source.replace("minEnergy = 3;", "minEnergy = 12;"));
        let mut state = Session::mount(&config).unwrap();
        energy = 12.;
        state.advance(&config, 0., true, &mut energy).unwrap();
        assert!(state.active());
        state.advance(&config, 0.008, true, &mut energy).unwrap();
        assert!(!state.active() && !state.trigger());
        energy = 30.;
        state.advance(&config, 0., true, &mut energy).unwrap();
        assert!(state.active());
        state.unmount(&config).unwrap();
        assert!(!state.active() && !state.trigger());
    }
}
