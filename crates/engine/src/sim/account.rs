//! Making an account at TribesNext, who agreed on 27 December 2026 as long as
//! nobody floods their server. So nothing here tries again by itself.
//! docs/internet-servers.md describes the steps.
use super::{
    login::{lock, number, sha1, Refusal},
    methods::{add_rows, Row},
    Sim,
};
use crate::clock::Instant;
use crate::{
    draw::Platform,
    vm::{from_bytes, to_bytes, Level, Vm},
};
use num_bigint::BigUint;
use std::{
    io::{self, Read, Write},
    net::{SocketAddr, TcpStream, ToSocketAddrs},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{channel, Receiver, TryRecvError},
        Arc,
    },
    thread,
    time::Duration,
};

/// The longest that the original makes.
const KEY_BITS: u32 = 1024;
/// Letters in a name and in a password, by the rules of the service and the
/// width of the original's fields.
const NAME: [usize; 2] = [4, 16];
const PASSWORD: [usize; 2] = [6, 16];
const PATIENCE: Duration = Duration::from_secs(30);
/// The service doesn't say when it is done, so a pause tells.
const SILENCE: Duration = Duration::from_millis(700);
/// No answer is longer than this, in bytes.
const LONGEST: usize = 16 * 1024;
/// From one attempt to the next. This also holds up scripts that ask in a loop.
const PAUSE: Duration = Duration::from_secs(60);
/// Part of the value that proves the password to the service.
const SALT: &str = "3.14159265";

const PAGE: &str = "www.tribesnext.com:80";
/// The key of the service in the patch, in hexadecimal.
const EXPONENT: u8 = 3;
const MODULUS: &str = include_str!("account_key.txt");

/// Who makes accounts, and how to know their signature.
#[derive(Clone)]
pub(super) struct Service {
    /// The web server that knows the address of the service.
    pub page: String,
    pub key: PublicKey,
}
#[derive(Clone)]
pub(super) struct PublicKey {
    pub exponent: BigUint,
    pub modulus: BigUint,
}
impl PublicKey {
    /// Whether the owner of the key has signed a text.
    pub fn has_signed(&self, text: &str, signature: &str) -> bool {
        let sum = number(signature).map(|sign| sign.modpow(&self.exponent, &self.modulus));
        sum.is_some() && sum == number(&sha1(text))
    }
}
pub(super) struct Key {
    pub public: PublicKey,
    pub private: BigUint,
}
impl Key {
    /// `None` if the system can't.
    pub fn new(platform: &dyn Platform) -> Option<Self> {
        let data = platform.new_rsa_key(KEY_BITS)?;
        // A sequence: version, modulus, both exponents, and more.
        let (_, mut rest) = split(&data)?;
        let mut next = || {
            let (after, number) = split(rest)?;
            rest = after;
            Some(BigUint::from_bytes_be(number))
        };
        let [_, modulus, exponent, private] = [next()?, next()?, next()?, next()?];
        let public = PublicKey { exponent, modulus };
        Some(Self { public, private })
    }
    /// What only the owner can do.
    pub fn sign(&self, text: &str) -> Option<String> {
        let signature = number(&sha1(text))?.modpow(&self.private, &self.public.modulus);
        Some(signature.to_str_radix(16))
    }
}
/// What follows the first item of DER data, and what is in it.
fn split(data: &[u8]) -> Option<(&[u8], &[u8])> {
    let (first, rest) = data.get(1..)?.split_first()?;
    let (length, rest) = match first {
        0..0x80 => (usize::from(*first), rest),
        _ => {
            let (length, rest) = rest.split_at_checked(usize::from(first & 0x7f))?;
            (length.iter().fold(0, |n, b| n << 8 | usize::from(*b)), rest)
        }
    };
    rest.split_at_checked(length).map(|(own, rest)| (rest, own))
}

/// The lines for the two files.
pub(super) struct Made {
    /// `None` if we don't know what the service did.
    pub certificate: Option<String>,
    pub key: String,
}
/// An account that isn't ready yet.
pub(super) struct Making {
    answer: Receiver<Result<Made, Refusal>>,
    decided: Decided,
}
/// Set by whoever is first: the work, when it asks for the account and there is
/// no way back, or the player who leaves before that.
type Decided = Arc<AtomicBool>;

fn code(code: &'static str) -> Refusal {
    Refusal::Code(code)
}
fn timed_out(_: io::Error) -> Refusal {
    code("WS_TimedOut")
}
fn told(text: &str) -> Refusal {
    Refusal::Told(text.into())
}

/// Send something and wait for the answer. A failure before the answer began is
/// an error, and a connection that ends early isn't.
fn ask(address: &SocketAddr, text: &str) -> io::Result<String> {
    let begin = Instant::now();
    let mut stream = TcpStream::connect_timeout(address, PATIENCE)?;
    stream.set_write_timeout(Some(PATIENCE))?;
    stream.write_all(&to_bytes(text))?;
    let (mut heard, mut piece) = (Vec::new(), [0; 1024]);
    while heard.len() < LONGEST && begin.elapsed() < PATIENCE {
        let wait = if heard.is_empty() { PATIENCE } else { SILENCE };
        stream.set_read_timeout(Some(wait))?;
        match stream.read(&mut piece) {
            Ok(0) => break,
            Ok(count) => heard.extend_from_slice(&piece[..count]),
            Err(_) if !heard.is_empty() => break,
            Err(error) => return Err(error),
        }
    }
    if heard.is_empty() {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(from_bytes(&heard).trim().into())
}

/// What a web page says, without its header. The old version of HTTP doesn't let
/// the server cut the page into chunks.
pub(super) fn fetch(host: &str, path: &str) -> io::Result<String> {
    let name = host.trim_end_matches(":80");
    let question = format!("GET {path} HTTP/1.0\r\nHost: {name}\r\nConnection: close\r\n\r\n");
    let address = resolve(host).ok_or(io::ErrorKind::NotFound)?;
    let page = ask(&address, &question)?;
    let (header, body) = page.split_once("\r\n\r\n").unwrap_or((&page, ""));
    let status = header.split_whitespace().nth(1);
    if status != Some("200") {
        return Err(io::Error::other("the page isn't there"));
    }
    Ok(body.into())
}

/// The first of its addresses that the login can deal with.
fn resolve(name: &str) -> Option<SocketAddr> {
    name.to_socket_addrs().ok()?.find(SocketAddr::is_ipv4)
}

impl Service {
    pub fn real() -> Option<Self> {
        let key = PublicKey {
            exponent: EXPONENT.into(),
            modulus: number(MODULUS.trim())?,
        };
        Some(Self {
            page: PAGE.into(),
            key,
        })
    }
    /// The web server isn't trusted. The address has to be signed.
    fn find(&self) -> Result<SocketAddr, Refusal> {
        let body = fetch(&self.page, "/auth").map_err(timed_out)?;
        let signed = body.lines().find_map(|line| line.trim().split_once('\t'));
        signed
            .filter(|(address, signature)| self.key.has_signed(address, signature))
            .and_then(|(address, _)| resolve(address))
            .ok_or_else(|| told("The address of the account service isn't signed by TribesNext."))
    }
    fn make(
        &self,
        platform: &dyn Platform,
        name: &str,
        password: &str,
        decided: &Decided,
    ) -> Result<Made, Refusal> {
        let address = self.find()?;
        let answer = ask(&address, &format!("NAME\t{name}\n")).map_err(timed_out)?;
        match answer.as_str() {
            "SUCCESS" => {}
            "TAKEN" => return Err(code("WS_DBProxyServ_UserExists")),
            "TOOSHORT" | "TOOLONG" | "INVALID" => {
                return Err(told("The service doesn't accept this name."))
            }
            _ => return Err(told("The service gave an answer that we don't know.")),
        }
        // The files of the original can't hold an odd count of digits.
        let mut keys = std::iter::repeat_with(|| Key::new(platform))
            .take(100)
            .flatten();
        let key = keys.find(|key| key.private.to_str_radix(16).len() % 2 == 0);
        let key = key.ok_or_else(|| told("This computer couldn't make a key."))?;
        let locked = lock(&key.private.to_str_radix(16), password)
            .ok_or_else(|| told("This computer couldn't encrypt the key."))?;
        let [exponent, modulus] =
            [&key.public.exponent, &key.public.modulus].map(|n| n.to_str_radix(16));
        let proof = sha1(&format!("{SALT}{}{password}", name.to_ascii_lowercase()));
        let wish = format!("{name}\t{exponent}\t{modulus}\t{locked}\t{proof}");
        let signature = key
            .sign(&wish)
            .ok_or_else(|| told("This computer couldn't sign the name."))?;
        let own = format!("{name}\t{locked}");
        if decided.swap(true, Ordering::Relaxed) {
            return Err(told("The game was left."));
        }
        let answer = ask(&address, &format!("SIGN\t{wish}\t{signature}\n"));
        // Whatever happened, the key could be all that is left of an account.
        let unclear = Made {
            certificate: None,
            key: own.clone(),
        };
        let Ok(answer) = answer else {
            return Ok(unclear);
        };
        match answer.as_str() {
            "REJECTED" => {
                return Err(told(
                    "The service made no account. It allows one a week for each connection, and five in total.",
                ))
            }
            "INVALIDNAME" => return Err(code("WS_DBProxyServ_UserExists")),
            "SIGNERROR" => return Err(told("The service couldn't read our request.")),
            _ => {}
        }
        // Name, number, key and signature.
        let fields: Vec<_> = answer.split('\t').collect();
        let good = answer.lines().count() == 1
            && fields.len() == 5
            && fields[0].eq_ignore_ascii_case(name)
            && fields[1].bytes().all(|b| b.is_ascii_digit())
            && number(fields[2]).as_ref() == Some(&key.public.exponent)
            && number(fields[3]).as_ref() == Some(&key.public.modulus)
            && self.key.has_signed(&fields[..4].join("\t"), fields[4]);
        if !good {
            return Ok(unclear);
        }
        Ok(Made {
            certificate: Some(answer),
            key: own,
        })
    }
}

impl Vm<Sim> {
    fn create_account(&mut self, name: &str, password: &str) {
        if self.host.login.unsaved.is_some() {
            return self.finish_account(password);
        }
        let name = name.trim();
        let fits = |text: &str, [least, most]: [usize; 2]| {
            (least..=most).contains(&text.len()) && text.bytes().all(|b| (b' '..=b'~').contains(&b))
        };
        let refusal = if !fits(name, NAME) {
            Some("The name needs 4 to 16 plain letters or digits.")
        } else if !fits(password, PASSWORD) {
            Some("The password needs 6 to 16 plain characters.")
        } else if self.has_account(name) {
            Some("You already have this account. Log in with it.")
        } else if self.host.login.service.is_none() {
            Some("Accounts can only be made in the login window.")
        } else if self.host.login.making.is_some()
            || matches!(self.host.login.tried, Some(tried) if tried.elapsed() < PAUSE)
        {
            Some("Please wait a minute before the next attempt.")
        } else {
            None
        };
        let refusal = refusal.map(told).or_else(|| {
            let error = self.make_room_for_account().err()?;
            Some(Refusal::Told(format!(
                "There would be no way to save the account: {error}"
            )))
        });
        let login = &mut self.host.login;
        login.account = None;
        login.refusal = refusal;
        let Some(service) = login.service.clone().filter(|_| login.refusal.is_none()) else {
            return;
        };
        let (sender, answer) = channel();
        let decided = Decided::default();
        let making = Making {
            answer,
            decided: decided.clone(),
        };
        (login.making, login.tried) = (Some(making), Some(Instant::now()));
        login.password = password.into();
        let (name, password) = (name.to_owned(), password.to_owned());
        let platform = self.platform;
        // Without a thread nobody answers, and that is an answer too.
        let work = move || sender.send(service.make(platform, &name, &password, &decided));
        let _ = thread::Builder::new().spawn(work);
    }
    /// Whether the service is still at work. If it is done, log in.
    pub(super) fn wait_for_account(&mut self) -> bool {
        let Some(making) = &self.host.login.making else {
            return false;
        };
        let made = match making.answer.try_recv() {
            Ok(made) => made,
            Err(TryRecvError::Empty) => return true,
            Err(TryRecvError::Disconnected) => Err(told("Something went wrong.")),
        };
        self.host.login.making = None;
        let password = std::mem::take(&mut self.host.login.password);
        match made {
            Err(refusal) => self.host.login.refusal = Some(refusal),
            Ok(made) => {
                self.host.login.unsaved = Some(made);
                self.finish_account(&password);
            }
        }
        false
    }
    /// Save the new account and log in.
    fn finish_account(&mut self, password: &str) {
        let made = self.host.login.unsaved.as_ref();
        let certificate = made.and_then(|made| made.certificate.clone());
        let refusal = match (self.save_account(), certificate) {
            (Err(error), _) => Refusal::Told(format!(
                "Couldn't save the new account: {error}. Don't quit the game. Once that is solved, submit again. This only saves it."
            )),
            (Ok(()), Some(certificate)) => {
                let name = certificate.split('\t').next().unwrap_or_default();
                return self.log_in(name, password);
            }
            (Ok(()), None) => told(
                "The service gave no proper answer, so the account may exist or not. Your key is in user/private.store. Keep that file.",
            ),
        };
        self.host.login.refusal = Some(refusal);
    }
    /// The service won't give it again, so it stays here until it is saved.
    pub(super) fn save_account(&mut self) -> io::Result<()> {
        if let Some(made) = &self.host.login.unsaved {
            self.keep_account(made)?;
        }
        self.host.login.unsaved = None;
        Ok(())
    }
    /// The game ends. An account that the service may be making is worth the
    /// wait, because its key is nowhere else.
    pub fn keep_last_account(&mut self) {
        let making = self.host.login.making.take();
        if let Some(making) = making.filter(|m| m.decided.swap(true, Ordering::Relaxed)) {
            self.print(Level::Info, "Waiting for the new account…".into());
            if let Ok(Ok(made)) = making.answer.recv() {
                self.host.login.unsaved = Some(made);
            }
        }
        if let Err(error) = self.save_account() {
            self.print(Level::Error, format!("Couldn't save the account: {error}"));
        }
    }
}

pub(super) fn register(vm: &mut Vm<Sim>) {
    add_rows(vm, CALLS);
}
/// The name of the warrior, the CD key and the email are of no use today.
const CALLS: &[Row] = &[
    ("", "WONStartCreateAccount", |vm, a| {
        vm.create_account(&a[0], &a[2]);
        ().into()
    }),
    // The boot script calls this when the login window goes, before any mod runs.
    ("", "WONDisableFutureCalls", |vm, _| {
        vm.host.login.service = None;
        ().into()
    }),
];
