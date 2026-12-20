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
        })
    }
}
