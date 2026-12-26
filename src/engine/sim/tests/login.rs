//! Logging in to a server that asks for an account. The server is ours, with
//! a script that does what docs/internet-servers.md describes.
use super::{
    bases::is_true,
    net::{client, Party},
    *,
};
use crate::engine::sim::login::tests::{encrypt, PRIVATE, PUBLIC};

/// Keeps players waiting until their account is certain.
const SERVER: &str = r#"
package asks {
    function GameConnection::onConnect(%client, %a, %b, %c, %d, %e) {
        if (!%client.proved) {
            $guest = %client;
            %client.name0 = %a; %client.look0 = %b; %client.skin0 = %c;
            %client.voice0 = %d; %client.pitch0 = %e;
            commandToClient(%client, 't2csri_pokeClient', "TEST 1.0 - 26/12/2026");
            return;
        }
        Parent::onConnect(%client, %a, %b, %c, %d, %e);
    }
    function GameConnection::onDrop(%client, %why) {
        if (%client.proved) Parent::onDrop(%client, %why);
    }
};
activatePackage(asks);
function serverCmdt2csri_sendCertChunk(%client, %piece) { $certificate = $certificate @ %piece; }
function serverCmdt2csri_sendChallenge(%client, %text) { $question = %text; }
function serverCmdt2csri_challengeResponse(%client, %text) {
    $answers++;
    if (%text !$= $expected) return;
    %client.proved = true;
    %client.onConnect(%client.name0, %client.look0, %client.skin0, %client.voice0, %client.pitch0);
}
"#;

fn meet(password: &str) -> Party {
    let mut party = Party::start("login", "Katabatic", &[]);
    party.server(SERVER);
    let port = party.vms[0].host.net.address().unwrap().port();
    let user = folder("login-player");
    let mut player = client(&user, "One");
    std::fs::write(user.0.join("user/public.store"), PUBLIC).unwrap();
    std::fs::write(user.0.join("user/private.store"), PRIVATE).unwrap();
    player.eval_text(&format!("WONStartLogin(Tester, \"{password}\", false);"));
    player.eval_text(&format!("JoinGame(\"IP:127.0.0.1:{port}\");"));
    party.vms.push(player);
    party.users.push(user);
    party
}
/// The server's part of the calculation, in pieces.
fn send_locked(party: &mut Party, text: &str) {
    let locked = encrypt(PUBLIC.lines().next().unwrap(), text);
    for piece in locked.as_bytes().chunks(50) {
        let piece = std::str::from_utf8(piece).unwrap();
        party.server(&format!(
            "commandToClient($guest, 't2csri_getChallengeChunk', \"{piece}\");"
        ));
    }
    party.server("commandToClient($guest, 't2csri_decryptChallenge');");
}

#[test]
#[ignore = "requires the local installer"]
fn a_player_proves_an_account() {
    let mut party = meet("secret");
    party.until(10, 0, "$question !$= \"\"");
    let certificate = PUBLIC.lines().next().unwrap();
    assert_eq!(party.server("return $certificate;"), certificate);
    let question = party.server("return $question;");
    assert_eq!(question.len(), 24);
    assert!(question.ends_with("7f000001"));

    party.server("$expected = \"5ec1e77f000001\";");
    send_locked(&mut party, &format!("{question}5ec1e77f000001"));
    party.until(60, 1, "Canvas.getContent().getName() $= PlayGui");
    assert_eq!(party.server("return $answers;"), "1");

    // The server can't have more decrypted, not even with the old question.
    send_locked(&mut party, &format!("{question}abc"));
    party.wait(1500);
    assert_eq!(party.server("return $answers;"), "1");
    assert_eq!(
        &*party.vms[1].eval_text("return getField(WONGetAuthInfo(), 3);"),
        "1234567"
    );
}
#[test]
#[ignore = "requires the local installer"]
fn a_server_that_cheats_gets_no_answer() {
    let mut party = meet("secret");
    party.until(10, 0, "$question !$= \"\"");
    // It has something decrypted that isn't about this login.
    send_locked(&mut party, "1234567890abcdef7f0000015ec1e7");
    party.wait(1500);
    assert_eq!(party.server("return $answers;"), "");

    let mut party = meet("wrong");
    party.wait(3000);
    assert_eq!(party.server("return $question @ $certificate;"), "");
}
#[test]
#[ignore = "requires the local installer"]
fn the_login_window_opens_the_account() {
    let user = folder("login-window");
    let prefs = user.0.join("user/base/prefs");
    std::fs::create_dir_all(&prefs).unwrap();
    let settings = "$pref::AcceptedEULA = true; $pref::SkipIntro = true;";
    std::fs::write(prefs.join("clientPrefs.cs"), settings).unwrap();
    std::fs::write(user.0.join("user/public.store"), PUBLIC).unwrap();
    std::fs::write(user.0.join("user/private.store"), PRIVATE).unwrap();
    let mut vm = boot::boot(&installed(), &user.0.join("user"), &["-online"]).unwrap();
    boot::run(&mut vm, 3000);
    assert!(is_true(&mut vm, "LoginDlg.isAwake()"));
    let mut log_in = |name: &str, password: &str| {
        vm.eval_text(&format!(
            "$LoginName = \"{name}\"; $LoginPassword = \"{password}\"; LoginProcess(false);"
        ));
        boot::run(&mut vm, 3000);
        if is_true(&mut vm, "isObject(LoginMessageBoxText)") {
            let told = vm.eval_text("return LoginMessageBoxText.getText();");
            vm.eval_text("LoginMessageBoxButtonProcess();");
            return told.to_string();
        }
        vm.eval_text("return Canvas.getContent().getName();")
            .to_string()
    };
    assert!(log_in("Tester", "word").contains("check your login name and password"));
    assert!(log_in("Nobody", "word").contains("public.store"));
    assert_eq!(log_in("Tester", "secret"), "GameGui");
}
