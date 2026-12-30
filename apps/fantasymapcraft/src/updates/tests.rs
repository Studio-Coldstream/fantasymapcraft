//! Against a copy of the releases on this computer: no test asks GitHub. The copies that replace themselves so far are Linux's.
#![cfg(target_os = "linux")]

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

use craft_update::http::sha256_file;
use craft_update::release::parse_sha256sums;
use fantasymapcraft_ui_egui::{ByHand, MENDS, UpdateWay as Way};
use ring::signature::{Ed25519KeyPair, KeyPair};

use super::machine::gate::Gate;
use super::machine::package::{self, Ended, Package};
use super::machine::unpacked::{self, Folder, LIST, Not, Step};
use super::*;
use crate::keys::{KEYS, keys};
use crate::signed::{SIGNATURE, sum};

/// The releases on this computer: what is at each path, and the paths asked for, in order.
struct Mirror {
    base: String,
    asked: Receiver<String>,
    /// The head of each request, as it came.
    heads: Receiver<Vec<String>>,
    files: std::sync::mpsc::Sender<(String, Option<Vec<u8>>)>,
}

impl Mirror {
    fn new() -> Mirror {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (tell, asked) = channel();
        let (tell_head, heads) = channel();
        let (files, given) = channel::<(String, Option<Vec<u8>>)>();
        std::thread::spawn(move || {
            let mut there: BTreeMap<String, Option<Vec<u8>>> = BTreeMap::new();
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let first = lines.next().unwrap().unwrap();
                let _ = tell_head.send(lines.map(Result::unwrap).take_while(|l| !l.is_empty()).collect());
                let path = first.split(' ').nth(1).unwrap().split('?').next().unwrap().to_owned();
                there.extend(given.try_iter());
                let _ = tell.send(path.clone());
                let (status, body) = match there.get(&path) {
                    Some(Some(body)) => ("200 OK", body.as_slice()),
                    Some(None) => ("429 Too Many Requests", &b"{}"[..]),
                    None => ("404 Not Found", &b"{}"[..]),
                };
                let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(body);
            }
        });
        Mirror { base, asked, heads, files }
    }

    fn put(&self, path: &str, body: impl Into<Vec<u8>>) {
        self.files.send((path.to_owned(), Some(body.into()))).unwrap();
    }

    fn asked(&self) -> Vec<String> {
        self.asked.try_iter().collect()
    }
}

/// What a release has besides its package.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Signed {
    Right,
    /// By a key the program does not know.
    Stranger,
    /// Rightly, but the list was changed afterwards.
    ListChanged,
    /// Rightly, of a list that has another file under the package's name.
    AnotherFile,
    Not,
}

fn pair() -> Ed25519KeyPair {
    Ed25519KeyPair::from_pkcs8(Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).unwrap().as_ref()).unwrap()
}

/// A copy of the program unpacked in a folder of the test's own, a mirror, and a key the program knows.
struct Copy {
    dir: tempfile::TempDir,
    mirror: Mirror,
    key: Ed25519KeyPair,
    updates: SelfUpdate,
}

const NEW: &str = "99.0.0";
const FILES: [&str; 3] = ["bin/fantasymapcraft", "bin/fantasymapcraft-cli", "share/fantasymapcraft/release.txt"];

/// What each of [`FILES`] is in `version`: programs that say so, as the real ones do, with the commit they were built from.
fn text(file: &str, version: &str) -> String {
    match file.strip_prefix("bin/") {
        Some(program) => format!("#!/bin/sh\necho '{program} {version} (0123abcdef)'\n"),
        None => format!("FantasyMapCraft {version}, {REPOSITORY}\n"),
    }
}

/// The files of a version, and with them the list that `packaging/linux/package.sh` makes of them.
fn listed(files: impl IntoIterator<Item = (String, String)>) -> Vec<(String, String)> {
    let mut files: Vec<_> = files.into_iter().collect();
    let line = |(file, text): &(String, String)| format!("{}  {file}\n", hash(text.as_bytes()));
    files.push((LIST.to_owned(), files.iter().map(line).collect()));
    files
}

fn hash(bytes: &[u8]) -> String {
    craft_update::http::hex(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref())
}

fn version(of: &str) -> Vec<(String, String)> {
    listed(FILES.map(|file| (file.to_owned(), text(file, of))))
}

/// A copy of version `of`, unpacked in `apps`.
fn unpack(apps: &Path, of: &str) -> Folder {
    let here = apps.join("fantasymapcraft");
    for (file, text) in version(of) {
        let at = here.join(&file);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, text).unwrap();
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(if file.starts_with("bin") { 0o755 } else { 0o644 })).unwrap();
    }
    Folder::of(&here.join(FILES[0])).unwrap()
}

/// The folders of `apps` besides the program's own.
fn beside(apps: &Path) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(apps).unwrap().map(|entry| entry.unwrap().path()).filter(|path| !path.ends_with("fantasymapcraft")).collect()
}

impl Copy {
    fn new() -> Copy {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("apps")).unwrap();
        let folder = unpack(&dir.path().join("apps"), VERSION);
        let (mirror, key) = (Mirror::new(), pair());
        let mut updates = SelfUpdate::new(Some(&dir.path().join("data")));
        updates.from = Source { api: mirror.base.clone(), files: Some(format!("{}/", mirror.base)) };
        updates.machine.keys = vec![key.public_key().as_ref().to_vec()];
        updates.machine.place = Some(Place::Unpacked(folder));
        updates.may_install(true);
        Copy { dir, mirror, key, updates }
    }

    fn folder(&self) -> Folder {
        let Some(Place::Unpacked(folder)) = &self.updates.machine.place else { panic!() };
        folder.clone()
    }

    /// The version the folder has, all of it.
    fn version(&self) -> String {
        whole(&self.folder().path())
    }

    /// Gives out `version` as GitHub lists it, with its package, the checksums and what signs them.
    fn give_out(&self, version: &str, signed: Signed, more: &str) {
        let name = format!("fantasymapcraft-{version}-linux-{}.tar.gz", std::env::consts::ARCH);
        let package = package(version);
        let listed = if signed == Signed::AnotherFile { hash(b"another") } else { hash(&package) };
        let list = format!("{listed}  {name}\n");
        let key = if signed == Signed::Stranger { &pair() } else { &self.key };
        let signature = key.sign(list.as_bytes());
        let served = if signed == Signed::ListChanged { format!("{list}{listed}  fantasymapcraft-more.txt\n") } else { list };
        let mut files = vec![(name, package), ("SHA256SUMS.txt".to_owned(), served.into_bytes())];
        if signed != Signed::Not {
            files.push((SIGNATURE.to_owned(), signature.as_ref().to_vec()));
        }
        self.list(version, more, &files);
    }

    /// Has GitHub list `files` as the release `version`.
    fn list(&self, version: &str, more: &str, files: &[(String, Vec<u8>)]) {
        let assets: Vec<_> = files
            .iter()
            .map(|(name, bytes)| {
                let path = format!("{}/releases/download/v{version}/{name}", APP.repo);
                self.mirror.put(&format!("/{path}"), bytes.clone());
                // GitHub's own sum of the file, which vouches for nothing: it is made where the file lies.
                serde_json::json!({ "name": name, "size": bytes.len(), "browser_download_url": format!("{HOST}{path}"), "digest": format!("sha256:{}", hash(bytes)) })
            })
            .collect();
        let release = serde_json::json!({
            "tag_name": format!("v{version}"), "name": version, "body": "## New\n- much", "draft": false, "prerelease": false,
            "html_url": format!("{HOST}{}/releases/tag/v{version}", APP.repo), "assets": assets,
        });
        self.mirror.put(&releases(), format!("[{more}{release}]"));
    }

    /// Waits until the thread beside the window has come to its end, and says to what; `each` sees every state on the way.
    fn wait(&mut self, mut each: impl FnMut(&UpdateState)) -> UpdateState {
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            let state = self.updates.state();
            each(&state);
            if self.updates.told.is_none() {
                return state;
            }
            assert!(Instant::now() < until, "{state:?}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn look(&mut self) -> UpdateState {
        self.updates.look(Arc::new(|| {}));
        self.wait(|_| {})
    }

    fn install(&mut self) -> UpdateState {
        self.updates.install(Arc::new(|| {}));
        self.wait(|_| {})
    }
}

fn releases() -> String {
    format!("/repos/{}/releases", APP.repo)
}

/// The version all of `folder` is; its files agree, and there is nothing else in it.
fn whole(folder: &Path) -> String {
    let release = std::fs::read_to_string(folder.join(FILES[2])).unwrap();
    let of = release.split_whitespace().nth(1).unwrap().trim_end_matches(',').to_owned();
    for (file, text) in version(&of) {
        assert_eq!(std::fs::read_to_string(folder.join(&file)).unwrap(), text, "{file}");
    }
    unpacked::ours(folder).unwrap();
    of
}

/// A package as `packaging/linux/package.sh` makes it.
fn package(of: &str) -> Vec<u8> {
    packed(&format!("fantasymapcraft-{of}-linux-{}", std::env::consts::ARCH), &version(of))
}

fn packed(top: &str, files: &[(String, String)]) -> Vec<u8> {
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
    for (file, text) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(text.len() as u64);
        header.set_mode(if file.starts_with("bin") { 0o755 } else { 0o644 });
        tar.append_data(&mut header, format!("{top}/{file}"), text.as_bytes()).unwrap();
    }
    tar.into_inner().unwrap().finish().unwrap()
}

#[test]
fn a_newer_version_is_found_with_what_is_new_and_put_in_place() {
    let mut copy = Copy::new();
    copy.give_out(NEW, Signed::Right, "");
    let UpdateState::Found(new) = copy.look() else { panic!("{:?}", copy.updates.state) };
    assert!(new.version == NEW && new.notes.contains("much") && new.page.starts_with(REPOSITORY), "{new:?}");
    assert!(matches!(new.way, Way::Itself { password: false, bytes } if bytes > 0), "{new:?}");
    assert_eq!(copy.mirror.asked(), [releases()], "nothing is fetched before the person says so");

    assert_eq!(copy.install(), UpdateState::Ready(NEW.to_owned()));
    assert_eq!(copy.version(), NEW);
    assert!(copy.folder().program().metadata().unwrap().permissions().mode() & 0o111 != 0);
    let asked: Vec<String> = copy.mirror.asked().iter().map(|path| path.rsplit('/').next().unwrap().to_owned()).collect();
    assert!(asked[..2] == ["SHA256SUMS.txt", SIGNATURE] && asked[2].ends_with(".tar.gz"), "the signed list comes first: {asked:?}");
    // What is in place already is not looked for again.
    copy.mirror.asked();
    assert_eq!(copy.look(), UpdateState::Ready(NEW.to_owned()));
    assert!(copy.mirror.asked().is_empty());
}

/// Neither the right checksum nor a list that has it is enough: one of the program's keys has to sign the list, and the list the file.
#[test]
fn only_what_a_known_key_vouches_for_is_installed() {
    for signed in [Signed::Stranger, Signed::ListChanged, Signed::AnotherFile, Signed::Not] {
        let mut copy = Copy::new();
        copy.give_out(NEW, signed, "");
        let found = copy.look();
        let missing = matches!(&found, UpdateState::Found(new) if new.way == Way::ByHand(ByHand::Unsigned));
        assert_eq!(missing, signed == Signed::Not, "a missing signature is known before anything is fetched: {found:?}");
        assert_eq!(copy.install(), UpdateState::NotInstalled(NotInstalled::NotVouched));
        assert_eq!(copy.version(), VERSION);
        let fetched = copy.mirror.asked().iter().any(|path| path.ends_with(".tar.gz"));
        assert_eq!(fetched, signed == Signed::AnotherFile, "nothing large is fetched before the list is known to be ours");
        let left = std::fs::read_dir(downloads(copy.updates.dir.as_ref().unwrap())).map_or(0, Iterator::count);
        assert_eq!(left, 0, "nothing is left to be installed by hand by mistake");
    }
}

#[test]
fn a_spare_key_signs_as_well_and_without_a_key_nothing_is_installed() {
    let mut copy = Copy::new();
    copy.give_out(NEW, Signed::Right, "");
    copy.updates.machine.keys.insert(0, pair().public_key().as_ref().to_vec());
    copy.look();
    assert_eq!(copy.install(), UpdateState::Ready(NEW.to_owned()));

    let mut copy = Copy::new();
    copy.give_out(NEW, Signed::Right, "");
    copy.updates.machine.keys.clear();
    assert!(matches!(copy.look(), UpdateState::Found(new) if new.way == Way::ByHand(ByHand::Unsigned)));
    assert_eq!(copy.install(), UpdateState::NotInstalled(NotInstalled::NotVouched));
    assert_eq!(copy.version(), VERSION);
}

#[test]
fn drafts_pre_releases_and_older_versions_are_not_offered() {
    let mut copy = Copy::new();
    let more = |version: &str, draft: bool, pre: bool| format!(r#"{{"tag_name":"v{version}","draft":{draft},"prerelease":{pre},"assets":[]}},"#);
    let others = [more("100.0.0", true, false), more("101.0.0", false, true), more("102.0.0-beta.1", false, false)].concat();
    copy.give_out("0.0.1", Signed::Right, &others);
    assert_eq!(copy.look(), UpdateState::Newest);
    // A candidate, as this version may be one, is no release: with it alone nothing was given out.
    let itself = if VERSION.contains('-') { UpdateState::NotLooked(LookFailed::Nothing) } else { UpdateState::Newest };
    copy.give_out(VERSION, Signed::Right, &others);
    assert_eq!(copy.look(), itself);
    copy.give_out(NEW, Signed::Right, &others);
    assert!(matches!(copy.look(), UpdateState::Found(new) if new.version == NEW));
}

/// "The newest" is said only when that is known.
#[test]
fn what_could_not_be_asked_is_told_apart() {
    let mut copy = Copy::new();
    assert_eq!(copy.look(), UpdateState::NotLooked(LookFailed::Nothing), "no such repository, or a private one");
    copy.mirror.put(&releases(), "[]");
    assert_eq!(copy.look(), UpdateState::NotLooked(LookFailed::Nothing), "one that has given nothing out");
    copy.mirror.put(&releases(), "<html>Sign in to this network</html>");
    assert!(matches!(copy.look(), UpdateState::NotLooked(LookFailed::Answer(_))));
    copy.mirror.files.send((releases(), None)).unwrap();
    assert_eq!(copy.look(), UpdateState::NotLooked(LookFailed::Limited));
    // A port nobody listens at.
    let nobody = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    copy.updates.from.api = format!("http://{nobody}");
    assert!(matches!(copy.look(), UpdateState::NotLooked(LookFailed::Network(_))));
}

/// Of the person, the computer and the maps there is nothing in what is asked: neither to look nor to fetch.
#[test]
fn a_request_says_which_program_it_is_and_no_more() {
    let mut copy = Copy::new();
    copy.give_out(NEW, Signed::Right, "");
    copy.look();
    copy.install();
    let heads: Vec<Vec<String>> = copy.mirror.heads.try_iter().collect();
    assert_eq!(heads.len(), 4, "the releases, the package, the list and its signature");
    for line in heads.iter().flatten() {
        let (name, value) = line.split_once(':').unwrap();
        match name.to_ascii_lowercase().as_str() {
            "user-agent" => assert_eq!(value.trim(), format!("FantasyMapCraft/{VERSION}")),
            "host" | "accept" | "accept-encoding" | "x-github-api-version" => {}
            _ => panic!("{line}"),
        }
    }
}

/// What was fetched waits as long as a map is being written, and can be stopped then.
#[test]
fn nothing_is_replaced_while_it_may_not_be() {
    let mut copy = Copy::new();
    copy.give_out(NEW, Signed::Right, "");
    copy.look();
    copy.updates.may_install(false);
    copy.updates.install(Arc::new(|| {}));
    let until = Instant::now() + Duration::from_secs(60);
    while copy.updates.state() != UpdateState::Checking {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(2));
    }
    std::thread::sleep(Duration::from_millis(200));
    assert!(copy.updates.state() == UpdateState::Checking && copy.version() == VERSION);
    copy.updates.stop();
    assert_eq!(copy.wait(|_| {}), UpdateState::NotInstalled(NotInstalled::Stopped));
    assert_eq!(copy.version(), VERSION);
    copy.updates.may_install(true);
    assert_eq!(copy.install(), UpdateState::Ready(NEW.to_owned()));
}

#[test]
fn a_copy_that_cannot_be_replaced_shows_the_page() {
    let mut copy = Copy::new();
    copy.give_out(NEW, Signed::Right, "");
    // A test's program lies in a build's folder, as one built by hand does.
    copy.updates.machine.place = None;
    assert!(matches!(copy.look(), UpdateState::Found(new) if new.way == Way::ByHand(ByHand::Copy)));
    copy.updates.machine.place = Some(Place::Package("/usr/bin/fantasymapcraft".into()));
    assert!(matches!(copy.look(), UpdateState::Found(new) if new.way == Way::ByHand(ByHand::NoFile)));
}

#[test]
fn what_is_kept_and_the_map_to_open_are_there_at_the_next_start() {
    let copy = Copy::new();
    let data = copy.dir.path().join("data");
    let mut updates = SelfUpdate::new(Some(&data));
    assert_eq!((updates.kept(), updates.after()), (Kept::default(), After::default()));
    let kept = Kept { told: true, noted_ms: Some(1_600_000_000_000), looked_ms: Some(1_700_000_000_000), ahead_ms: Some(1_500_000_000_000) };
    assert!(updates.keep(&mut |_| kept));
    let map = copy.dir.path().join("isle.fmap");
    std::fs::write(&map, "").unwrap();
    std::fs::write(data.join("updates").join(shared::REOPEN), map.to_str().unwrap()).unwrap();
    let next = SelfUpdate::new(Some(&data));
    assert_eq!(next.kept(), kept);
    assert_eq!(next.after().map.as_deref(), map.to_str());
    assert_eq!(next.after(), After::default(), "once");
}

/// What `packaging/sign.sh` makes, by OpenSSL and with the key as a workflow gives it, is what the program checks. The key is told to nobody.
#[test]
fn a_folder_signed_by_the_packaging_script_is_vouched_for() {
    let dir = tempfile::tempdir().unwrap();
    let (key, dist) = (dir.path().join("key.pem"), dir.path().join("dist"));
    let known = dir.path().join("known.txt");
    std::fs::create_dir(&dist).unwrap();
    std::fs::write(&known, "").unwrap();
    let password = "two words";
    let script = |args: &[&std::ffi::OsStr], text: Option<&str>| {
        let mut c = std::process::Command::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packaging/sign.sh"));
        c.args(args).env("FANTASYMAPCRAFT_UPDATE_KEY_PASSWORD", password).env("FANTASYMAPCRAFT_UPDATE_KEYS", &known);
        if let Some(text) = text {
            c.env("FANTASYMAPCRAFT_UPDATE_KEY", text);
        }
        let out = c.output().unwrap();
        (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
    };
    let (made, said) = script(&["new-key".as_ref(), key.as_os_str()], None);
    assert!(made, "{said}");
    let public = said.lines().last().unwrap().to_owned();
    let text = std::fs::read_to_string(&key).unwrap();
    assert!(text.lines().next().is_some_and(|l| l.contains("ENCRYPTED")) && key.metadata().unwrap().permissions().mode() & 0o077 == 0);

    std::fs::write(dist.join("fantasymapcraft-9.0.0-linux-x86_64.deb"), "a package").unwrap();
    let list = |name: &str, file: &str| {
        let sum = sha256_file(&dist.join(file)).unwrap();
        std::fs::write(dist.join(name), format!("{sum}  {file}\n")).unwrap();
    };
    list("SHA256SUMS-linux-x86_64.txt", "fantasymapcraft-9.0.0-linux-x86_64.deb");
    let sign = || script(&["dist".as_ref(), dist.as_os_str()], Some(&text));
    let (signed, said) = sign();
    assert!(!signed && said.contains(&public), "a key the program does not know signs nothing it could use: {said}");
    std::fs::write(&known, format!("{public} # a test's\n")).unwrap();
    std::fs::write(dist.join("fantasymapcraft-9.0.0-windows-x64.msi"), "another").unwrap();
    let (signed, said) = sign();
    assert!(!signed && said.contains("windows-x64.msi"), "a file on no list: {said}");
    list("SHA256SUMS-windows-x64.txt", "fantasymapcraft-9.0.0-windows-x64.msi");
    let (signed, said) = sign();
    assert!(signed, "{said}");

    let sums = std::fs::read(dist.join("SHA256SUMS.txt")).unwrap();
    let signature = std::fs::read(dist.join(SIGNATURE)).unwrap();
    let [key] = keys(&format!("{public} # a test's")).try_into().unwrap();
    assert!(ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key).verify(&sums, &signature).is_ok());
    assert_eq!(parse_sha256sums(std::str::from_utf8(&sums).unwrap()).len(), 2);
    // The list of packages, which others write in: none of its text is signed.
    let packages = dir.path().join("packages.toml");
    std::fs::write(&packages, format!("# {}  fantasymapcraft-9.0.0-linux-x86_64.deb\n", "ab".repeat(32))).unwrap();
    let (signed, said) = script(&["packages".as_ref(), packages.as_os_str()], Some(&text));
    assert!(signed, "{said}");
    let signature = std::fs::read(dir.path().join("packages.toml.sig")).unwrap();
    let (list, known) = (std::fs::read(&packages).unwrap(), keys(&public));
    assert!(crate::downloads::vouches(&list, &signature, &known) && !crate::keys::vouched(&list, &signature, &known));
    let secret = text.lines().nth(1).unwrap();
    assert!(!said.contains(secret) && !said.contains(password));
    let everywhere = std::fs::read_dir(&dist).unwrap().map(|f| std::fs::read_to_string(f.unwrap().path()).unwrap_or_default()).collect::<String>();
    assert!(!everywhere.contains(secret));
}

/// A key that cannot be read would be missed only when a release signed with it is not installed.
#[test]
fn every_line_of_the_key_file_is_a_key_or_a_comment() {
    let lines = KEYS.lines().filter(|l| !l.split('#').next().unwrap().trim().is_empty()).count();
    assert_eq!(keys(KEYS).len(), lines);
    let line = "00ff".repeat(16);
    assert_eq!(keys(&format!("# none\n{line} # a spare\n{}\n", &line[1..])), [[0x00, 0xff].repeat(16)]);
}

/// A build by hand, as a test's program is, asks nobody by itself.
#[test]
fn a_build_by_hand_does_not_look_by_itself() {
    assert!(PACKAGE.is_some() || !SelfUpdate::new(None).looks_by_itself());
}

/// GitHub's word is not enough for anything but the notes: a release that lists an older version's signed files as its own has none for this copy, one that
/// says its package is enormous is refused before a byte of it is fetched, and a disk that is nearly full is left as it is.
#[test]
fn what_nobody_signed_costs_nothing() {
    let mut copy = Copy::new();
    let old = package("98.0.0");
    let name = format!("fantasymapcraft-98.0.0-linux-{}.tar.gz", std::env::consts::ARCH);
    copy.list(NEW, "", &[(name, old), ("SHA256SUMS.txt".to_owned(), Vec::new()), (SIGNATURE.to_owned(), Vec::new())]);
    assert!(matches!(copy.look(), UpdateState::Found(new) if new.way == Way::ByHand(ByHand::NoFile)));

    for said in [40 << 30, 0] {
        let mut copy = Copy::new();
        copy.give_out(NEW, Signed::Right, "");
        copy.look();
        for asset in &mut copy.updates.found.as_mut().unwrap().0.assets {
            asset.size = said;
        }
        assert_eq!(copy.install(), UpdateState::NotInstalled(NotInstalled::NotVouched));
        assert!(!copy.mirror.asked().iter().any(|path| path.ends_with(".tar.gz")));
    }

    let mut copy = Copy::new();
    copy.give_out(NEW, Signed::Right, "");
    copy.look();
    copy.updates.machine.limits.left = u64::MAX;
    assert_eq!(copy.install(), UpdateState::NotInstalled(NotInstalled::NoRoom));
    assert!(!copy.mirror.asked().iter().any(|path| path.ends_with(".tar.gz")));
    copy.updates.machine.limits.left = 0;
    assert_eq!(copy.install(), UpdateState::Ready(NEW.to_owned()));
}

/// Two windows of one version, and what is installed is what counts: while one updates the other does not, and afterwards it puts nothing older in place,
/// but starts what is there.
#[test]
fn an_older_window_takes_nothing_back() {
    let mut copy = Copy::new();
    copy.give_out("98.0.0", Signed::Right, "");
    copy.look();
    let held = shared::updating(copy.updates.dir.as_ref().unwrap()).unwrap().unwrap();
    assert_eq!(copy.install(), UpdateState::NotInstalled(NotInstalled::Elsewhere));
    drop(held);
    let folder = copy.folder().lock().unwrap().unwrap();
    assert_eq!(copy.install(), UpdateState::NotInstalled(NotInstalled::Elsewhere));
    drop(folder);

    // The other window put a newer one in place since this one looked.
    unpack(&copy.dir.path().join("apps"), NEW);
    copy.mirror.asked();
    assert_eq!(copy.install(), UpdateState::Ready(NEW.to_owned()));
    assert!(copy.version() == NEW && copy.mirror.asked().is_empty());
    // And looking says so, though this window's own version is older than what is offered.
    copy.updates.state = UpdateState::Idle;
    assert_eq!(copy.look(), UpdateState::Ready(NEW.to_owned()));
}

/// Whatever is in the folder besides the program's own files, wherever, and whatever became of those: the page is offered, and says why.
#[test]
fn a_folder_with_anything_else_in_it_is_not_replaced() {
    let puts: [fn(&Path); 5] = [
        |here| std::fs::write(here.join("vale.fmap"), "a map").unwrap(),
        |here| std::fs::write(here.join("share/fantasymapcraft/vale.fmap"), "a map").unwrap(),
        |here| std::fs::create_dir(here.join("maps")).unwrap(),
        |here| std::fs::write(here.join(FILES[2]), "FantasyMapCraft 0.0.1, mine").unwrap(),
        |here| std::os::unix::fs::symlink("elsewhere", here.join("link")).unwrap(),
    ];
    for put in puts {
        let mut copy = Copy::new();
        copy.give_out(NEW, Signed::Right, "");
        put(&copy.folder().path());
        assert!(matches!(copy.look(), UpdateState::Found(new) if new.way == Way::ByHand(ByHand::Others)));
        assert_eq!(copy.install(), UpdateState::NotInstalled(NotInstalled::Others));
        assert!(beside(&copy.dir.path().join("apps")).is_empty());
    }
}

fn updates(dir: &tempfile::TempDir) -> std::path::PathBuf {
    dir.path().join("data/updates")
}

fn stage(folder: &Folder, updates: &Path, package: &[u8], step: &dyn Fn(Step)) -> Result<unpacked::Made, Not> {
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(package).unwrap();
    folder.stage(updates, file, NEW, 0, &Stop::default(), step)
}

/// A copy in `apps`, and where the data folder's updates are.
fn copy() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf, Folder) {
    let dir = tempfile::tempdir().unwrap();
    let apps = dir.path().join("apps");
    std::fs::create_dir(&apps).unwrap();
    let (updates, folder) = (updates(&dir), unpack(&apps, VERSION));
    (dir, apps, updates, folder)
}

/// A map that is saved into the folder while the new version is made, or in the very moment before the switch: it is there as it was saved, by its name and
/// with its rights, and nothing is replaced.
#[test]
fn a_map_saved_meanwhile_stays_what_it_is() {
    for at in [Step::Staged, Step::Looked] {
        let (_dir, apps, updates, folder) = copy();
        let map = folder.path().join("vale.fmap");
        let saves = |step: Step| {
            if step == at {
                std::fs::write(&map, "the last save").unwrap();
                std::fs::set_permissions(&map, std::fs::Permissions::from_mode(0o600)).unwrap();
            }
        };
        let made = stage(&folder, &updates, &package(NEW), &saves).unwrap();
        assert_eq!(made.switch(&saves), Err(Not::Ours("vale.fmap".to_owned())), "{at:?}");
        made.drop_it();
        assert_eq!(std::fs::read_to_string(&map).unwrap(), "the last save");
        assert_eq!(map.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        assert!(beside(&apps).is_empty() && folder.installed().unwrap().to_string() == VERSION);
    }
}

/// A folder that no update made is not touched, whatever it is called: neither by an update nor by the first pictures of the new version.
#[test]
fn nobody_elses_folder_is_removed() {
    let (_dir, apps, updates, folder) = copy();
    let theirs = [".fantasymapcraft.update", ".fantasymapcraft-0123456789abcdef0123456789abcdef", ".fantasymapcraft-"].map(|name| apps.join(name));
    for one in &theirs {
        std::fs::create_dir(one).unwrap();
        std::fs::write(one.join("vale.fmap"), "a map").unwrap();
    }
    let made = stage(&folder, &updates, &package(NEW), &|_| {}).unwrap();
    made.switch(&|_| {}).unwrap();
    // Something of a person's in the version before, too.
    let before = folder.before(&updates).unwrap();
    let kept = before.parent().unwrap().parent().unwrap();
    std::fs::write(kept.join("isle.fmap"), "a map").unwrap();
    unpacked::shown(&updates, &folder.program(), &folder.program(), NEW);
    assert!(theirs.iter().all(|one| std::fs::read_to_string(one.join("vale.fmap")).unwrap() == "a map"));
    assert_eq!(std::fs::read_to_string(kept.join("isle.fmap")).unwrap(), "a map");
    assert_eq!(whole(&folder.path()), NEW);
}

/// The version before goes when the new one itself, running from the folder it was put in, has shown its first pictures, and by nobody else's word.
#[test]
fn only_the_new_version_itself_says_that_it_works() {
    let (_dir, apps, updates, folder) = copy();
    stage(&folder, &updates, &package(NEW), &|_| {}).unwrap().switch(&|_| {}).unwrap();
    let before = folder.before(&updates).unwrap();
    // An older window that was opened from there, whatever it calls itself.
    for running in [VERSION, NEW] {
        unpacked::shown(&updates, &folder.program(), &before, running);
        assert!(before.exists(), "{running}");
    }
    unpacked::shown(&updates, &folder.program(), &folder.program(), VERSION);
    assert!(before.exists());
    unpacked::shown(&updates, &folder.program(), &folder.program(), NEW);
    assert!(!before.exists() && beside(&apps).is_empty() && folder.before(&updates).is_none());
}

/// A package that is signed and does not run on this computer, is another version, or has more in it than its own list, leaves the copy as it was.
#[test]
fn a_version_that_does_not_run_is_not_put_in_place() {
    let (_dir, apps, updates, folder) = copy();
    let top = format!("fantasymapcraft-{NEW}-linux-{}", std::env::consts::ARCH);
    let with = |program: &str| {
        let mut files = FILES.map(|file| (file.to_owned(), text(file, NEW)));
        files[0].1 = program.to_owned();
        packed(&top, &listed(files))
    };
    let mut more = version(NEW);
    more.push(("share/more.txt".to_owned(), "more".to_owned()));
    let fails = [
        with("#!/bin/sh\nexit 1\n"),
        with(&format!("#!/bin/sh\necho 'fantasymapcraft {NEW} (0123abcdef)'\nexit 1\n")),
        with("#!/bin/sh\necho 'fantasymapcraft 98.0.0 (0123abcdef)'\n"),
        with("no program"),
        package("98.0.0"),
        packed("another", &version(NEW)),
        packed(&top, &more),
        b"no package".to_vec(),
    ];
    for (n, package) in fails.iter().enumerate() {
        assert!(matches!(stage(&folder, &updates, package, &|_| {}), Err(Not::Other(_))), "{n}");
        assert!(whole(&folder.path()) == VERSION && beside(&apps).is_empty(), "{n}");
    }
    // A disk that is full once it is unpacked.
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(&package(NEW)).unwrap();
    assert!(matches!(folder.stage(&updates, file, NEW, u64::MAX, &Stop::default(), &|_| {}), Err(Not::NoRoom)));
    assert!(beside(&apps).is_empty());
}

/// What a program answers that was packaged from a commit, or by hand, and what another version answers.
#[test]
fn a_program_says_its_version_with_the_commit() {
    for said in ["fantasymapcraft 1.2.3\n", "fantasymapcraft 1.2.3 (0123abcdef)\n", "fantasymapcraft 1.2.3 (0123abcdef, changed)"] {
        assert!(unpacked::says(said, "1.2.3"), "{said}");
    }
    assert!(unpacked::says(&format!("fantasymapcraft {}", about::version(VERSION)), VERSION), "this very program");
    for said in ["fantasymapcraft 1.2.30", "fantasymapcraft 1.2.3-rc.1", "fantasymapcraft 1.2.3 (yours)", "fantasymapcraft 1.2.4 (0123abcdef)", "1.2.3", ""] {
        assert!(!unpacked::says(said, "1.2.3"), "{said}");
    }
}

const CUT: &str = "FMC_TEST_CUT_OFF_AT";

/// The process that [`cut_off`] starts and that ends in the middle; by itself it does nothing.
#[test]
fn an_update_that_is_cut_off() {
    let Ok(cut) = std::env::var(CUT) else { return };
    let (dir, at) = cut.split_once('|').unwrap();
    let (dir, updates) = (Path::new(dir), Path::new(dir).join("data/updates"));
    let folder = Folder::of(&dir.join("apps/fantasymapcraft").join(FILES[0])).unwrap();
    let _held = folder.lock().unwrap().unwrap();
    if let Some(after) = at.strip_prefix("after ") {
        // As when no window comes back (`again.rs`): another thread ends the program, wherever this one is.
        let after = Duration::from_millis(after.parse().unwrap());
        std::thread::spawn(move || {
            std::thread::sleep(after);
            std::process::exit(101);
        });
    }
    let step = |step: Step| {
        if format!("{step:?}") == at {
            // As by a signal that cannot be caught: nothing is tidied up.
            std::process::abort();
        }
    };
    let made = stage(&folder, &updates, &package(NEW), &step).unwrap();
    made.switch(&step).unwrap();
    step(Step::Switched);
    // Until the other thread ends it.
    std::thread::sleep(Duration::from_secs(60));
}

fn cut_off(dir: &Path, at: &str) {
    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
    child.args(["--exact", "updates::tests::an_update_that_is_cut_off"]).env(CUT, format!("{}|{at}", dir.display()));
    assert!(!child.output().unwrap().status.success(), "{at}");
}

/// The program that ends itself because no window came back does not wait for an update: wherever that is, the folder is all of one version, which starts
/// and tidies up.
#[test]
fn a_program_that_ends_itself_in_an_update_leaves_one_whole_version() {
    for after in [0, 2, 5, 10, 20, 40, 80, 400] {
        let (dir, apps, updates, folder) = copy();
        cut_off(dir.path(), &format!("after {after}"));
        let version = whole(&folder.path());
        assert!(version == NEW || version == VERSION, "{version}");
        unpacked::shown(&updates, &folder.program(), &folder.program(), &version);
        assert!(beside(&apps).is_empty() && whole(&folder.path()) == version);
    }
}

/// Killed at any step, the folder is all of one version, which starts and tidies up; and from the switch until the new one has shown its first pictures, the
/// old one can take its place back.
#[test]
fn an_update_cut_off_anywhere_leaves_one_whole_version() {
    for (at, version) in [(Step::Made, VERSION), (Step::Begun, VERSION), (Step::Staged, VERSION), (Step::Looked, VERSION), (Step::Switched, NEW)] {
        let (dir, apps, updates, folder) = copy();
        let cut = || cut_off(dir.path(), &format!("{at:?}"));
        cut();
        assert_eq!(whole(&folder.path()), version, "{at:?}");
        assert_eq!(beside(&apps).len(), 1);
        if at == Step::Switched {
            let before = folder.before(&updates).unwrap();
            assert_eq!(whole(before.parent().unwrap().parent().unwrap()), VERSION);
            // Not over a map that was saved there meanwhile.
            std::fs::write(folder.path().join("vale.fmap"), "a map").unwrap();
            assert!(unpacked::put_back(&updates, &before).unwrap_err().contains("vale.fmap"));
            std::fs::remove_file(folder.path().join("vale.fmap")).unwrap();
            let (back, failed) = unpacked::put_back(&updates, &before).unwrap();
            assert_eq!((back, failed.as_str()), (folder.clone(), NEW));
            assert!(whole(&folder.path()) == VERSION && beside(&apps).is_empty());
            assert!(unpacked::put_back(&updates, &folder.program()).is_err());
            cut();
        }
        let held = folder.lock().unwrap().unwrap();
        unpacked::shown(&updates, &folder.program(), &folder.program(), version);
        assert_eq!(beside(&apps).len(), 1, "another window is at it");
        // Let go of a moment later, as by a program that the one which ended was just starting.
        let lets_go = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(held);
        });
        unpacked::shown(&updates, &folder.program(), &folder.program(), version);
        lets_go.join().unwrap();
        assert!(beside(&apps).is_empty());
        assert_eq!(whole(&folder.path()), version, "{at:?}");
        // And the next one goes through.
        stage(&folder, &updates, &package(NEW), &|_| {}).unwrap().switch(&|_| {}).unwrap();
        assert_eq!(whole(&folder.path()), NEW);
    }
}

/// Writes a program for a test, in a process of its own: one that this process had open for writing could not be started while another test starts one.
fn program(at: &Path, text: &str) {
    let made = std::process::Command::new("/bin/sh").args(["-c", r#"printf '%s\n' "$2" >"$1" && chmod 755 "$1""#, "sh"]).arg(at).arg(text).status().unwrap();
    assert!(made.success());
}

/// The new version is started once this one has ended; if it ends with a failure while the one before is there, that one is started to put itself back.
#[test]
fn a_version_that_fails_as_it_starts_is_followed_by_the_one_before() {
    for (code, kept, started) in [(0, true, "new\n"), (1, true, "new\nold --put-back\n"), (1, false, "new\n")] {
        let (dir, _, updates, folder) = copy();
        stage(&folder, &updates, &package(NEW), &|_| {}).unwrap().switch(&|_| {}).unwrap();
        let (said, before) = (dir.path().join("said"), folder.before(&updates).unwrap());
        let restart = Place::Unpacked(folder.clone()).restart(&updates);
        program(&folder.program(), &format!("#!/bin/sh\necho new >>{0}; exit {code}", said.display()));
        program(&before, &format!("#!/bin/sh\necho old \"$@\" >>{}", said.display()));
        if !kept {
            std::fs::remove_file(&before).unwrap();
        }
        // A process that has ended already.
        let mut ended = std::process::Command::new("/bin/true").spawn().unwrap();
        ended.wait().unwrap();
        restart.command(ended.id()).status().unwrap();
        assert_eq!(std::fs::read_to_string(&said).unwrap(), started);
    }
}

/// What root does, with stand-ins for the system's tools. `pkexec` stands for the wait for the password: what it does to the file in the person's folder is
/// what somebody else's program could.
struct Root {
    dir: tempfile::TempDir,
    script: String,
}

const SIGNED: &str = "signed";

impl Root {
    /// `installed`: what the package database says; `package`: the version the package says it is.
    fn new(installed: &str, package: &str) -> Root {
        let dir = tempfile::tempdir().unwrap();
        let (bin, cache) = (dir.path().join("bin"), dir.path().join("cache"));
        std::fs::create_dir(&bin).unwrap();
        std::fs::create_dir(&cache).unwrap();
        let here = dir.path().display();
        std::fs::write(dir.path().join("state"), installed).unwrap();
        std::fs::write(dir.path().join("changes"), "Inst fantasymapcraft [1] (2)\nConf fantasymapcraft (2)\n").unwrap();
        std::fs::write(dir.path().join("does"), "").unwrap();
        program(&bin.join("dpkg-query"), &format!("#!/bin/sh\ncat {here}/state"));
        let field = format!(
            "#!/bin/sh\n[ \"$1\" = --fsys-tarfile ] && exec head -c 1000000 /dev/zero\ncase $3 in Package) echo fantasymapcraft ;; *) echo '{package}' ;; esac"
        );
        program(&bin.join("dpkg-deb"), &field);
        // It compares versions; or installs the last file it is given, unless `does` has it do otherwise.
        let dpkg = format!(
            "if [ \"$1\" = --compare-versions ]; then [ \"$2\" != \"$4\" ] && [ \"$(printf '%s\\n%s\\n' \"$2\" \"$4\" | sort -V | tail -n 1)\" = \"$2\" ]; exit; fi\n\
             echo \"$@\" >>{here}/log\nfor last; do :; done; cat \"$last\" >>{here}/log\n. {here}/does\necho 'installed {package}' >{here}/state"
        );
        program(&bin.join("dpkg"), &format!("#!/bin/sh\n{dpkg}"));
        program(&bin.join("apt-get"), &format!("#!/bin/sh\n[ \"$1\" = -s ] || exit 100\ncat {here}/changes"));
        let script = package::SCRIPT
            .replace("PATH=/usr/sbin:", &format!("PATH={}:/usr/sbin:", bin.display()))
            .replace("/var/cache", &cache.display().to_string())
            .replace("/run/", &format!("{here}/"))
            .replace("/var/lib/dpkg", &here.to_string());
        Root { dir, script }
    }

    /// Where root has its copy.
    fn folder(&self) -> std::path::PathBuf {
        self.dir.path().join("cache/fantasymapcraft-update")
    }

    /// Has `dpkg` do this as it installs.
    fn does(&self, what: &str) {
        std::fs::write(self.dir.path().join("does"), what).unwrap();
    }

    /// Has root install, while `attack` is what happens as the password is asked for.
    fn install(&self, attack: &str) -> (Ended, String) {
        let gate = Gate::default();
        gate.may(true);
        self.install_with(attack, &gate, &Stop::default(), &|| {}, None)
    }

    fn install_with(&self, attack: &str, gate: &Gate, stop: &Stop, begins: &dyn Fn(), change: Option<&str>) -> (Ended, String) {
        let at = |name: &str| self.dir.path().join(name);
        // Another's link may have its name since the last time.
        let _ = std::fs::remove_file(at("package.deb"));
        std::fs::write(at("package.deb"), SIGNED).unwrap();
        program(&at("pkexec"), &format!("#!/bin/sh\nfile={}\n{attack}\nexec \"$@\"", at("package.deb").display()));
        let mut file = std::fs::File::open(at("package.deb")).unwrap();
        let sum = sum(&mut file).unwrap();
        if let Some(change) = change {
            assert!(std::process::Command::new("/bin/sh").args(["-c", change]).env("file", at("package.deb")).status().unwrap().success());
        }
        let _ = std::fs::remove_file(at("log"));
        let package = Package { file, length: SIGNED.len() as u64, sum: &sum, version: NEW };
        let ended = package::install(at("pkexec").to_str().unwrap(), &self.script, package, gate, stop, begins);
        (ended, std::fs::read_to_string(at("log")).unwrap_or_default())
    }

    /// What is left in root's folder, once root has ended.
    fn left(&self) -> usize {
        let cache = self.dir.path().join("cache");
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let left = std::fs::read_dir(&cache).unwrap().count();
            if left == 0 || Instant::now() > until {
                return left;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Between the check and the installation the file is changed, or grown, or another takes its name: root installs the bytes that were signed, or nothing, and
/// is given no more than were there.
#[test]
fn root_installs_what_was_signed_whatever_becomes_of_the_file() {
    let root = Root::new("installed 1.0.0", NEW);
    let (ended, did) = root.install("");
    assert_eq!(ended, Ended::Installed);
    assert!(did.contains(SIGNED) && did.contains("--refuse-downgrade"), "{did}");
    let root = Root::new("installed 1.0.0", NEW);
    for harmless in ["echo theirs >$file.new; mv $file.new $file", "rm $file; ln -s /etc/hostname $file", "truncate -s 600G $file", "echo theirs >>$file"] {
        std::fs::write(root.dir.path().join("state"), "installed 1.0.0").unwrap();
        let (ended, did) = root.install(harmless);
        assert!(ended == Ended::Installed && did.ends_with(SIGNED), "{harmless}: {ended:?} {did}");
    }
    for changed in ["echo theirs >$file", ": >$file", "printf Signed >$file"] {
        std::fs::write(root.dir.path().join("state"), "installed 1.0.0").unwrap();
        let gate = Gate::default();
        gate.may(true);
        assert_eq!(root.install_with("", &gate, &Stop::default(), &|| {}, Some(changed)), (Ended::Another, String::new()), "{changed}");
    }
    assert_eq!(root.install("exit 126").0, Ended::Refused);
    assert_eq!(root.left(), 0);
}

/// What is installed as root looks is what counts, and what the package itself says it is; and no other package may change with it.
#[test]
fn root_goes_back_to_nothing_older_and_changes_nothing_else() {
    for (installed, package, ended) in [
        ("installed 98.9.9", NEW, Ended::Installed),
        ("installed 99.0.0", NEW, Ended::There),
        ("installed 100.0.0", NEW, Ended::There),
        ("installed 1.0.0", "98.0.0", Ended::Another),
    ] {
        let (came, did) = Root::new(installed, package).install("");
        assert_eq!(did.is_empty(), ended != Ended::Installed, "{installed}: {did}");
        assert_eq!(came, ended, "{installed}");
    }
    assert!(matches!(Root::new("half-configured 1.0.0", NEW).install("").0, Ended::Failed(_)));
    // Another program put a newer one in place since root looked: dpkg leaves it, and says that all is well.
    let root = Root::new("installed 1.0.0", NEW);
    root.does(&format!("echo 'installed 100.0.0' >{}/state; exit 0", root.dir.path().display()));
    assert_eq!(root.install("").0, Ended::There);
    for changes in ["Inst libmore (2)\nInst fantasymapcraft (2)\n", "Remv others [1]\nInst fantasymapcraft (2)\n", ""] {
        let root = Root::new("installed 1.0.0", NEW);
        std::fs::write(root.dir.path().join("changes"), changes).unwrap();
        assert_eq!(root.install(""), (Ended::Others, String::new()), "{changes}");
    }
}

/// Root itself holds the package to the limit and the disk to its room, whatever it is told.
#[test]
fn root_fills_no_disk() {
    let mut root = Root::new("installed 1.0.0", NEW);
    let says = |root: &Root, length: &str| {
        let mut sh = std::process::Command::new("/bin/sh");
        sh.args(["-c", &root.script, "sh", &hash(SIGNED.as_bytes()), NEW, length]).stdin(std::process::Stdio::null());
        sh.output().unwrap().status.code()
    };
    for length in ["600000000000", "536870913", "0", "-1", "6; echo", ""] {
        assert_eq!(says(&root, length), Some(91), "{length}");
    }
    let script = root.script.clone();
    root.script = script.replace("most=536870912", &format!("most={}", SIGNED.len() - 1));
    assert_eq!(root.install(""), (Ended::Another, String::new()), "the right package, and too long");
    root.script = script.replace("left=262144", "left=99999999999999");
    assert_eq!(root.install(""), (Ended::NoRoom, String::new()));
    // Each place the package writes to may be a disk of its own, and what is in it counts, not what it says of itself.
    for full in ["/usr", "/usr/bin", "/usr/share", "/var/lib/dpkg"] {
        let root = Root::new("installed 1.0.0", NEW);
        let full = if full.starts_with("/var") { root.dir.path().display().to_string() } else { full.to_owned() };
        let some = 262_144 + 900;
        program(&root.dir.path().join("bin/df"), &format!("#!/bin/sh\nroom=9999999\n[ \"$2\" = {full} ] && room={some}\necho \"/dev/test 1 1 $room 1% /\""));
        assert_eq!(root.install(""), (Ended::NoRoom, String::new()), "{full}");
        assert_eq!(root.left(), 0);
    }
}

/// Any failure after dpkg began may have changed files, even when the recorded version is unchanged. The copy that was summed stays then, and the line a person
/// is given installs that; so does the next try find it, and leaves it.
#[test]
fn an_installation_that_was_broken_off_is_told_as_one() {
    assert_eq!(MENDS.split_once("sudo dpkg --refuse-downgrade -i ").unwrap().1.rsplit_once('/'), Some(("/var/cache/fantasymapcraft-update", "package.deb")));
    assert!(package::SCRIPT.contains("\ndir=/var/cache/fantasymapcraft-update\ndeb=$dir/package.deb\n"));
    let state = |root: &Root| root.dir.path().join("state");
    let kept = |root: &Root| std::fs::read_to_string(root.folder().join("package.deb")).ok();

    let root = Root::new("installed 1.0.0", NEW);
    root.does("echo the disk is full >&2; exit 1");
    assert!(matches!(root.install("").0, Ended::Halfway(why) if why.contains("the disk is full")));
    assert_eq!(kept(&root).as_deref(), Some(SIGNED));
    // Nothing wrong was left of it after all: the next one begins anew.
    root.does("");
    assert_eq!(root.install("").0, Ended::Installed);
    assert_eq!(root.left(), 0);

    // Killed in the middle: nobody knows, and that is what is said.
    for (left, with) in
        [("half-installed 1.0.0", "kill -9 $PPID; exit 1"), ("half-configured 99.0.0", "kill -9 $PPID; exit 1"), ("half-installed 1.0.0", "exit 1")]
    {
        let root = Root::new("installed 1.0.0", NEW);
        root.does(&format!("echo '{left}' >{}; {with}", state(&root).display()));
        assert!(matches!(root.install("").0, Ended::Halfway(_)));
        // What killed root has its lock until it ends too.
        let end = Instant::now() + Duration::from_secs(60);
        let (again, did) = loop {
            let came = root.install("");
            if came.0 != Ended::Elsewhere || Instant::now() > end {
                break came;
            }
        };
        assert!(matches!(again, Ended::Halfway(_)) && did.is_empty(), "{left}: {again:?} {did}");
        assert_eq!(kept(&root).as_deref(), Some(SIGNED), "{left}");
    }

    // Broken by somebody else, and there is nothing to mend it with: no line is given that does not work, nor one for what nobody summed.
    let root = Root::new("half-installed 1.0.0", NEW);
    std::fs::create_dir(root.folder()).unwrap();
    std::fs::write(root.folder().join("coming"), "theirs").unwrap();
    assert!(matches!(root.install("").0, Ended::Failed(_)));
}

/// While the system installs something else dpkg does not begin, which is no broken installation: it is tried again, and given up after a while.
#[test]
fn an_installation_waits_for_another_program_s() {
    let mut root = Root::new("installed 1.0.0", NEW);
    let locked = |held: &str| {
        let count = root.dir.path().join("tries");
        format!("echo >>{0}; if {held}; then echo 'dpkg: error: dpkg frontend lock was locked by another process with pid 7' >&2; exit 2; fi", count.display())
    };
    let (soon, never) = (locked(&format!("[ $(wc -l <{}/tries) -lt 3 ]", root.dir.path().display())), locked("true"));
    root.does(&soon);
    assert_eq!(root.install("").0, Ended::Installed);
    std::fs::write(root.dir.path().join("state"), "installed 1.0.0").unwrap();
    root.does(&never);
    root.script = root.script.replace("-lt 60", "-lt 2");
    assert!(matches!(root.install("").0, Ended::Failed(why) if why.contains("something else")));
    assert_eq!(root.left(), 0);
}

/// Until root has the word nothing is changed: the question for the password is given up at once, and root that has looked at everything ends without the
/// word when the program that asked is closing.
#[test]
fn what_is_asked_can_be_given_up_until_root_has_the_word() {
    let root = Root::new("installed 1.0.0", NEW);
    let stops = |attack: &str, gate: &Gate, stop: Arc<Stop>, after: Duration| {
        let stopped = Arc::clone(&stop);
        std::thread::spawn(move || {
            std::thread::sleep(after);
            stopped.cancel();
        });
        let began = std::cell::Cell::new(false);
        let begun = Instant::now();
        let (ended, did) = root.install_with(attack, gate, &stop, &|| began.set(true), None);
        assert!(ended == Ended::Stopped && did.is_empty() && !began.get(), "{ended:?} {did}");
        assert!(begun.elapsed() < Duration::from_secs(20));
    };
    // Nobody answers.
    let gate = Gate::default();
    gate.may(true);
    stops("exec sleep 600", &gate, Arc::default(), Duration::from_millis(300));
    assert!(gate.close(true), "the program may end while it asks");
    // The password was given, root is ready, and the program is closing.
    stops("", &gate, Arc::default(), Duration::from_secs(2));
    assert_eq!(root.left(), 0, "root ends without the word");
    assert!(!root.dir.path().join("log").exists());
}

/// Of what an earlier installation left in root's folder its own files go and nothing else; and while one is still at it no other begins, nor touches them.
#[test]
fn root_removes_only_what_is_its_own_and_not_in_use() {
    let root = Root::new("installed 1.0.0", NEW);
    let at = |name: &str| root.folder().join(name);
    let ours = ["package.deb", "coming", "plan", "log"];
    std::fs::create_dir(root.folder()).unwrap();
    for name in ours.into_iter().chain(["theirs"]) {
        std::fs::write(at(name), "left").unwrap();
    }
    let lock = std::fs::File::create(root.dir.path().join("fantasymapcraft-update.lock")).unwrap();
    lock.lock().unwrap();
    assert_eq!(root.install(""), (Ended::Elsewhere, String::new()));
    assert!(ours.iter().all(|name| at(name).exists()));
    lock.unlock().unwrap();
    assert_eq!(root.install("").0, Ended::Installed);
    assert!(ours.iter().all(|name| !at(name).exists()) && at("theirs").exists());
}

/// Refusing a private map leaves both its contents and its directory and file permissions in place.
#[test]
fn private_files_are_not_migrated() {
    let (_dir, apps, updates, folder) = copy();
    let private = folder.path().join("private");
    std::fs::create_dir(&private).unwrap();
    std::fs::set_permissions(&private, std::fs::Permissions::from_mode(0o700)).unwrap();
    let map = private.join("vale.fmap");
    std::fs::write(&map, "private map").unwrap();
    std::fs::set_permissions(&map, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(matches!(stage(&folder, &updates, &package(NEW), &|_| {}), Err(Not::Ours(_))));
    assert_eq!(std::fs::read_to_string(&map).unwrap(), "private map");
    assert_eq!(private.metadata().unwrap().permissions().mode() & 0o777, 0o700);
    assert_eq!(map.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    assert!(beside(&apps).is_empty());
}

/// A failed simulation is not an empty or usable plan, even when its output looks right.
#[test]
fn a_failed_apt_plan_changes_nothing() {
    let root = Root::new("installed 1.0.0", NEW);
    let bin = root.dir.path().join("bin/apt-get");
    program(&bin, "#!/bin/sh\necho 'Inst fantasymapcraft (2)'\nexit 100\n");
    assert_eq!(root.install(""), (Ended::Others, String::new()));
}

/// A new directory at a recorded staging pathname is not the directory we made.
#[test]
fn a_replaced_staging_folder_is_left_alone() {
    for switched in [false, true] {
        let (_dir, _apps, updates, folder) = copy();
        let made = stage(&folder, &updates, &package(NEW), &|_| {}).unwrap();
        if switched {
            made.switch(&|_| {}).unwrap();
        }
        let staged = beside(&folder.parent).pop().unwrap();
        let kept = staged.with_extension("kept");
        std::fs::rename(&staged, &kept).unwrap();
        std::fs::create_dir(&staged).unwrap();
        // Even a complete, otherwise valid installation is not ours to delete here.
        for (name, text) in version(VERSION) {
            let path = staged.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        if switched {
            unpacked::shown(&updates, &folder.program(), &folder.program(), NEW);
        } else {
            made.drop_it();
        }
        assert_eq!(whole(&staged), VERSION);
        // And it is in no later update's way.
        folder.tidy(&updates).unwrap();
        stage(&folder, &updates, &package(NEW), &|_| {}).unwrap().drop_it();
        assert_eq!(whole(&staged), VERSION);
    }
}

/// The end of the program and the replacing of its files: whichever is first shuts the other out, and a map being written holds up only the second. What goes
/// on by itself holds the end up for a time.
#[test]
fn the_gate_lets_one_through() {
    let (gate, stop) = (Arc::new(Gate::default()), Arc::new(Stop::default()));
    let enters = |patience: Option<Duration>| {
        let (gate, stop, (tell, told), (leave, left)) = (Arc::clone(&gate), Arc::clone(&stop), channel(), channel::<()>());
        let thread = std::thread::spawn(move || {
            let through = gate.enter(&stop, patience);
            tell.send(through.is_ok()).unwrap();
            let _ = left.recv();
        });
        (thread, told, leave)
    };
    let shut = |told: &Receiver<bool>| told.recv_timeout(Duration::from_millis(200)).is_err();
    let (thread, told, leave) = enters(None);
    assert!(shut(&told), "a map may be being written");
    assert!(gate.close(true));
    gate.may(true);
    assert!(shut(&told), "the program is about to end");
    assert!(gate.close(false));
    assert!(told.recv_timeout(Duration::from_secs(60)).unwrap());
    assert!(!gate.close(true), "files are being replaced");
    drop(leave);
    thread.join().unwrap();
    assert!(gate.close(true) && gate.close(false));

    let (thread, told, leave) = enters(Some(Duration::from_millis(500)));
    assert!(told.recv_timeout(Duration::from_secs(60)).unwrap() && !gate.close(true));
    std::thread::sleep(Duration::from_millis(600));
    assert!(gate.close(true), "it goes on without the program");
    drop(leave);
    thread.join().unwrap();

    let (thread, told, leave) = enters(None);
    stop.cancel();
    assert!(!told.recv_timeout(Duration::from_secs(60)).unwrap(), "stopped");
    drop(leave);
    thread.join().unwrap();
}

/// Two windows remember one thing: what one knows is not lost by what the other writes later.
#[test]
fn what_is_kept_is_one_for_all_windows() {
    let dir = tempfile::tempdir().unwrap();
    let (mut one, mut other) = (SelfUpdate::new(Some(dir.path())), SelfUpdate::new(Some(dir.path())));
    assert!(one.keep(&mut |kept| Kept { looked_ms: Some(5), ..kept }));
    let mut seen = Kept::default();
    assert!(other.keep(&mut |kept| {
        seen = kept;
        Kept { told: true, ..kept }
    }));
    assert_eq!(seen.looked_ms, Some(5), "it is read anew");
    let next = SelfUpdate::new(Some(dir.path())).kept();
    assert!(next.told && next.looked_ms == Some(5));
    assert!(!SelfUpdate::new(None).keep(&mut |kept| kept));
}
