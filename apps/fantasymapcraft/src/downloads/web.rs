//! Fetching one file from the web into memory, for [`super`]: a list of packages, or a package.
//!
//! Not by `craft-update`, which follows every redirect: an address that a person gave must not send this program to a host they know nothing of
//! ([`Leads::OnePlace`], of which GitHub's own hosts are one), and nothing but what they typed may lead into their own network ([`super::near`]). It is the same `ureq` beneath, with the same certificates and proxy.
//!
//! **Bounded**: `https` alone, five redirects, so many bytes and no more whatever the server says, and a time for each step, so that one that sends a
//! little now and then ends too. **What a request says** is the address, the program and its version ([`crate::updates::AGENT`]), and nothing else: no cookie, no page
//! it came from.

use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use fantasymapcraft_pack::list::{host, is_github, is_one_place};
use ureq::unversioned::transport::DefaultConnector;

use super::near::{self, Door, Guard, IsFar, Names, Near};

/// How far an address may lead on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leads {
    /// What comes is held to a signature.
    Anywhere,
    /// Within its host, and by GitHub's own step to where it keeps its files.
    OnePlace,
}

/// What is asked for.
#[derive(Clone, Copy, Debug)]
pub struct Ask<'a> {
    pub address: &'a str,
    pub leads: Leads,
    /// The person typed this very host, or it was near when they did: it may lie in their own network.
    pub typed: bool,
    pub bounds: Bounds,
}

/// What came.
#[derive(Debug, PartialEq, Eq)]
pub struct Got {
    pub bytes: Vec<u8>,
    /// Where it was found, after all that led on.
    pub at: String,
    /// The host that was asked lies on this computer or in its network.
    pub near: bool,
}

/// Why nothing was fetched.
#[derive(Debug, PartialEq, Eq)]
pub enum NotGot {
    Stopped,
    NotThere,
    /// It leads on to this address at another host.
    Elsewhere(String),
    /// It leads on to an address without `https`.
    Insecure,
    /// It is, or leads, to this computer or its own network.
    Near,
    /// Only a proxy could say where this host lies, and nobody typed it.
    ByProxy(String),
    /// The proxy that is set is of a kind this program cannot ask.
    Socks,
    TooSlow,
    TooLarge,
    /// In the network's words.
    NoAnswer(String),
}

/// What one file may take.
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub bytes: u64,
    /// For all of its content.
    pub time: Duration,
}

const REDIRECTS: usize = 5;
/// The longest address that is led to: those of files that are signed for a moment are long.
const LONGEST: usize = 8000;

/// What asks.
#[derive(Clone, Copy, Debug)]
pub struct Web {
    /// Whether this computer may be asked without `https`: tests alone.
    pub plain: bool,
    pub is_far: IsFar,
    pub names: Names,
    /// The proxy that is set, if one is.
    pub proxy: fn() -> Option<ureq::Proxy>,
    /// Between two pieces of an answer.
    pub pause: Duration,
}

impl Default for Web {
    fn default() -> Web {
        Web { plain: false, is_far: near::is_far, names: near::system, proxy: craft_update::proxy::pick, pause: Duration::from_secs(20) }
    }
}

impl Web {
    /// What asks `at`; `home`: its host may lie near, which `was_near` hears; `itself`: it is the very address that was typed.
    fn agent(&self, at: &str, time: Duration, (home, itself): (bool, bool), was_near: &Arc<AtomicBool>) -> Result<ureq::Agent, NotGot> {
        let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
        let uri: ureq::http::Uri = at.parse().map_err(|_| NotGot::NoAnswer("it is no address".to_owned()))?;
        // None for a host that is said to be asked without it.
        let proxy = (self.proxy)().filter(|p| !p.is_no_proxy(&uri));
        if proxy.as_ref().is_some_and(crate::updates::is_socks) {
            return Err(NotGot::Socks);
        }
        // It connects, and by its own lookup.
        if proxy.is_some() && !itself && !is_github(host(at)) {
            return Err(NotGot::ByProxy(host(at).to_owned()));
        }
        let guard = Arc::new(Guard {
            is_far: self.is_far,
            home: home.then(|| host(at).to_owned()),
            was_near: Arc::clone(was_near),
            proxy: proxy.as_ref().map(|p| (p.host().to_owned(), p.port())),
            names: self.names,
        });
        let config = ureq::Agent::config_builder()
            .tls_config(tls)
            .proxy(proxy)
            .https_only(!self.plain)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .accept_encoding("identity")
            .user_agent(crate::updates::AGENT)
            .timeout_resolve(Some(Duration::from_secs(10)))
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_response(Some(self.pause))
            .timeout_per_read(Some(self.pause))
            .timeout_recv_body(Some(time))
            .build();
        let door = Door { guard: Arc::clone(&guard), inner: DefaultConnector::default() };
        Ok(ureq::Agent::with_parts(config, door, (*guard).clone()))
    }

    /// The file that is asked for. `progress` hears how much is here, and how much there is, where the server says so.
    pub fn get(&self, ask: Ask<'_>, stop: &AtomicBool, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<Got, NotGot> {
        let near = Arc::new(AtomicBool::new(false));
        let mut at = ask.address.to_owned();
        for step in 0..=REDIRECTS {
            if stop.load(Ordering::Relaxed) {
                return Err(NotGot::Stopped);
            }
            // Where it leads on within the host that was typed, that may lie near only if it did to begin with: its name may be another's a moment later.
            let home = ask.typed && host(&at).eq_ignore_ascii_case(host(ask.address)) && (step == 0 || near.load(Ordering::Relaxed));
            let mut answer = self.agent(&at, ask.bounds.time, (home, ask.typed && step == 0), &near)?.get(&at).call().map_err(|e| failed(&e))?;
            let header = |name: &str| answer.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
            match answer.status().as_u16() {
                200 => {
                    let says = header("content-length").and_then(|n| n.parse::<u64>().ok());
                    if says.is_some_and(|n| n > ask.bounds.bytes) {
                        return Err(NotGot::TooLarge);
                    }
                    // Held to the bound below; the library's own is only behind it.
                    let reader = answer.body_mut().with_config().limit(ask.bounds.bytes.saturating_add(1 << 20)).reader();
                    let bytes = read(reader, ask.bounds.bytes, stop, &mut |done| progress(done, says))?;
                    return Ok(Got { bytes, at, near: near.load(Ordering::Relaxed) });
                }
                301 | 302 | 303 | 307 | 308 => {
                    let to = header("location").and_then(|to| join(&at, &to)).ok_or_else(|| NotGot::NoAnswer("it leads on to no address".to_owned()))?;
                    if !(to.starts_with("https://") || self.plain && to.starts_with("http://127.0.0.1:")) {
                        return Err(NotGot::Insecure);
                    }
                    if ask.leads == Leads::OnePlace && !is_one_place(host(&at), host(&to)) {
                        return Err(NotGot::Elsewhere(to));
                    }
                    at = to;
                }
                404 | 410 => return Err(NotGot::NotThere),
                other => return Err(NotGot::NoAnswer(format!("{} answered HTTP {other}", host(&at)))),
            }
        }
        Err(NotGot::NoAnswer("it leads on again and again".to_owned()))
    }
}

/// All of `from`, at most `most` bytes.
pub fn read(mut from: impl Read, most: u64, stop: &AtomicBool, progress: &mut dyn FnMut(u64)) -> Result<Vec<u8>, NotGot> {
    let (mut all, mut part) = (Vec::new(), vec![0u8; 64 << 10]);
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(NotGot::Stopped);
        }
        let read = match from.read(&mut part) {
            Ok(read) => read,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => {
                let slow = e.kind() == std::io::ErrorKind::TimedOut
                    || e.get_ref().and_then(|e| e.downcast_ref()).is_some_and(|e| matches!(e, ureq::Error::Timeout(_)));
                return Err(if slow { NotGot::TooSlow } else { NotGot::NoAnswer(e.to_string()) });
            }
        };
        let Some(piece) = part.get(..read).filter(|p| !p.is_empty()) else { return Ok(all) };
        if (all.len() + piece.len()) as u64 > most {
            return Err(NotGot::TooLarge);
        }
        all.extend_from_slice(piece);
        progress(all.len() as u64);
    }
}

fn failed(e: &ureq::Error) -> NotGot {
    match e {
        ureq::Error::Timeout(_) => NotGot::TooSlow,
        ureq::Error::Other(why) if why.is::<Near>() => NotGot::Near,
        e => NotGot::NoAnswer(e.to_string()),
    }
}

/// Where `to`, said by the page at `at`, is. `None` where it is no address, or has a name or a password in it.
fn join(at: &str, to: &str) -> Option<String> {
    let to = to.split('#').next()?.trim();
    let (scheme, rest) = at.split_once("://")?;
    let path = rest.split('?').next()?;
    let whole = if to.contains("://") && !to.starts_with('/') {
        let (scheme, rest) = to.split_once("://")?;
        format!("{}://{rest}", scheme.to_ascii_lowercase())
    } else if let Some(rest) = to.strip_prefix("//") {
        format!("{scheme}://{rest}")
    } else if to.starts_with('/') {
        format!("{scheme}://{}{to}", host(at))
    } else {
        let folder = path.rsplit_once('/').map_or(path, |(folder, _)| folder);
        format!("{scheme}://{folder}/{to}")
    };
    let fine = !to.is_empty() && whole.len() <= LONGEST && whole.bytes().all(|b| b.is_ascii_graphic() && b != b'\\') && !host(&whole).is_empty();
    (fine && !host(&whole).contains('@')).then_some(whole)
}
