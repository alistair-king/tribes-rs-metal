// Client mod: adds a control to the play HUD and drives it from a message.
new GuiTextCtrl(ModKillText)
{
   profile = "GuiTextProfile";
   position = "20 200";
   extent = "160 20";
   text = "Kills: 0";
};
PlayGui.add(ModKillText);

function modCountKill(%type, %text)
{
   $Mod::kills++;
   ModKillText.setValue("Kills:" SPC $Mod::kills);
}
addMessageCallback('MsgLegitKill', modCountKill);
