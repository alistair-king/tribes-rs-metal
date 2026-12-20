//! Headless liquid contacts for unoccupied vehicles. The caller supplies
//! initial heat and routes damageObject requests to the vehicle damage model.
use super::*;
use crate::settings::Settings;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Flying,
    Hover,
    Wheeled,
}

#[derive(Debug)]
pub(crate) struct VehicleScripts {
    enter: [Program; 3],
    leave: Program,
    damage: [Program; 3],
}
impl VehicleScripts {
    pub(crate) fn load(defs: &Definitions) -> Result<Self, String> {
        let link = |class: &str, method: &str| {
            Program::objects_with_deferred(defs, method, &[("", ENTITY, class)], &[".damageobject"])
        };
        let enter = |class| link(class, "VehicleData::onEnterLiquid");
        let damage = |class| link(class, &format!("{class}::liquidDamage"));
        Ok(Self {
            enter: [
                enter("FlyingVehicle")?,
                enter("HoverVehicle")?,
                enter("WheeledVehicle")?,
            ],
            leave: Program::load(defs, "VehicleData::onLeaveLiquid")?,
            damage: [
                damage("FlyingVehicle")?,
                damage("HoverVehicle")?,
                damage("WheeledVehicle")?,
            ],
        })
    }
}

#[derive(Debug)]
pub struct VehicleHit {
    pub amount: f32,
    pub kind: f32,
    pub point: [f32; 3],
}
pub(super) struct VehicleState {
    pub(super) heat: f32,
    pub(super) destroyed: bool,
    pub(super) hits: Vec<VehicleHit>,
}
pub struct Vehicle {
    class: Class,
    state: VehicleState,
    session: Session,
}
impl Vehicle {
    pub fn new(class: Class, heat: f32) -> Result<Self, String> {
        if !(0. ..=1.).contains(&heat) {
            return Err("invalid vehicle heat".into());
        }
        Ok(Self {
            class,
            state: VehicleState {
                heat,
                destroyed: false,
                hits: Vec::new(),
            },
            session: Session::default(),
        })
    }
    pub fn heat(&self) -> f32 {
        self.state.heat
    }
    pub fn set_destroyed(&mut self, destroyed: bool) {
        self.state.destroyed = destroyed
    }
    pub fn meets_seek_heat(&self, settings: &Settings) -> bool {
        !self.state.destroyed
            && settings
                .seeker
                .as_ref()
                .is_some_and(|s| s.meets_heat(self.state.heat))
    }
    pub fn step(
        &mut self,
        settings: &Settings,
        kind: LiquidType,
        coverage: f32,
        elapsed_ms: u32,
    ) -> Result<Vec<VehicleHit>, String> {
        if !(0. ..=1.).contains(&coverage) {
            return Err("invalid liquid coverage".into());
        }
        let scripts = settings
            .vehicle_liquid
            .as_ref()
            .ok_or("missing vehicle scripts")?;
        let i = self.class as usize;
        self.session.step(
            Subject::Vehicle(&mut self.state),
            Callbacks {
                enter: &scripts.enter[i],
                leave: &scripts.leave,
                damage: &scripts.damage[i],
            },
            (coverage > 0.).then_some(kind),
            coverage,
            elapsed_ms,
        )?;
        Ok(std::mem::take(&mut self.state.hits))
    }
}

#[cfg(test)]
pub(crate) fn check_vehicle(settings: &Settings, edited: bool) {
    use LiquidType::*;
    for class in [Class::Flying, Class::Hover, Class::Wheeled] {
        let mut v = Vehicle::new(class, 1.).unwrap();
        for kind in [Water, OceanWater, RiverWater, StagnantWater] {
            assert!(v.step(settings, kind, 0.5, 8).unwrap().is_empty());
            assert_eq!(v.meets_seek_heat(settings), edited && kind == Water);
            v.step(settings, kind, 0., 8).unwrap();
            assert_eq!(v.heat(), 1.);
        }
        for kind in [Lava, HotLava, CrustyLava] {
            let hits = v.step(settings, kind, 0.5, 8).unwrap();
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].amount, 0.0325);
            assert_eq!(v.step(settings, kind, 1., 101).unwrap().len(), 2);
            assert!(v.step(settings, QuickSand, 1., 50).unwrap().is_empty());
            assert!(v.step(settings, QuickSand, 1., 100).unwrap().is_empty());
        }
        v.step(settings, Lava, 0.5, 8).unwrap();
        v.set_destroyed(true);
        assert!(!v.meets_seek_heat(settings));
        assert!(v.step(settings, Lava, 0.5, 100).unwrap().is_empty());
    }
}
#[test]
#[ignore = "requires local installer"]
fn stock_vehicle_liquid() {
    let (_, s) = crate::Inventory::load_game(std::path::Path::new(crate::INSTALLER)).unwrap();
    check_vehicle(&s, false);
}
