// Load after the stock datablocks and before the first mission.
package TweakMod
{
   function loadMission(%name, %type, %first)
   {
      if (%first)
         exec("scripts/tweak.cs");
      Parent::loadMission(%name, %type, %first);
   }
};
activatePackage(TweakMod);
