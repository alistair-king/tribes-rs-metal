// The Mac has no choice of a bit depth. Its place in the settings goes to the
// size of menus and HUD.
package InterfaceSize {
    function OptionsDlg::onWake(%this) {
        Parent::onWake(%this);
        if (!isObject(OP_InterfaceMenu)) {
            OP_BPPMenu.setVisible(false);
            for (%i = 0; %i < OP_VideoPane.getCount(); %i++) {
                %part = OP_VideoPane.getObject(%i);
                if (%part.text $= "Bit Depth:")
                    %part.setText("Interface:");
            }
            new ShellPopupMenu(OP_InterfaceMenu) {
                profile = "ShellPopupProfile";
                position = OP_BPPMenu.position;
                extent = OP_BPPMenu.extent;
                minExtent = "49 36";
                maxPopupHeight = "200";
                buttonBitmap = "gui/shll_pulldown";
                rolloverBarBitmap = "gui/shll_pulldownbar_rol";
                selectedBarBitmap = "gui/shll_pulldownbar_act";
            };
            OP_VideoPane.add(OP_InterfaceMenu);
            OP_InterfaceMenu.add("Automatic", 0);
            OP_InterfaceMenu.add("Smaller", 1);
            OP_InterfaceMenu.add("Larger", 2);
        }
        OP_InterfaceMenu.setSelected($pref::Video::interfaceSize);
    }
    function OP_InterfaceMenu::onSelect(%this, %id, %text) {
        $pref::Video::interfaceSize = %id;
    }
};
activatePackage(InterfaceSize);
