// Load after the stock datablocks and before the first mission.
package RaptorMod
{
   function loadMission(%name, %type, %first)
   {
      if (%first)
         exec("scripts/vehicles/vehicle_raptor.cs");
      Parent::loadMission(%name, %type, %first);
   }
};
activatePackage(RaptorMod);
