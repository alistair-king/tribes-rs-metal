datablock ExplosionData(RaptorExplosion)
{
   explosionShape = "mortar_explosion.dts";
   faceViewer = true;
};

datablock FlyingVehicleData(Raptor) : ScoutFlyer
{
   explosion = RaptorExplosion;
   maxDamage = 3;
   destroyedLevel = 3;
};
