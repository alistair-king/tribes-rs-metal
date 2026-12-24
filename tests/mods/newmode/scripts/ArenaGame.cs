//--- GAME RULES BEGIN ---
//First team to three kills wins
//--- GAME RULES END ---
// CreateServer finds this file by its name. Nothing else registers the mode.
package ArenaGame
{
   function DefaultGame::scoreLimitReached(%game)
   {
      return $teamScore[1] >= 3 || $teamScore[2] >= 3;
   }
};

function ArenaGame::onClientKilled(%game, %victim, %killer, %type, %implement, %location)
{
   DefaultGame::onClientKilled(%game, %victim, %killer, %type, %implement, %location);
   if (isObject(%killer) && %killer.team != %victim.team)
      $teamScore[%killer.team]++;
   if (%game.scoreLimitReached())
      %game.gameOver();
}
