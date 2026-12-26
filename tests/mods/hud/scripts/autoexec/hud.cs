// Client mod: adds a control to the play HUD and drives it from a message.
// Scripts in this folder run before the interface exists, so it waits for it.
package ModKills
{
   function PlayGui::onWake(%this)
   {
      Parent::onWake(%this);
      if (isObject(ModKillText))
         return;
      %text = new GuiTextCtrl(ModKillText)
      {
         profile = "GuiTextProfile";
         position = "20 200";
         extent = "160 20";
         text = "Kills: 0";
      };
      %this.add(%text);
   }
};
activatePackage(ModKills);

function modCountKill(%type, %text)
{
   $Mod::kills++;
   ModKillText.setValue("Kills:" SPC $Mod::kills);
}
addMessageCallback('MsgLegitKill', modCountKill);
