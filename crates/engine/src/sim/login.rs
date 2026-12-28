//! The login of today's servers: an account that TribesNext has signed, and
//! the proof that it is the player's own. docs/internet-servers.md describes
//! it. This talks to the server of the game and to nobody else.
use super::{
    account::{Made, Making, Service},
    methods::{add_rows, Row},
    Sim,
};
use crate::{
    clock::Instant,
    disk,
    vm::{from_bytes, to_bytes, Level, Vm},
};
use num_bigint::BigUint;
use std::{fmt::Write as _, io, net::IpAddr, rc::Rc};

/// Files that Tribes 2 with the TribesNext patch keeps in its GameData folder.
/// Shows whether there is room for more than an account, in bytes.
const TRIAL: &str = "account.new";
const ROOM: usize = 16 * 1024;
const CERTIFICATES: &str = "public.store";
const KEYS: &str = "private.store";
/// Letters in one command. The limit of the original is 255.
const PIECE: usize = 200;
/// No key is longer than this, in hexadecimal.
const LONGEST: usize = 4096;
/// The start of the RC4 stream is weak, so it isn't used.
const SKIPPED: usize = 2048;
/// A random pause before the answer hides how long the calculation took.
const PAUSE: [u32; 2] = [128, 512];
const PREFIX: &str = "t2csri_";

pub(super) struct Account {
    name: String,
    number: String,
    /// What the server gets: name, number, key and signature.
    certificate: String,
    modulus: BigUint,
    /// Never leaves this program, and scripts can't read it.
    private: BigUint,
}
#[derive(Debug, PartialEq)]
pub(super) enum Refusal {
    NoAccount,
    WrongPassword,
    Broken,
    /// One that the original's scripts have a text for.
    Code(&'static str),
    Told(String),
}
#[derive(Default)]
pub(super) struct Login {
    pub account: Option<Account>,
    /// Why the last attempt failed, for `WONLoginResult`.
    pub refusal: Option<Refusal>,
    /// Where to make accounts, while the login window is there.
    pub service: Option<Service>,
    /// When the last attempt began.
    pub tried: Option<Instant>,
    /// An account that isn't ready yet, and its password.
    pub making: Option<Making>,
    pub password: String,
    /// A new account that is in no file yet.
    pub unsaved: Option<Made>,
    /// What the server has to send back, once we have asked.
    asked: Option<String>,
    /// What came back so far.
    heard: String,
    /// When to answer, and what.
    answer: Option<(u32, String)>,
}
impl Login {
    /// Another server, another conversation.
    pub fn start_over(&mut self) {
        self.asked = None;
        self.heard.clear();
        self.answer = None;
    }
}

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}
pub(super) fn sha1(text: &str) -> String {
    sha1_smol::Sha1::from(to_bytes(text)).digest().to_string()
}
/// Locking and unlocking are the same. Not safe today, but the service asks
/// for it.
fn rc4(key: &str, data: &[u8]) -> Vec<u8> {
    let key = key.as_bytes();
    let mut state: [u8; 256] = std::array::from_fn(|i| i as u8);
    let mut j = 0u8;
    for i in 0..state.len() {
        j = j.wrapping_add(state[i]).wrapping_add(key[i % key.len()]);
        state.swap(i, j.into());
    }
    let (mut i, mut j) = (0u8, 0u8);
    let mut next = || {
        i = i.wrapping_add(1);
        j = j.wrapping_add(state[usize::from(i)]);
        state.swap(i.into(), j.into());
        let at = state[usize::from(i)].wrapping_add(state[usize::from(j)]);
        state[usize::from(at)]
    };
    (0..SKIPPED).for_each(|_| _ = next());
    data.iter().map(|byte| byte ^ next()).collect()
}
pub(super) fn number(text: &str) -> Option<BigUint> {
    let plain = text.len() <= LONGEST && text.bytes().all(|b| b.is_ascii_hexdigit());
    BigUint::parse_bytes(text.as_bytes(), 16).filter(|_| plain)
}

/// Both files have a line for each account, and later lines count.
fn line_of(lines: &str, name: &str) -> Option<String> {
    let of = |line: &&str| {
        let own = line.split('\t').next().unwrap_or_default();
        own.eq_ignore_ascii_case(name)
    };
    lines.lines().map(str::trim).rfind(of).map(String::from)
}
impl Account {
    pub fn open(
        certificates: &str,
        keys: &str,
        name: &str,
        password: &str,
    ) -> Result<Self, Refusal> {
        let find = |lines| line_of(lines, name);
        let certificate = find(certificates).ok_or(Refusal::NoAccount)?;
        let key = find(keys).ok_or(Refusal::NoAccount)?;
        let fields: Vec<_> = certificate.split('\t').collect();
        let [name, own_number, exponent, modulus, _signature] = fields[..] else {
            return Err(Refusal::Broken);
        };
        let locked = key.split('\t').nth(1).and_then(|key| key.split_once(':'));
        let (sum, locked) = locked.ok_or(Refusal::Broken)?;
        let private = unlock(sum, locked, password)?;
        let numbers = [exponent, modulus, &private].map(number);
        let [Some(exponent), Some(modulus), Some(private)] = numbers else {
            return Err(Refusal::Broken);
        };
        let two = BigUint::from(2u8);
        // This also keeps the modulus from being zero.
        if modulus <= two || two.modpow(&exponent, &modulus).modpow(&private, &modulus) != two {
            return Err(Refusal::Broken);
        }
        Ok(Self {
            name: name.into(),
            number: own_number.into(),
            modulus,
            private,
            certificate,
        })
    }
    /// Undo what only the owner of the account can undo. Leading zeros are
    /// missing, as in the original.
    fn decrypt(&self, text: &str) -> Option<String> {
        let clear = number(text)?.modpow(&self.private, &self.modulus);
        Some(clear.to_str_radix(16))
    }
}
/// The other way round.
pub(super) fn lock(private: &str, password: &str) -> Option<String> {
    let sum = sha1(private);
    let bytes = number(private)?.to_bytes_be();
    let locked = rc4(&sha1(&format!("{password}{sum}")), &bytes);
    Some(format!("{sum}:{}", hex(&locked)))
}
/// The private number of an account, in hexadecimal.
fn unlock(sum: &str, locked: &str, password: &str) -> Result<String, Refusal> {
    let pairs = locked.as_bytes().chunks(2);
    let pairs = pairs.map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok());
    let locked: Option<Vec<u8>> = pairs.collect();
    let locked = locked.ok_or(Refusal::Broken)?;
    let clear = rc4(&sha1(&format!("{password}{sum}")), &locked);
    let clear = hex(&clear);
    // A number with an odd count of digits was stored with a wrong end.
    let start = &clear[..clear.len().saturating_sub(2)];
    let ends = (0..16).map(|n| format!("{start}{n:x}"));
    let ends = ends.chain((0..=255).map(|n| format!("{start}{n:02x}")));
    let mut all = std::iter::once(clear.clone()).chain(ends);
    all.find(|clear| sha1(clear).eq_ignore_ascii_case(sum))
        .ok_or(Refusal::WrongPassword)
}
/// The address in hexadecimal. The login knows none of the newer kind.
fn address(ip: IpAddr) -> Option<String> {
    match ip {
        IpAddr::V4(ip) => Some(hex(&ip.octets())),
        IpAddr::V6(_) => None,
    }
}

impl Vm<Sim> {
    fn account_file(&self, file: &str) -> String {
        from_bytes(&disk::read(&self.files.user_root().join(file)).unwrap_or_default())
    }
    pub(super) fn has_account(&self, name: &str) -> bool {
        line_of(&self.account_file(CERTIFICATES), name).is_some()
    }
    /// Whether both files would take an account, as far as one can know.
    pub(super) fn make_room_for_account(&self) -> io::Result<()> {
        let root = self.files.user_root();
        for file in [KEYS, CERTIFICATES] {
            disk::append_private(&root.join(file), b"")?;
        }
        let trial = root.join(TRIAL);
        let wrote = disk::append_private(&trial, &[0; ROOM]);
        let _ = disk::remove(&trial);
        wrote
    }
    /// Add an account to the two files, the key first.
    pub(super) fn keep_account(&self, made: &Made) -> io::Result<()> {
        let certificate = made.certificate.as_ref();
        let lines = [
            Some((KEYS, &made.key)),
            certificate.map(|c| (CERTIFICATES, c)),
        ];
        for (file, line) in lines.into_iter().flatten() {
            let before = self.account_file(file);
            let gap = if before.is_empty() || before.ends_with('\n') {
                ""
            } else {
                "\r\n"
            };
            let text = to_bytes(&format!("{gap}{line}\r\n"));
            disk::append_private(&self.files.user_root().join(file), &text)?;
        }
        Ok(())
    }
    pub(super) fn log_in(&mut self, name: &str, password: &str) {
        let read = |file| self.account_file(file);
        let account = Account::open(&read(CERTIFICATES), &read(KEYS), name, password);
        let login = &mut self.host.login;
        (login.account, login.refusal) = match account {
            Ok(account) => (Some(account), None),
            Err(refusal) => (None, Some(refusal)),
        };
    }
    /// A command of the login. False if it is one for scripts.
    pub(super) fn hear_login(&mut self, name: &str, args: &[Rc<str>]) -> bool {
        let Some(line) = self.host.line.filter(|_| self.host.mirrored) else {
            return false;
        };
        let start = name.get(..PREFIX.len());
        if !start.is_some_and(|start| start.eq_ignore_ascii_case(PREFIX)) {
            return false;
        }
        match name[PREFIX.len()..].to_ascii_lowercase().as_str() {
            "pokeclient" => self.show_account(line.address.ip()),
            "getchallengechunk" => {
                let login = &mut self.host.login;
                let piece = args.first().map_or("", |arg| arg);
                if login.asked.is_some() && login.heard.len() + piece.len() <= LONGEST {
                    login.heard.push_str(piece);
                }
            }
            "decryptchallenge" => self.prove_account(),
            _ => return false,
        }
        true
    }
    fn show_account(&mut self, server: IpAddr) {
        let Some(account) = &self.host.login.account else {
            return self.print(
                Level::Error,
                "This server wants a TribesNext account. Start with -online to log in.".into(),
            );
        };
        let Some(address) = address(server) else {
            return;
        };
        let certificate: Vec<_> = account.certificate.chars().collect();
        // The first digit isn't zero, or it would get lost on the way.
        let dice = random() | 1 << 63;
        let question = format!("{dice:x}{address}");
        for piece in certificate.chunks(PIECE) {
            self.tell_login("sendCertChunk", &piece.iter().collect::<String>());
        }
        self.tell_login("sendChallenge", &question);
        self.host.login.start_over();
        self.host.login.asked = Some(question);
    }
    /// The server has encrypted our question, followed by its own.
    fn prove_account(&mut self) {
        let login = &mut self.host.login;
        // One question, one answer. Otherwise a server could have anything
        // decrypted.
        let (Some(asked), Some(account)) = (login.asked.take(), &login.account) else {
            return;
        };
        let clear = account.decrypt(&std::mem::take(&mut login.heard));
        let Some(theirs) = clear
            .as_deref()
            .and_then(|clear| clear.strip_prefix(&asked))
        else {
            return self.print(
                Level::Error,
                "The login failed: the server didn't send back what we sent.".into(),
            );
        };
        let [least, most] = PAUSE;
        let pause = least + random() as u32 % (most - least);
        login.answer = Some((self.host.time + pause, theirs.into()));
    }
    /// Answer when it is time.
    pub(super) fn tick_login(&mut self) {
        let now = self.host.time;
        let answer = self.host.login.answer.take_if(|(due, _)| now >= *due);
        if let Some((_, answer)) = answer {
            self.tell_login("challengeResponse", &answer);
        }
    }
    fn tell_login(&mut self, name: &str, what: &str) {
        let name = self.mark(&format!("{PREFIX}{name}"));
        self.command_server(&[name, what.into()]);
    }
}
/// Nobody can guess this, unlike the numbers that scripts get.
fn random() -> u64 {
    getrandom::u64().expect("the system has random numbers")
}

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}
const CALLS: &[Row] = &[
    ("", "WONInit", |vm, _| {
        // Tests have a service of their own.
        vm.host.login.service = Service::real().filter(|_| !cfg!(test));
        ().into()
    }),
    ("", "WONStartLogin", |vm, a| {
        // It may be the new one.
        let _ = vm.save_account();
        vm.log_in(&a[0], &a[1]);
        ().into()
    }),
    // A status, a number, a code that scripts know, and a text for all others.
    ("", "WONLoginResult", |vm, _| {
        if vm.wait_for_account() {
            return "Waiting\tMaking your account. This can take a minute.".into();
        }
        match &vm.host.login.refusal {
            None => "OK\tLocal".into(),
            Some(Refusal::WrongPassword) => "Failed\t0\tWS_AuthServ_BadPassword".into(),
            Some(Refusal::NoAccount) => format!(
                "Failed\t0\t\tThis account isn't in user/{CERTIFICATES} and user/{KEYS}. Copy both from the GameData folder of a Tribes 2 where you have logged in."
            )
            .into(),
            Some(Refusal::Broken) => {
                format!("Failed\t0\t\tuser/{CERTIFICATES} or user/{KEYS} is damaged.").into()
            }
            Some(Refusal::Code(code)) => format!("Failed\t0\t{code}").into(),
            Some(Refusal::Told(text)) => format!("Failed\t0\t\t{text}").into(),
        }
    }),
    // Name, tag of a clan, where that goes, number. Then the count of clans.
    ("", "WONGetAuthInfo", |vm, _| match &vm.host.login.account {
        Some(account) => format!("{}\t\t0\t{}\n0\n", account.name, account.number).into(),
        None => "".into(),
    }),
];

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    // A separate program made these keys, signatures aside. The second private
    // number has an odd count of digits.
    pub const PUBLIC: &str = "\
Tester\t1234567\t10001\tbec5771e2d4816c8b0186b44a30e19561e56b4e678df656e1d83545cd962216d225c01f0d052487d3bd4b7ed838a224683dd88b109be350268e58103770848bb\tab12\r
Odd One\t7654321\t10001\tfb4f4175bcfd169bfc9516c973a7a79b075e4f4e0962bdf1bfd8acdd003558cc0500f74e7adf3ea2c563945b865dd41d2091e862070932ac45de3ec6937222f1\tab12\r
";
    pub const PRIVATE: &str = "\
Tester\t61b07b91ddf9b0e3a16da4e88836dec3d706f9db:fbd28862cd77521c68c6bdeb5f2e6da7bba92c268c39a9187225df329f12a94754bdfe34c586de4bcf58e2122f3d5fe806786e12e306da5459616d79ed16956b\r
Odd One\t4293f9f593a3aea64f96b07bc0071c19abff6f34:d7ceed39c9442f0adf1ca2ca672b8b010865d019aac4c93f521efa2c5f821969ba8930b7f6924912ff1588d8ec3e7cbcd371657ce947b347fbafd72b3b6b8c12\r
";

    #[test]
    fn rc4_gives_what_macos_gave() {
        let locked = rc4("0123456789abcdef0123456789abcdef01234567", b"Shazbot, foe");
        assert_eq!(hex(&locked), "b101bf845827aa14a78ca4c9");
    }

    /// What a server does with the key in a certificate.
    pub fn encrypt(certificate: &str, text: &str) -> String {
        let fields: Vec<_> = certificate.split('\t').collect();
        let [exponent, modulus] = [fields[2], fields[3]].map(|text| number(text).unwrap());
        let locked = number(text).unwrap().modpow(&exponent, &modulus);
        locked.to_str_radix(16)
    }
    #[test]
    fn accounts_open_with_their_password() {
        let open = |name, password| Account::open(PUBLIC, PRIVATE, name, password);
        for (name, password) in [("tester", "secret"), ("Odd One", "word")] {
            let account = open(name, password).ok().unwrap();
            let locked = encrypt(&account.certificate, "c0ffee");
            assert_eq!(account.decrypt(&locked).unwrap(), "c0ffee");
            assert_eq!(account.decrypt("no number"), None);
        }
        let refusal = |name, password| open(name, password).err();
        assert_eq!(refusal("Tester", "word"), Some(Refusal::WrongPassword));
        assert_eq!(refusal("Nobody", "word"), Some(Refusal::NoAccount));
        // The files don't belong together.
        let other = PUBLIC.replace("bec5", "bec7");
        let broken = Account::open(&other, PRIVATE, "Tester", "secret").err();
        assert_eq!(broken, Some(Refusal::Broken));
        let zero = "Tester\t1\t0\t0\t0";
        let broken = Account::open(zero, PRIVATE, "Tester", "secret").err();
        assert_eq!(broken, Some(Refusal::Broken));
    }
}
