//! Where a name on the web may lead: not into this computer or the network it stands in. A list, or a page that leads on, is a stranger's word, and a
//! name in it can stand for a router or a printer as well as for a server.
//!
//! Looked at **where the connection is made** ([`Guard`]): what the name is resolved to is what is connected to, so a name that is one thing when it is asked and another
//! a moment later gains nothing. Only the host the person typed themself may lie near ([`Guard::home`]), and it is told whether the address that answered did ([`Door`]).
//!
//! **Behind a proxy** that looks names up itself, this program does not make the connection and cannot tell where it ends. Nothing is fetched through one but the very
//! address the person typed and what GitHub's own hosts have ([`super::web`]).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ureq::config::Config;
use ureq::http::Uri;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{ConnectionDetails, Connector, DefaultConnector, NextTimeout, Transport};

/// Whether an address is one of the whole internet's.
pub type IsFar = fn(SocketAddr) -> bool;

/// What looks a name up.
pub type Names = fn(&Uri, &Config, NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error>;

/// The system's own names.
pub fn system(uri: &Uri, config: &Config, timeout: NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
    DefaultResolver::default().resolve(uri, config, timeout)
}

/// Whether `address` is one of the whole internet's: none of this computer, a home network, a provider's inside, a group or an example.
pub fn is_far(address: SocketAddr) -> bool {
    match address.ip() {
        IpAddr::V4(ip) => far_4(ip),
        IpAddr::V6(ip) => far_6(ip),
    }
}

fn far_4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    let near = matches!(
        (a, b, c),
        (0 | 10 | 127 | 224.., ..)
            | (100, 64..=127, _)
            | (169, 254, _)
            | (172, 16..=31, _)
            | (192, 0, 0 | 2)
            | (192, 88, 99)
            | (192, 168, _)
            | (198, 18 | 19, _)
            | (198, 51, 100)
            | (203, 0, 113)
    );
    !near
}

fn far_6(ip: Ipv6Addr) -> bool {
    let [a, b, c, d, e, f, g, h] = ip.segments();
    let within = |high: u16, low: u16| {
        let ([a, b], [c, d]) = (high.to_be_bytes(), low.to_be_bytes());
        far_4(Ipv4Addr::new(a, b, c, d))
    };
    match (a, b) {
        // An address of the older kind within one of the newer: written so, translated, or tunnelled.
        (0, 0) if (c, d, e, f) == (0, 0, 0, 0xffff) => within(g, h),
        (0x64, 0xff9b) if (c, d, e, f) == (0, 0, 0, 0) => within(g, h),
        (0x2002, _) => within(b, c),
        (0x2001, 0..=0x1ff | 0xdb8) => false,
        (0x3fff, 0..=0xfff) => false,
        _ => (0x2000..0x4000).contains(&a),
    }
}

/// That a name leads into this computer or its network.
#[derive(Debug)]
pub struct Near;

impl std::fmt::Display for Near {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("it leads into this computer or its own network")
    }
}

impl std::error::Error for Near {}

/// Looks names up, and holds back what lies near.
#[derive(Clone, Debug)]
pub struct Guard {
    pub is_far: IsFar,
    /// The host, with its port where one is given, that may lie near.
    pub home: Option<String>,
    /// Whether the address that answered did ([`Door`]).
    pub was_near: Arc<AtomicBool>,
    /// The proxy's host and port: it may lie anywhere, as the system's settings say where it is.
    pub proxy: Option<(String, u16)>,
    pub names: Names,
}

impl Guard {
    /// Those of `all` that lie far away, or near.
    fn those(&self, all: &ResolvedSocketAddrs, far: bool) -> ResolvedSocketAddrs {
        let mut those = self.empty();
        all.iter().filter(|a| (self.is_far)(**a) == far).for_each(|a| those.push(*a));
        those
    }

    /// Whether `uri`'s host is one that may lie near.
    fn is_home(&self, uri: &Uri) -> bool {
        self.home.as_deref().zip(uri.authority()).is_some_and(|(home, at)| at.as_str().eq_ignore_ascii_case(home))
    }

    fn is_proxy(&self, uri: &Uri) -> bool {
        self.proxy.as_ref().is_some_and(|(host, port)| uri.host() == Some(host) && uri.port_u16().is_none_or(|p| p == *port))
    }
}

impl Resolver for Guard {
    fn resolve(&self, uri: &Uri, config: &Config, timeout: NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let found = (self.names)(uri, config, timeout)?;
        if self.is_proxy(uri) || self.is_home(uri) {
            return Ok(found);
        }
        let far = self.those(&found, true);
        if far.is_empty() { Err(ureq::Error::Other(Box::new(Near))) } else { Ok(far) }
    }
}

/// Makes the connection, and tells of a host that may lie near whether the address that answered does. A name can have both kinds of address: those far away are tried
/// first, and the near ones where none of them answers.
#[derive(Debug)]
pub struct Door {
    pub guard: Arc<Guard>,
    pub inner: DefaultConnector,
}

impl Connector for Door {
    type Out = Box<dyn Transport>;

    fn connect(&self, details: &ConnectionDetails, chained: Option<()>) -> Result<Option<Self::Out>, ureq::Error> {
        if details.config.proxy().is_some() || !self.guard.is_home(details.uri) {
            return self.inner.connect(details, chained);
        }
        let mut why = None;
        for far in [true, false] {
            let addrs = self.guard.those(&details.addrs, far);
            if addrs.is_empty() {
                continue;
            }
            let these = ConnectionDetails {
                uri: details.uri,
                addrs,
                config: details.config,
                request_level: details.request_level,
                resolver: details.resolver,
                now: (details.current_time)(),
                timeout: details.timeout,
                current_time: Arc::clone(&details.current_time),
                run_connector: Arc::clone(&details.run_connector),
                register_shutdown: Arc::clone(&details.register_shutdown),
            };
            match self.inner.connect(&these, None) {
                Ok(made) => {
                    self.guard.was_near.store(!far, Ordering::Relaxed);
                    return Ok(made);
                }
                Err(e) => why = Some(e),
            }
        }
        Err(why.unwrap_or(ureq::Error::HostNotFound))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_the_whole_internet_has_is_far() {
        let far = |ip: &str| is_far(SocketAddr::new(ip.parse().unwrap(), 443));
        for ip in [
            "140.82.121.4",
            "100.128.0.1",
            "172.32.0.1",
            "192.167.1.1",
            "2606:50c0:8000::153",
            "64:ff9b::8c52:7904",
            "::ffff:140.82.121.4",
            "2002:8c52:7904::1",
        ] {
            assert!(far(ip), "{ip}");
        }
        for ip in [
            "0.0.0.0",
            "10.0.0.1",
            "100.64.0.1",
            "127.0.0.1",
            "127.9.9.9",
            "169.254.169.254",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "198.18.0.1",
            "224.0.0.251",
            "255.255.255.255",
            "::",
            "::1",
            "::ffff:127.0.0.1",
            "::ffff:192.168.1.1",
            "::127.0.0.1",
            "64:ff9b::a00:1",
            "64:ff9b:1::1",
            "2002:c0a8:101::1",
            "2001::1",
            "2001:db8::1",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "fec0::1",
            "ff02::fb",
        ] {
            assert!(!far(ip), "{ip}");
        }
    }
}
