// The last definition wins for both datablocks and functions.
datablock LinearProjectileData(DiscProjectile)
{
   dryVelocity = 180;
};

function DefaultGame::getServerStatusString(%game)
{
   return "tweaked";
}
