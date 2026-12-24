// Load after the stock datablocks and before the first mission.
package RailgunMod
{
   function loadMission(%name, %type, %first)
   {
      if (%first)
         exec("scripts/weapons/railgun.cs");
      Parent::loadMission(%name, %type, %first);
   }
};
activatePackage(RailgunMod);

package RailgunLoadout
{
   function DefaultGame::playerSpawned(%game, %player)
   {
      Parent::playerSpawned(%game, %player);
      // Bypass the per-armour limits, which this mod leaves alone.
      %player.inv[Railgun] = 1;
      %player.inv[RailAmmo] = 5;
      %player.use("Railgun");
   }
};
activatePackage(RailgunLoadout);
