// Any function, any arguments, any delay, plus fields the engine has never seen.
package TimerMod
{
   function DefaultGame::missionLoadDone(%game)
   {
      Parent::missionLoadDone(%game);
      %game.pulses = 0;
      %game.schedule(90000, "modPulse", "first", 2.5);
   }
};
activatePackage(TimerMod);

function DefaultGame::modPulse(%game, %label, %scale)
{
   %game.pulses++;
   %game.lastPulse = %label SPC %scale;
   if (%game.pulses < 3)
      schedule(500, 0, "modRelay", %game, "again");
}

function modRelay(%game, %label)
{
   %game.modPulse(%label, %game.pulses % 2);
}
