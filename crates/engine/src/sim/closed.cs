// Email, chat and the pages of tribes and warriors came from a service that has
// closed. Without this, the check for email shows an error after each login.
// A mod with a service of its own can replace these functions again.
package ClosedServices {
    function CheckEmail(%scheduled) {
        EmailGui.checkSchedule = "";
    }
    function LaunchTabView::addLaunchTab(%this, %text, %gui, %inactive) {
        switch$ (%text) {
            case "EMAIL" or "CHAT" or "BROWSER":
                %inactive = true;
        }
        Parent::addLaunchTab(%this, %text, %gui, %inactive);
    }
    function LaunchToolbarMenu::add(%this, %id, %text) {
        switch$ (%text) {
            case "EMAIL" or "CHAT" or "BROWSER":
                return;
        }
        Parent::add(%this, %id, %text);
    }
};
activatePackage(ClosedServices);
