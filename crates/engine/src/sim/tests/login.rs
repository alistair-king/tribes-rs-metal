//! Logging in to a server that asks for an account. The server is ours, with
//! a script that does what docs/internet-servers.md describes.
use super::{
    bases::is_true,
    net::{client, Party},
    *,
};
use crate::sim::{
    account::{Key, Service},
    login::{
        sha1,
        tests::{encrypt, PRIVATE, PUBLIC},
    },
};
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    os::unix::fs::PermissionsExt,
    sync::{Arc, Mutex},
};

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
    let log = party.users[1].0.join("log.txt");
    party.vms[1].log_packets(&log).unwrap();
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

    // The log has both sides, and no log takes the place of another file.
    let text = std::fs::read_to_string(&log).unwrap();
    for way in [" from 127.0.0.1:", " to 127.0.0.1:"] {
        assert!(text.lines().filter(|line| line.contains(way)).count() > 20);
    }
    assert!(!text.contains("unread"));
    assert!(party.vms[1].log_packets(&log).is_err());

    // The server can't have more decrypted, not even with the old question.
    send_locked(&mut party, &format!("{question}abc"));
    party.wait(1500);
    assert_eq!(party.server("return $answers;"), "1");
    assert_eq!(
        &*party.vms[1].eval_text("return getField(WONGetAuthInfo(), 3);"),
        "1234567"
    );

    // Someone who closes the window is gone at once.
    assert_eq!(party.server("return ClientGroup.getCount();"), "1");
    party.vms[1].hang_up();
    party.until(1, 0, "ClientGroup.getCount() == 0");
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
    let (mut vm, _user) = login_window(PUBLIC, PRIVATE);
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

/// The game in front of its login window, with these files of accounts.
fn login_window(public: &str, private: &str) -> (Vm<Sim>, Folder) {
    let user = folder("login-window");
    let prefs = user.0.join("user/base/prefs");
    std::fs::create_dir_all(&prefs).unwrap();
    let settings = "$pref::AcceptedEULA = true; $pref::SkipIntro = true;";
    std::fs::write(prefs.join("clientPrefs.cs"), settings).unwrap();
    std::fs::write(user.0.join("user/public.store"), public).unwrap();
    std::fs::write(user.0.join("user/private.store"), private).unwrap();
    let mut vm = boot::boot(
        &tribes_mac::Mac,
        &installed(),
        &user.0.join("user"),
        &["-online"],
    )
    .unwrap();
    boot::run(&mut vm, 3000);
    assert!(is_true(&mut vm, "LoginDlg.isAwake()"));
    (vm, user)
}

/// Stands in for the service that makes accounts. `mood` says how it behaves.
/// Every line that it hears is kept.
fn account_service(mood: &'static str) -> (Service, Arc<Mutex<Vec<String>>>) {
    let own = Key::new(&tribes_mac::Mac).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let service = Service {
        page: address.to_string(),
        key: own.public.clone(),
    };
    let heard = Arc::new(Mutex::new(Vec::new()));
    let kept = heard.clone();
    std::thread::spawn(move || {
        // The service may never hang up.
        let mut open = Vec::new();
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            let line = line.trim_end();
            kept.lock().unwrap().push(line.to_owned());
            let fields: Vec<_> = line.split('\t').collect();
            if mood == "slow" {
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
            let answer = match (fields[0], mood) {
                ("NAME", "taken") => "TAKEN".into(),
                ("NAME", _) => "SUCCESS".into(),
                ("SIGN", "rejects") => "REJECTED".into(),
                ("SIGN", "silent") => continue,
                ("SIGN", _) => {
                    // The key in the request has signed it.
                    let (wish, signature) = line[5..].rsplit_once('\t').unwrap();
                    let certificate = format!("x\t1\t{}\t{}", fields[2], fields[3]);
                    assert_eq!(encrypt(&certificate, signature), plain(&sha1(wish)));
                    let modulus = match mood {
                        "cheats" => fields[3].replace('1', "2"),
                        _ => fields[3].into(),
                    };
                    let text = format!("{}\t4711\t{}\t{modulus}", fields[1], fields[2]);
                    format!("{text}\t{}", own.sign(&text).unwrap())
                }
                _ => {
                    let other = Key::new(&tribes_mac::Mac).unwrap();
                    let signer = if mood == "false page" { &other } else { &own };
                    let address = format!("localhost:{}", address.port());
                    let signature = signer.sign(&address).unwrap();
                    format!("HTTP/1.1 200 OK\r\nServer: x\r\n\r\n{address}\t{signature}")
                }
            };
            stream.write_all(format!("{answer}\n").as_bytes()).unwrap();
            open.push(stream);
        }
    });
    (service, heard)
}
/// Hexadecimal without leading zeros.
fn plain(number: &str) -> &str {
    number.trim_start_matches('0')
}
/// Fill in the window as a player would, and wait for what it says.
fn sign_up(vm: &mut Vm<Sim>, name: &str, password: &str) -> String {
    vm.eval_text("CreateAccount();");
    boot::run(vm, 100);
    assert!(is_true(vm, "CreateAccountDlg.isAwake()"));
    assert!(!is_true(vm, "WarriorNameEntry.isVisible()"));
    vm.eval_text(&format!(
        "$CreateAccountLoginName = \"{name}\"; $CreateAccountAgeGood = true;
         $CreateAccountPassword = $CreateAccountConfirmPassword = \"{password}\";"
    ));
    boot::run(vm, 1500);
    assert!(is_true(vm, "CreateAccountSubmitBtn.isActive()"));
    super::scene::picture(vm, "new-account");
    vm.eval_text("CreateAccountDlg.onSubmit();");
    for _ in 0..3000 {
        boot::run(vm, 100);
        if !is_true(vm, "isObject(LoginDlg)") {
            return "in".into();
        }
        if is_true(vm, "LoginMessageBoxDlg.isAwake()") {
            let told = vm.eval_text("return LoginMessageBoxText.getText();");
            vm.eval_text("LoginMessageBoxButtonProcess(); CreateAccountDlg.onCancel();");
            return told.to_string();
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("still waiting");
}

#[test]
#[ignore = "requires the local installer"]
fn a_player_makes_an_account() {
    let (service, heard) = account_service("friendly");
    // The last line of the old file has no end.
    let (mut vm, user) = login_window(PUBLIC.trim_end(), PRIVATE.trim_end());
    vm.host.login.service = Some(service);
    assert_eq!(sign_up(&mut vm, "New One", "geheim"), "in");
    assert_eq!(
        &*vm.eval_text("return getField(WONGetAuthInfo(), 0) SPC getField(WONGetAuthInfo(), 3);"),
        "New One 4711"
    );
    let heard = heard.lock().unwrap();
    assert_eq!(heard.len(), 3);
    assert_eq!(heard[1], "NAME\tNew One");
    let proof = sha1("3.14159265new onegeheim");
    assert_eq!(heard[2].split('\t').nth(5), Some(&*proof));
    assert!(heard.iter().all(|line| !line.contains("geheim")));

    // All accounts open in a new game.
    let read = |file: &str| std::fs::read_to_string(user.0.join("user").join(file)).unwrap();
    let mode = |file: &str| {
        let data = std::fs::metadata(user.0.join("user").join(file)).unwrap();
        data.permissions().mode() & 0o777
    };
    assert_eq!(read("private.store").lines().count(), 3);
    assert!(!read("private.store").contains("geheim"));
    let (mut vm, fresh) = login_window(&read("public.store"), &read("private.store"));
    for (name, password) in [
        ("new one", "geheim"),
        ("Tester", "secret"),
        ("Odd One", "word"),
    ] {
        vm.eval_text(&format!("WONStartLogin(\"{name}\", {password}, false);"));
        assert!(vm.eval_text("return WONLoginResult();").starts_with("OK"));
    }
    drop(fresh);

    // Files that didn't exist are for the player only.
    let (service, _) = account_service("friendly");
    std::fs::remove_file(user.0.join("user/private.store")).unwrap();
    std::fs::remove_file(user.0.join("user/public.store")).unwrap();
    let mut vm = boot::boot(
        &tribes_mac::Mac,
        &installed(),
        &user.0.join("user"),
        &["-online"],
    )
    .unwrap();
    boot::run(&mut vm, 3000);
    vm.host.login.service = Some(service);
    assert_eq!(sign_up(&mut vm, "Second", "geheim"), "in");
    assert_eq!(mode("private.store"), 0o600);
}
#[test]
#[ignore = "requires the local installer"]
fn failed_accounts_leave_nothing_wrong() {
    for (mood, told, kept) in [
        ("taken", "already taken", 2),
        ("rejects", "one a week", 2),
        ("false page", "signed by TribesNext", 2),
        ("silent", "may exist or not", 3),
        ("cheats", "may exist or not", 3),
    ] {
        let (service, _) = account_service(mood);
        let (mut vm, user) = login_window(PUBLIC, PRIVATE);
        vm.host.login.service = Some(service);
        let answer = sign_up(&mut vm, "New One", "geheim");
        assert!(answer.contains(told), "{mood}: {answer}");
        let read = |file: &str| std::fs::read_to_string(user.0.join("user").join(file)).unwrap();
        assert_eq!(read("public.store"), PUBLIC, "{mood}");
        assert_eq!(read("private.store").lines().count(), kept, "{mood}");
    }
    // What needs no service to know.
    let (service, heard) = account_service("friendly");
    let (mut vm, _user) = login_window(PUBLIC, PRIVATE);
    vm.host.login.service = Some(service);
    for (name, password, told) in [
        ("abc", "geheim", "4 to 16"),
        ("abcd", "short", "6 to 16"),
        ("tester", "geheim", "already have"),
    ] {
        let answer = sign_up(&mut vm, name, password);
        assert!(answer.contains(told), "{answer}");
    }
    assert!(heard.lock().unwrap().is_empty());
}
/// Whoever leaves while the service makes the account still gets it.
#[test]
#[ignore = "requires the local installer"]
fn leaving_keeps_an_account_in_the_making() {
    for (mood, wait_for, kept) in [("slow", "SIGN", 3), ("slow", "GET", 2)] {
        let (service, heard) = account_service(mood);
        let (mut vm, user) = login_window(PUBLIC, PRIVATE);
        vm.host.login.service = Some(service);
        vm.eval_text("WONStartCreateAccount(\"New One\", x, geheim, 0, 0, 0);");
        while !heard
            .lock()
            .unwrap()
            .iter()
            .any(|l| l.starts_with(wait_for))
        {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        crate::play::Play::new(vm).close();
        let read = |file: &str| std::fs::read_to_string(user.0.join("user").join(file)).unwrap();
        assert_eq!(read("public.store").lines().count(), kept, "{wait_for}");
        assert_eq!(read("private.store").lines().count(), kept, "{wait_for}");
        // Too early for an account, so there is none.
        std::thread::sleep(std::time::Duration::from_secs(1));
        let asked = heard.lock().unwrap().iter().any(|l| l.starts_with("SIGN"));
        assert_eq!(asked, kept == 3);
    }
}
/// The service gives an account only once, so it must not get lost here.
#[test]
#[ignore = "requires the local installer"]
fn an_account_survives_files_that_cannot_be_written() {
    let (service, heard) = account_service("slow");
    let (mut vm, user) = login_window(PUBLIC, PRIVATE);
    vm.host.login.service = Some(service);
    let path = |file: &str| user.0.join("user").join(file);
    let allow = |mode| {
        let mode = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(path("private.store"), mode).unwrap();
    };
    let create = "WONStartCreateAccount(\"New One\", x, geheim, 0, 0, 0);";
    let result = |vm: &mut Vm<Sim>| loop {
        let result = vm.eval_text("return WONLoginResult();");
        if !result.starts_with("Waiting") {
            return result.to_string();
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    // Known before anyone is asked.
    allow(0o400);
    vm.eval_text(create);
    assert!(result(&mut vm).contains("no way to save"));
    assert!(heard.lock().unwrap().is_empty());

    allow(0o600);
    vm.eval_text(create);
    allow(0o400);
    for _ in 0..2 {
        assert!(result(&mut vm).contains("submit again"));
        vm.eval_text(create);
    }
    allow(0o600);
    // The pause is only for the service, which hears nothing of this.
    vm.eval_text(create);
    assert!(result(&mut vm).starts_with("OK"));
    let name = vm.eval_text("return getField(WONGetAuthInfo(), 0);");
    assert_eq!(&*name, "New One");
    assert_eq!(heard.lock().unwrap().len(), 3);
    for file in ["public.store", "private.store"] {
        let lines = std::fs::read_to_string(path(file)).unwrap();
        assert_eq!(lines.lines().count(), 3, "{file}");
    }
    assert!(!path("account.new").exists());
}
/// TribesNext asked us not to flood their server.
#[test]
#[ignore = "requires the local installer"]
fn the_account_service_has_its_peace() {
    let (service, heard) = account_service("taken");
    let (mut vm, _user) = login_window(PUBLIC, PRIVATE);
    assert!(
        vm.host.login.service.is_none(),
        "tests don't know the real one"
    );
    vm.host.login.service = Some(service);
    assert!(sign_up(&mut vm, "New One", "geheim").contains("already taken"));
    // The second attempt comes too early, and later there is no service.
    assert!(sign_up(&mut vm, "New Two", "geheim").contains("wait a minute"));
    assert_eq!(heard.lock().unwrap().len(), 2);
    vm.eval_text("$LoginName = Tester; $LoginPassword = secret; LoginProcess(false);");
    boot::run(&mut vm, 3000);
    vm.host.login.tried = None;
    vm.eval_text("WONStartCreateAccount(Someone, Someone, geheim, 0, 0, 0);");
    let result = vm.eval_text("return WONLoginResult();");
    assert!(
        result.contains("only be made in the login window"),
        "{result}"
    );
    assert_eq!(heard.lock().unwrap().len(), 2);
}
/// What www.tribesnext.com/auth said on 27 December 2026.
#[test]
fn the_real_service_has_signed_its_address() {
    let key = Service::real().unwrap().key;
    assert!(key.has_signed("tribesnext.thyth.com:60659", SIGNED.trim()));
    assert!(!key.has_signed("tribesnext.thyth.com:60658", SIGNED.trim()));
}
const SIGNED: &str = include_str!("signed_address.txt");

/// The page of the list, and how often someone read it.
fn list_page(body: String) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let page = listener.local_addr().unwrap().to_string();
    let heard = Arc::new(Mutex::new(Vec::new()));
    let all = heard.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            all.lock().unwrap().push(line.trim().into());
            write!(stream, "HTTP/1.0 200 OK\r\n\r\n{body}").unwrap();
        }
    });
    (page, heard)
}
#[test]
#[ignore = "requires the local installer"]
fn the_menu_lists_servers_of_the_internet() {
    let mut party = Party::start("listed", "Katabatic", &[]);
    party.server("$Host::GameName = \"Listed\"; $HostGameType = \"Online\";");
    let port = party.vms[0].host.net.address().unwrap().port();
    let (page, heard) = list_page(format!("127.0.0.1:{port}\nnonsense\n"));
    let (mut player, user) = login_window(PUBLIC, PRIVATE);
    player.host.listing.page = Some(page);
    // Nobody in the local network answers at this port.
    player.eval_text("$JoinGamePort = 9;");
    player.eval_text(
        "package counts { function MessageBoxOK(%a, %b, %c) { $boxes++; } };
         activatePackage(counts);
         $LoginName = Tester; $LoginPassword = secret; LoginProcess(false);",
    );
    boot::run(&mut player, 1500);
    // Without a warrior, the menu begins with making one.
    player.eval_text("GM_TabView.setSelected(1);");
    party.vms.push(player);
    party.users.push(user);
    party.until(20, 1, "GMJ_StatusText.getValue() $= \"One server found.\"");
    // The check for email would have come by now.
    party.wait(6000);
    super::scene::picture(&mut party.vms[1], "server-list");
    assert_eq!(&*party.vms[1].eval_text("return $boxes;"), "");

    // Another search asks the server again, but not for the list.
    party.vms[1].eval_text("GMJ_Browser.runQuery();");
    party.until(20, 1, "GMJ_StatusText.getValue() $= \"One server found.\"");
    assert_eq!(*heard.lock().unwrap(), ["GET /list HTTP/1.0"]);
}
#[test]
#[ignore = "requires the local installer"]
fn listed_servers_are_only_asked() {
    let user = folder("listed-far");
    let mut vm = client(&user, "One");
    // Reserved for examples. Nothing ticks, so nothing is sent there.
    let far = "192.0.2.1:28000".parse().unwrap();
    vm.host.net.listed.insert(far);
    assert!(vm.host.net.may_ask(&far) && !vm.host.net.may_talk(&far));
    vm.eval_text("JoinGame(\"IP:192.0.2.1:28000\");");
    assert!(vm.host.joining.is_none());
    assert!(is_true(&mut vm, "MessageBoxYesNoDlg.isAwake()"));
}
