// The original's window for a new account asks for more than TribesNext wants.
// Show the rest only, and say where it goes.
package NewAccount {
    function CreateAccount() {
        if (!canCreateAccount()) {
            LoginMessageBox("NOT YET", "This program can't make accounts yet. Copy one"
                SPC "from a Tribes 2 where you have logged in.", "OK");
            return;
        }
        Parent::CreateAccount();
        // The button waits for these. Nobody gets them.
        $CreateAccountWarriorName = "none";
        $CreateAccountCDKey = "0000-0000-0000-0000-0000";
        $CreateAccountEmail = "no@email";
        for (%i = 1; %i <= 5; %i++)
            ("CreateAccountCDKey" @ %i).setVisible(false);
        %pane = CreateAccountDlg.getObject(0);
        for (%i = 0; %i < %pane.getCount(); %i++) {
            %part = %pane.getObject(%i);
            switch$ (%part.variable) {
                case "$CreateAccountWarriorName" or "$CreateAccountEmail" or "$CreateAccountSendInfo":
                    %part.setVisible(false);
            }
            switch$ (%part.text) {
                case "Warrior Name:" or "CD Key:" or "Email:":
                    %part.setVisible(false);
            }
        }
        CreateAccountAgeBlurbText.resize(60, 180, 376, 140);
        CreateAccountAgeBlurbText.setText("<just:center>TribesNext keeps the account. It gets"
            SPC "your name, a new key, and values made from your password, over a connection"
            SPC "that others could read.\n\nUse a password that you use nowhere else. It needs"
            SPC "6 to 16 characters, and the name 4 to 16.");
    }
};
activatePackage(NewAccount);
