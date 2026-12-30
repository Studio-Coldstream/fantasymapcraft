//! Fetching what somebody signed, and nothing else: the list of checksums of a release, signed by one of the program's keys, comes before anything else of it and
//! says what each file has to be ([`Sums`]); a file is fetched only with a sum from there, within a limit, and where it leaves the disk room ([`fetch`]).
//!
//! It knows nothing of what the files are for: the program's own update is in `updates`. Only Linux has a use for it so far.

use std::fs::File;
use std::io::{Read, Seek};
use std::path::Path;

use craft_update::http::Transfer;
use craft_update::protocol::{CANCELLED, PAUSED};
use craft_update::release::{Asset, Release, parse_sha256sums};
use craft_update::{Http, Stop};
use fantasymapcraft_platform::folders;

use crate::keys;

/// The detached signature of the release's list of checksums.
pub const SIGNATURE: &str = "SHA256SUMS.txt.sig";
/// An Ed25519 signature is so long.
const SIGNATURE_BYTES: usize = 64;

/// The SHA-256 of each file of a release, in lower case, by its name. There is none that no key signed.
#[derive(Debug)]
pub struct Sums(Vec<(String, String)>);

/// Why there is no such list.
#[derive(Debug)]
pub enum Unsigned {
    /// It could not be fetched.
    Unreached(String),
    /// It is missing, or signed by nobody the program knows.
    NotVouched(String),
}

impl Sums {
    pub fn of(http: &Http, release: &Release, known: &[Vec<u8>]) -> Result<Sums, Unsigned> {
        let missing = |what: &str| Unsigned::NotVouched(format!("the release has no {what}"));
        let sums = release.sums_asset().ok_or_else(|| missing("list of checksums"))?;
        let signature = release.assets.iter().find(|a| a.name == SIGNATURE).ok_or_else(|| missing("signature"))?;
        let list = http.get_text(&sums.url).map_err(Unsigned::Unreached)?.ok_or_else(|| missing("list of checksums"))?;
        let signature = http.get_bytes(&signature.url, SIGNATURE_BYTES).map_err(Unsigned::Unreached)?.ok_or_else(|| missing("signature"))?;
        if !keys::vouched(list.as_bytes(), &signature, known) {
            return Err(Unsigned::NotVouched("the list of checksums is not signed by a key this program knows".to_owned()));
        }
        Ok(Sums(parse_sha256sums(&list)))
    }

    /// The checksum of the file called `name`.
    pub fn file(&self, name: &str) -> Option<&str> {
        self.0.iter().find(|(_, listed)| listed == name).map(|(sum, _)| sum.as_str())
    }
}

/// What a file that is fetched is held to besides its sum. Its length is the word of the place it comes from, which nobody signed.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// More than any such file has.
    pub largest: u64,
    /// What stays free on the disk.
    pub left: u64,
}

/// Why nothing was fetched, or what came is not used.
#[derive(Debug)]
pub enum Unfetched {
    /// It is not the file that was signed, or cannot be.
    NotVouched(String),
    NoRoom,
    Stopped,
    /// What has come is kept for another try.
    Connection,
    Other(String),
}

/// Whether `bytes` more leave `left` free, where `room` is free. What nobody knows is no room.
pub fn fits(bytes: u64, left: u64, room: Option<u64>) -> bool {
    room.is_some_and(|room| room >= bytes.saturating_add(left))
}

/// How much is free where `folder` is.
pub fn room(folder: &Path) -> Option<u64> {
    folders::room(folder).ok().flatten()
}

/// Fetches `file` into `folder`, under its name, if it is the one with `sum`: open at its beginning, with exactly that content, `file.size` bytes of it.
pub fn fetch(http: &Http, file: &Asset, sum: &str, folder: &Path, limits: Limits, stop: &Stop, progress: &mut dyn FnMut(Transfer)) -> Result<File, Unfetched> {
    if file.size == 0 || file.size > limits.largest {
        return Err(Unfetched::NotVouched(format!("it is said to have {} bytes, which no such file has", file.size)));
    }
    let other = |e: std::io::Error| Unfetched::Other(format!("{}: {e}", folder.display()));
    std::fs::create_dir_all(folder).map_err(other)?;
    if !fits(file.size, limits.left, room(folder)) {
        return Err(Unfetched::NoRoom);
    }
    let fetched = folder.join(&file.name);
    http.download(&file.url, &fetched, file.size, sum, stop, progress).map_err(|why| match why.as_str() {
        CANCELLED => Unfetched::Stopped,
        PAUSED => Unfetched::Connection,
        // What came is not what was signed, twice.
        _ if why.contains("doesn't match its published checksum") => Unfetched::NotVouched(why),
        _ => Unfetched::Other(why),
    })?;
    let mut content = File::open(&fetched).map_err(other)?;
    if content.metadata().map_err(other)?.len() == file.size && self::sum(&mut content).map_err(other)? == sum {
        return Ok(content);
    }
    let _ = std::fs::remove_file(&fetched);
    Err(Unfetched::NotVouched("it is not the file the signed list has".to_owned()))
}

/// The SHA-256 of all of `file`, which is at its beginning again afterwards: what is read next from this same handle is what was summed, whatever
/// has the file's name by then.
pub fn sum(file: &mut File) -> std::io::Result<String> {
    let mut sum = ring::digest::Context::new(&ring::digest::SHA256);
    let mut part = vec![0; 256 << 10];
    file.rewind()?;
    loop {
        match file.read(&mut part)? {
            0 => break,
            n => sum.update(part.get(..n).unwrap_or_default()),
        }
    }
    file.rewind()?;
    Ok(craft_update::http::hex(sum.finish().as_ref()))
}
