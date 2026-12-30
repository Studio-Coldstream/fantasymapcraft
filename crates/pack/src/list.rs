//! A list of packages to download (docs/pack-format.md §11): what a program shows of packages it has not fetched, and where each lies. And the
//! addresses a person gives of such a list ([`Address`]).
//!
//! **A list is a stranger's word**, but for the project's own, which is signed. Each entry is read by itself: one that this program cannot read, or that says
//! what no package can be, is left out and counted, so a later list still serves an older program. Of a package only the SHA-256 is
//! gone by; everything else is for the eye, and is told anew from the package itself once it is here.
//!
//! **Where a package may lie.** Beside its list, or at an address of its own. The second is followed only for the project's own list, or where it is on
//! the list's own host or on GitHub, whose releases are where most makers put theirs ([`Address::file`]): a list cannot send a person's program to somebody else.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use fantasymapcraft_base::{io::Name, unwritable};
use serde::Deserialize;

use crate::check::{len64, name};
use crate::manifest::{MAX_LICENCE, licence_ok};
use crate::outside::check_pack_id;
use crate::{Mode, Pack, PackId, Sha256};

/// What a list says it is.
pub const FORMAT: &str = "fantasymapcraft-package-list";
pub const VERSION: u32 = 1;
/// A list's name where an address names only its folder.
pub const FILE_NAME: &str = "packages.toml";
/// What the name of a package's file ends in.
const ENDING: &str = ".fmpack";
/// The largest list.
pub const MAX_LIST_BYTES: u64 = 4 << 20;
/// The most entries that are read; those after them are not shown ([`PackageList::more`]).
pub const MAX_ENTRIES: usize = 1000;
/// The largest package's file.
pub const MAX_PACKAGE_BYTES: u64 = 32 << 20;
/// The largest little picture, as the bytes of its PNG file, and its longer side in pixels.
pub const MAX_PREVIEW_BYTES: usize = 16 << 10;
pub const MAX_PREVIEW_SIDE: u32 = 640;
/// The most characters of who made a package, and of why one was withdrawn.
const MAX_WORDS: usize = 200;
/// More things of a kind than a package can have.
const MAX_THINGS: u32 = 10_000;
/// The longest address.
pub const MAX_ADDRESS: usize = 1000;

/// GitHub, where most makers put their packages, and the hosts it keeps files at: a link to a release's file, or to one in a repository, leads on from the first to
/// one of the others by GitHub's own doing, so that step is no step to somebody else.
const GITHUB: &str = "github.com";
const GITHUB_FILES: [&str; 4] =
    ["media.githubusercontent.com", "objects.githubusercontent.com", "raw.githubusercontent.com", "release-assets.githubusercontent.com"];

/// Whether `at` is GitHub or one of the hosts it keeps files at.
pub fn is_github(at: &str) -> bool {
    at.eq_ignore_ascii_case(GITHUB) || GITHUB_FILES.iter().any(|name| at.eq_ignore_ascii_case(name))
}

/// Whether an address at the host `from` may lead on to one at `to` without a question.
pub fn is_one_place(from: &str, to: &str) -> bool {
    let is = |host: &str, name: &str| host.eq_ignore_ascii_case(name);
    is(from, to) || is(from, GITHUB) && GITHUB_FILES.iter().any(|name| is(to, name))
}

/// A list, as far as this program can read it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PackageList {
    /// Rises with every change of the project's own list, so that an old one is not taken for the newest.
    pub number: u32,
    pub entries: Vec<Entry>,
    /// How many entries say what this program cannot read, or no package can be.
    pub left_out: usize,
    /// There are more than [`MAX_ENTRIES`].
    pub more: bool,
}

/// What a list says of one version of a package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: PackId,
    pub version: u32,
    pub name: String,
    pub maker: String,
    pub licence: String,
    /// Each once, in the order World, City, Battle.
    pub modes: Vec<Mode>,
    pub symbols: u32,
    pub papers: u32,
    pub looks: u32,
    /// Borders of title boxes.
    pub borders: u32,
    /// The length and the SHA-256 of its file.
    pub bytes: u64,
    pub sha256: Sha256,
    pub file: PackageFile,
    /// The bytes of a PNG, not looked into yet.
    pub preview: Option<Vec<u8>>,
    /// Why it is offered no more.
    pub withdrawn: Option<String>,
}

/// Where a list says a package lies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PackageFile {
    /// Beside the list: the folders below its own, and the file's name.
    Beside(Vec<Name>),
    /// An `https` address.
    At(String),
}

/// Why nothing of a list can be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotAList {
    /// It is none, in the words of what reads it.
    Other(String),
    /// Only a later program can read it.
    Newer,
}

#[derive(Deserialize)]
struct RawEntry {
    id: PackId,
    version: u32,
    name: String,
    maker: String,
    licence: String,
    modes: Vec<Mode>,
    #[serde(default)]
    symbols: u32,
    #[serde(default)]
    papers: u32,
    #[serde(default)]
    looks: u32,
    #[serde(default)]
    borders: u32,
    bytes: u64,
    sha256: Sha256,
    file: String,
    #[serde(default)]
    preview: Option<String>,
    #[serde(default)]
    withdrawn: Option<String>,
}

fn readable(text: &str, max: usize) -> bool {
    !text.trim().is_empty() && text.chars().count() <= max && !text.chars().any(unwritable)
}

impl RawEntry {
    fn checked(mut self) -> Option<Entry> {
        self.modes.sort_unstable();
        self.modes.dedup();
        let words = name("name", &self.name).is_ok() && readable(&self.name, MAX_WORDS) && readable(&self.maker, MAX_WORDS);
        let licence = len64(self.licence.len()) <= MAX_LICENCE && licence_ok(&self.licence);
        let withdrawn = self.withdrawn.as_ref().is_none_or(|why| readable(why, MAX_WORDS));
        let counts = [self.symbols, self.papers, self.looks, self.borders];
        let has = counts.iter().any(|n| *n > 0) && counts.iter().all(|n| *n <= MAX_THINGS) && !self.modes.is_empty();
        let itself = check_pack_id(&self.id).is_ok() && self.version > 0 && (1..=MAX_PACKAGE_BYTES).contains(&self.bytes);
        if !(words && licence && withdrawn && has && itself) {
            return None;
        }
        let preview = match self.preview {
            // Not looked at where it is too long: four letters are three bytes.
            Some(text) if text.len() > MAX_PREVIEW_BYTES.div_ceil(3) * 4 => return None,
            Some(text) => Some(STANDARD.decode(text).ok()?),
            None => None,
        };
        Some(Entry {
            file: PackageFile::read(&self.file)?,
            id: self.id,
            version: self.version,
            name: self.name,
            maker: self.maker,
            licence: self.licence,
            modes: self.modes,
            symbols: self.symbols,
            papers: self.papers,
            looks: self.looks,
            borders: self.borders,
            bytes: self.bytes,
            sha256: self.sha256,
            preview,
            withdrawn: self.withdrawn,
        })
    }
}

impl PackageList {
    /// The list in `bytes`, at most [`MAX_LIST_BYTES`] of them.
    pub fn read(bytes: &[u8]) -> Result<PackageList, NotAList> {
        let not = |why: &str| NotAList::Other(why.to_owned());
        if len64(bytes.len()) > MAX_LIST_BYTES {
            return Err(not("it is larger than a list can be"));
        }
        let text = std::str::from_utf8(bytes).map_err(|_| not("it is not text"))?;
        let mut table: toml::Table = toml::from_str(text).map_err(|e| not(e.message()))?;
        if table.get("format").and_then(toml::Value::as_str) != Some(FORMAT) {
            return Err(not("it does not say that it is a list of packages"));
        }
        let number = |key: &str| table.get(key).and_then(toml::Value::as_integer).and_then(|n| u32::try_from(n).ok());
        match number("version") {
            Some(VERSION) => {}
            Some(later) if later > VERSION => return Err(NotAList::Newer),
            _ => return Err(not("it has no version")),
        }
        let mut list = PackageList { number: number("number").unwrap_or_default(), ..PackageList::default() };
        let all = match table.remove("package") {
            None => return Ok(list),
            Some(toml::Value::Array(all)) => all,
            Some(_) => return Err(not("its packages are no list")),
        };
        list.more = all.len() > MAX_ENTRIES;
        let mut seen = std::collections::BTreeSet::new();
        for entry in all.into_iter().take(MAX_ENTRIES) {
            // Of two that say they are the same version of the same package, the first counts.
            match entry.try_into::<RawEntry>().ok().and_then(RawEntry::checked).filter(|e| seen.insert((e.id.clone(), e.version))) {
                Some(entry) => list.entries.push(entry),
                None => list.left_out += 1,
            }
        }
        Ok(list)
    }
}

impl Entry {
    /// What there is to say of `pack`, whose file `file` has `bytes` bytes and the sum `sha256`; `None` where no list can have it.
    pub fn of(pack: &Pack, file: PackageFile, bytes: u64, sha256: Sha256) -> Option<Entry> {
        let manifest = pack.manifest();
        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        Some(Entry {
            id: manifest.id.clone(),
            version: manifest.version,
            name: manifest.name.clone(),
            maker: pack.about()?.authors.join(", ").chars().take(MAX_WORDS).collect(),
            licence: manifest.licence.clone(),
            modes: manifest.modes.clone(),
            symbols: count(pack.symbols().count()),
            papers: count(pack.papers().count()),
            looks: count(pack.looks().count()),
            borders: count(pack.borders().count()),
            bytes,
            sha256,
            file,
            preview: None,
            withdrawn: None,
        })
    }

    /// Itself as a list has it.
    pub fn to_toml(&self) -> String {
        let mut table = toml::Table::new();
        let mut put = |key: &str, value: toml::Value| drop(table.insert(key.to_owned(), value));
        put("id", self.id.to_string().into());
        put("version", self.version.into());
        put("name", self.name.clone().into());
        put("maker", self.maker.clone().into());
        put("licence", self.licence.clone().into());
        put("modes", self.modes.iter().map(|m| m.id()).collect::<Vec<_>>().into());
        for (key, n) in [("symbols", self.symbols), ("papers", self.papers), ("looks", self.looks), ("borders", self.borders)] {
            put(key, n.into());
        }
        put("bytes", i64::try_from(self.bytes).unwrap_or(i64::MAX).into());
        put("sha256", self.sha256.to_string().into());
        put("file", self.file.to_string().into());
        if let Some(preview) = &self.preview {
            put("preview", STANDARD.encode(preview).into());
        }
        if let Some(why) = &self.withdrawn {
            put("withdrawn", why.clone().into());
        }
        format!("[[package]]\n{table}")
    }
}

impl PackageFile {
    /// What `text` names, `None` where that is no package's file.
    pub fn read(text: &str) -> Option<PackageFile> {
        if text.len() > MAX_ADDRESS || !names_a_package(text) || text.chars().any(unwritable) {
            return None;
        }
        if text.contains("://") {
            return web(text).map(PackageFile::At);
        }
        text.split('/').map(|part| Name::new(part).ok()).collect::<Option<Vec<_>>>().map(PackageFile::Beside)
    }
}

impl std::fmt::Display for PackageFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PackageFile::At(address) => f.write_str(address),
            PackageFile::Beside(parts) => f.write_str(&parts.iter().map(Name::as_str).collect::<Vec<_>>().join("/")),
        }
    }
}

fn names_a_package(text: &str) -> bool {
    text.len().checked_sub(ENDING.len()).and_then(|at| text.get(at..)).is_some_and(|end| end.eq_ignore_ascii_case(ENDING))
}

/// An address a person gave to look for packages at.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Address {
    /// A list on the web, by its whole address.
    List(String),
    /// One package's file on the web.
    Package(String),
    /// A folder or a file on this computer, by its whole path.
    Here(String),
}

/// Why a text is no such address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotAnAddress {
    /// It begins with `http://`: what comes that way can be changed on its way.
    Insecure,
    /// Neither a whole address on the web nor a whole path.
    Neither,
}

impl Address {
    /// The address in `text`: `https://…`, of a list, of the folder that has [`FILE_NAME`] or of a package, or a whole path on this computer.
    pub fn read(text: &str) -> Result<Address, NotAnAddress> {
        let text = text.trim();
        let begins = |with: &str| text.get(..with.len()).is_some_and(|start| start.eq_ignore_ascii_case(with));
        if begins("http://") {
            return Err(NotAnAddress::Insecure);
        }
        if begins("https://") {
            let whole = web(text).ok_or(NotAnAddress::Neither)?;
            // One that ends in a host has no name after it.
            let last = whole.splitn(4, '/').nth(3).and_then(|path| path.rsplit('/').next()).unwrap_or_default();
            return Ok(if names_a_package(last) {
                Address::Package(whole)
            } else if last.to_ascii_lowercase().ends_with(".toml") {
                Address::List(whole)
            } else {
                Address::List(format!("{}/{FILE_NAME}", whole.trim_end_matches('/')))
            });
        }
        let drive = matches!(text.as_bytes(), [letter, b':', b'\\' | b'/', ..] if letter.is_ascii_alphabetic());
        let whole = text.starts_with('/') || text.starts_with("\\\\") || drive;
        if whole && text.len() <= 4096 && !text.chars().any(char::is_control) { Ok(Address::Here(text.to_owned())) } else { Err(NotAnAddress::Neither) }
    }

    /// Itself as [`Address::read`] reads it.
    pub fn text(&self) -> &str {
        match self {
            Address::List(text) | Address::Package(text) | Address::Here(text) => text,
        }
    }

    pub fn is_on_the_web(&self) -> bool {
        !matches!(self, Address::Here(_))
    }

    /// Where on the web the package `file` of this list lies; on the list's own host or among GitHub's releases, or with
    /// `anywhere` at any. `None` where it may not, or this is no
    /// list on the web.
    pub fn file(&self, file: &PackageFile, anywhere: bool) -> Option<String> {
        let Address::List(list) = self else { return None };
        match file {
            PackageFile::At(address) => (anywhere || [host(list), GITHUB].contains(&host(address))).then(|| address.clone()),
            PackageFile::Beside(parts) => {
                let mut address = list.rsplit_once('/')?.0.to_owned();
                for part in parts {
                    address.push('/');
                    for byte in part.as_str().bytes() {
                        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                            address.push(char::from(byte));
                        } else {
                            address.push_str(&format!("%{byte:02X}"));
                        }
                    }
                }
                Some(address)
            }
        }
    }
}

/// The host of the address `address`, with its port where it names one.
pub fn host(address: &str) -> &str {
    address.split_once("://").map_or(address, |(_, rest)| rest).split(['/', '?', '#']).next().unwrap_or_default()
}

/// `text` where it is an address on the web that can be asked for a file: `https`, a host, no name or password before it, nothing after its path. Its host is
/// in lower case then.
fn web(text: &str) -> Option<String> {
    const SCHEME: &str = "https://";
    let rest = text.get(SCHEME.len()..).filter(|_| text.get(..SCHEME.len()).is_some_and(|s| s.eq_ignore_ascii_case(SCHEME)))?;
    let (at, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let (name, port) = at.split_once(':').map_or((at, None), |(name, port)| (name, Some(port)));
    let host = !name.is_empty() && name.split('.').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
    let port = port.is_none_or(|port| port.parse::<u16>().is_ok_and(|n| n > 0) && port.bytes().all(|b| b.is_ascii_digit()));
    let path_ok = path.bytes().all(|b| b.is_ascii_graphic() && !b"\"<>\\^`{|}?#".contains(&b)) && !path.split('/').any(|part| part == "." || part == "..");
    (host && port && path_ok && text.len() <= MAX_ADDRESS).then(|| format!("{SCHEME}{}{path}", at.to_ascii_lowercase()))
}
