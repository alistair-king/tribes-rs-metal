//! Physical properties exposed by FlyingVehicleData and VehicleData.
use super::Data;
#[derive(Debug, Clone, Copy)]
pub(crate) struct Flight {
    pub mass: f32,
    pub drag: f32,
    pub automatic: f32,
    pub damping: f32,
    pub sideways: f32,
    pub vertical: f32,
    pub thrust: f32,
    pub limit: f32,
    pub jet: f32,
    pub boost: f32,
    pub threshold: f32,
    pub drain: f32,
    pub hover: f32,
    pub angle: f32,
    pub steering: f32,
    pub bank: f32,
    pub roll: f32,
    pub level: f32,
    pub rotational_drag: f32,
    pub input_damping: f32,
}
impl Flight {
    pub(super) fn read(d: &Data) -> Result<Self, String> {
        Ok(Self {
            mass: d.positive("mass")?,
            drag: d.positive("minDrag")?,
            automatic: d.positive("maxAutoSpeed")?,
            damping: d.positive("autoLinearForce")?,
            sideways: d.positive("horizontalSurfaceForce")?,
            vertical: d.positive("verticalSurfaceForce")?,
            thrust: d.positive("maneuveringForce")?,
            limit: d.positive("maxForwardSpeed")?,
            jet: d.positive("jetForce")?,
            boost: d.positive("vertThrustMultiple")?,
            threshold: d.positive("minJetEnergy")?,
            drain: d.positive("jetEnergyDrain")?,
            hover: d.positive("hoverHeight")?,
            // The stock console field omits the final g in steering.
            angle: if d.0.survey.optional_field(d.1, "maxSteerinAngle")?.is_some() {
                d.positive("maxSteerinAngle")?
            } else {
                std::f32::consts::PI
            },
            steering: d.positive("steeringForce")?,
            bank: d.positive("steeringRollForce")?,
            roll: d.positive("rollForce")?,
            level: d.positive("autoAngularForce")?,
            rotational_drag: d.positive("rotationalDrag")?,
            input_damping: d.fraction("autoInputDamping")?,
        })
    }
}
