//! Against servers and folders of the test's own: no test asks anybody on the web.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::RwLock;
use std::time::Instant;

use fantasymapcraft_testkit::test_pack;
use ring::signature::{Ed25519KeyPair, KeyPair};

use super::*;

/// What a server does with one path.
#[derive(Clone)]
enum Does {
    Gives(Vec<u8>),
    /// Says it has so many bytes, or says nothing of it, and sends these.
    Says(Option<u64>, Vec<u8>),
    LeadsTo(String),
    /// Begins to answer and goes on without an end, a little at a time.
    Drips,
    /// Takes the question and never answers.
    Silent,
    Fails,
}

/// A server on this computer, with the requests it got.
struct Server {
    base: String,
    does: Arc<RwLock<BTreeMap<String, Does>>>,
    heads: Arc<RwLock<Vec<String>>>,
}

fn serve(mut stream: TcpStream, does: Option<Does>) {
    let head = |status: &str, more: &str| format!("HTTP/1.1 {status}\r\nConnection: close\r\n{more}\r\n");
    let length = |n: u64| format!("Content-Length: {n}\r\n");
    let sent = match does {
        None => stream.write_all(head("404 Not Found", &length(0)).as_bytes()),
        Some(Does::Fails) => stream.write_all(head("500 Oh No", &length(0)).as_bytes()),
        Some(Does::Gives(bytes)) => stream.write_all(head("200 OK", &length(bytes.len() as u64)).as_bytes()).and_then(|()| stream.write_all(&bytes)),
        Some(Does::Says(says, bytes)) => {
            stream.write_all(head("200 OK", &says.map(length).unwrap_or_default()).as_bytes()).and_then(|()| stream.write_all(&bytes))
        }
        Some(Does::LeadsTo(to)) => stream.write_all(head("302 Found", &format!("Location: {to}\r\n{}", length(0))).as_bytes()),
        Some(Does::Silent) => {
            std::thread::sleep(Duration::from_secs(30));
            Ok(())
        }
        Some(Does::Drips) => {
            let mut sent = stream.write_all(head("200 OK", "").as_bytes());
            while sent.is_ok() {
                std::thread::sleep(Duration::from_millis(20));
                sent = stream.write_all(b"#");
            }
            sent
        }
    };
    // Who gave up hears no more.
    drop(sent);
}

impl Server {
    fn new() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (does, heads) = (Arc::new(RwLock::new(BTreeMap::<String, Does>::new())), Arc::new(RwLock::new(Vec::new())));
        let (told, kept) = (Arc::clone(&does), Arc::clone(&heads));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let mut from = BufReader::new(stream.try_clone().unwrap());
                let mut head = || from.by_ref().lines().map_while(Result::ok).take_while(|l| !l.is_empty()).collect::<Vec<String>>();
                let mut lines = head();
                // Asked as a proxy it says yes, and is then whoever was wanted.
                if lines.first().is_some_and(|l| l.starts_with("CONNECT ")) {
                    kept.write().unwrap().push(lines.join("\n"));
                    (&stream).write_all(b"HTTP/1.1 200 OK\r\n\r\n").unwrap();
                    lines = head();
                }
                let Some(path) = lines.first().and_then(|l| l.split(' ').nth(1)).map(str::to_owned) else { continue };
                let does = told.read().unwrap().get(&path).cloned();
                kept.write().unwrap().push(lines.join("\n"));
                std::thread::spawn(move || serve(stream, does));
            }
        });
        Server { base, does, heads }
    }

    fn put(&self, path: &str, does: Does) {
        self.does.write().unwrap().insert(path.to_owned(), does);
    }

    /// The paths asked for since.
    fn asked(&self) -> Vec<String> {
        self.heads.write().unwrap().drain(..).map(|head| head.split(' ').nth(1).unwrap().to_owned()).collect()
    }

    fn address(&self, path: &str) -> Address {
        Address::List(format!("{}{path}", self.base))
    }
}

/// The entry of version `n` of the test package, at `file`, and its bytes.
fn package(n: u32, file: &str) -> (Entry, Vec<u8>) {
    let bytes = test_pack::file(n).unwrap().0;
    let pack = fantasymapcraft_tools::shelf::read(&bytes, &[], &mut || true).unwrap();
    (Entry::of(&pack, PackageFile::read(file).unwrap(), bytes.len() as u64, sum(&bytes)).unwrap(), bytes)
}

fn list(number: u32, entries: &[&Entry]) -> Vec<u8> {
    let entries: String = entries.iter().map(|e| e.to_toml()).collect();
    format!("format = \"fantasymapcraft-package-list\"\nversion = 1\nnumber = {number}\n{entries}").into_bytes()
}

fn pair() -> Ed25519KeyPair {
    Ed25519KeyPair::from_pkcs8(Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).unwrap().as_ref()).unwrap()
}

/// The host with our own list at `server`, signed by `key`, kept in `data`.
fn fetcher(server: &Server, key: &Ed25519KeyPair, data: &Path) -> Fetcher {
    let mut all = Fetcher::new(Some(data));
    all.keys = Arc::new(vec![key.public_key().as_ref().to_vec()]);
    all.ours = server.address("/packages.toml");
    all.web = Web { plain: true, is_far: |_| true, proxy: || None, pause: Duration::from_secs(3), ..Web::default() };
    all
}

fn sign(server: &Server, key: &Ed25519KeyPair, list: &[u8]) {
    server.put("/packages.toml", Does::Gives(list.to_vec()));
    server.put("/packages.toml.sig", Does::Gives(key.sign(signed_as(list).as_bytes()).as_ref().to_vec()));
}

fn until<T>(mut ready: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(it) = ready() {
            return it;
        }
        assert!(Instant::now() < end, "it came to no end");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn wake() -> Wake {
    Arc::new(|| {})
}

fn look(all: &mut Fetcher, place: &Place) -> LookState {
    all.look(place, Some(1), wake());
    until(|| Some(all.looked(place)).filter(|s| !matches!(s, LookState::Looking)))
}

fn found(all: &mut Fetcher, place: &Place) -> Arc<Listing> {
    match look(all, place) {
        LookState::Here(listing) => listing,
        other => panic!("{other:?}"),
    }
}

fn why_not(all: &mut Fetcher, place: &Place) -> NoListing {
    match look(all, place) {
        LookState::Failed(why) => why,
        other => panic!("{other:?}"),
    }
}

fn get(all: &mut Fetcher, wanted: &Wanted) -> Result<Vec<u8>, NotFetched> {
    all.fetch(wanted, wake());
    until(|| match all.fetched() {
        FetchState::Here(bytes) => Some(Ok(bytes.to_vec())),
        FetchState::Failed(why) => Some(Err(why)),
        _ => None,
    })
}

/// Our list is shown and its files fetched, wherever they are; the request says the program and its version, and nothing more.
#[test]
fn our_signed_list_is_read_and_a_package_of_it_fetched() {
    let (server, files, key, data) = (Server::new(), Server::new(), pair(), tempfile::tempdir().unwrap());
    let (entry, bytes) = package(1, "files/test.fmpack");
    sign(&server, &key, &list(3, &[&entry]));
    server.put("/files/test.fmpack", Does::LeadsTo(format!("{}/kept/1?signed=yes", files.base)));
    files.put("/kept/1?signed=yes", Does::Gives(bytes.clone()));
    let mut all = fetcher(&server, &key, data.path());
    let listing = found(&mut all, &Place::Ours);
    assert_eq!(listing.offers[0].entry.as_ref(), &entry);
    assert_eq!(server.asked(), ["/packages.toml", "/packages.toml.sig"], "nothing else is fetched to show it");
    assert_eq!(get(&mut all, &Wanted::Offer(Place::Ours, Arc::clone(&listing.offers[0].entry))), Ok(bytes));
    let heads = files.heads.write().unwrap().clone();
    let mut said: Vec<String> = heads[0].lines().skip(1).map(str::to_lowercase).filter(|l| !l.starts_with("host:")).collect();
    said.sort_unstable();
    let agent = format!("user-agent: {}", crate::updates::AGENT).to_lowercase();
    assert_eq!(said, ["accept-encoding: identity", "accept: */*", &agent]);
}

/// The list in the repository is what programs fetch: changed and not signed again, everybody would be told that it is not ours.
#[test]
fn the_list_in_the_repository_is_signed() {
    let (text, signature) = (include_bytes!("../../../../community/packages.toml"), include_bytes!("../../../../community/packages.toml.sig"));
    assert!(vouches(text, signature, &crate::keys::keys(crate::keys::KEYS)), "sign it again: docs/releasing.md, \"Signing a release\"");
    assert!(read_list(text).is_ok());
}

/// What no key of ours signed is not shown, and without a key nobody is asked.
#[test]
fn nothing_unsigned_is_taken_as_ours() {
    let (server, key) = (Server::new(), pair());
    let text = list(3, &[&package(1, "test.fmpack").0]);
    let signature = |by: &Ed25519KeyPair, of: &[u8]| Does::Gives(by.sign(of).as_ref().to_vec());
    let (stranger, changed) = (signature(&pair(), signed_as(&text).as_bytes()), signature(&key, signed_as(b"another list").as_bytes()));
    // Signed as a release's list of checksums is.
    let itself = signature(&key, &text);
    server.put("/packages.toml", Does::Gives(text));
    let cases = [
        ("none", None),
        ("a stranger's", Some(stranger)),
        ("of another list", Some(changed)),
        ("of its own text", Some(itself)),
        ("too long", Some(Does::Gives(vec![0; 5000]))),
    ];
    for (what, signature) in cases {
        if let Some(signature) = signature {
            server.put("/packages.toml.sig", signature);
        }
        let data = tempfile::tempdir().unwrap();
        assert_eq!(why_not(&mut fetcher(&server, &key, data.path()), &Place::Ours), NoListing::NotVouched, "{what}");
        assert!(!data.path().join("downloads").join(LIST).exists(), "{what}: it is not kept either");
    }
    let data = tempfile::tempdir().unwrap();
    let mut all = fetcher(&server, &key, data.path());
    all.keys = Arc::new(Vec::new());
    assert!(!all.knows_a_key());
}

/// The list is kept with its signature: another start shows it without asking, and knows when it was asked for. A list changed on the disk is none, and an
/// older one from the web is not taken for the newest.
#[test]
fn our_list_is_kept_and_never_goes_back() {
    let (server, key, data) = (Server::new(), pair(), tempfile::tempdir().unwrap());
    let (one, two) = (package(1, "1.fmpack").0, package(2, "2.fmpack").0);
    let new = list(4, &[&one, &two]);
    sign(&server, &key, &new);
    assert_eq!(found(&mut fetcher(&server, &key, data.path()), &Place::Ours).offers.len(), 2);
    server.asked();

    let mut again = fetcher(&server, &key, data.path());
    assert_eq!(again.asked_ms(&Place::Ours), Some(1));
    again.look(&Place::Ours, None, wake());
    let offers = until(|| if let LookState::Here(l) = again.looked(&Place::Ours) { Some(l.offers.len()) } else { None });
    assert!(offers == 2 && server.asked().is_empty());

    sign(&server, &key, &list(3, &[&one]));
    assert_eq!(found(&mut again, &Place::Ours).offers.len(), 2, "the older one is not taken");

    // What was done to the record: the number holds though the list with it is none any more, and nobody's own list is taken for ours.
    let record = data.path().join("downloads").join(LIST);
    let mut text: serde_json::Value = serde_json::from_slice(&std::fs::read(&record).unwrap()).unwrap();
    text["list"] = String::from_utf8(list(9, &[])).unwrap().into();
    std::fs::write(&record, text.to_string()).unwrap();
    assert!(matches!(why_not(&mut again, &Place::Ours), NoListing::NoList(_)), "older than one that was here");
    sign(&server, &key, &new);
    assert_eq!(found(&mut again, &Place::Ours).offers.len(), 2);
}

/// Two windows that fetched different lists: whichever writes last, the newer one is what is kept.
#[test]
fn the_newest_list_is_kept_whichever_window_writes_last() {
    let (server, key, data) = (Server::new(), pair(), tempfile::tempdir().unwrap());
    let (new, old) = (list(8, &[&package(1, "1.fmpack").0]), list(7, &[]));
    sign(&server, &key, &old);
    let mut slow = fetcher(&server, &key, data.path());
    // The slow window is held at the lock while the other one keeps the newer list.
    std::fs::create_dir_all(data.path().join("downloads")).unwrap();
    let held = shared::wait(&data.path().join("downloads"), LOCK).unwrap();
    slow.look(&Place::Ours, Some(1), wake());
    until(|| (server.heads.read().unwrap().len() >= 2).then_some(()));
    let signature = key.sign(signed_as(&new).as_bytes());
    let record = serde_json::json!({ "number": 8, "signature": signature.as_ref(), "list": String::from_utf8(new).unwrap() });
    std::fs::write(data.path().join("downloads").join(LIST), record.to_string()).unwrap();
    drop(held);
    let state = until(|| Some(slow.looked(&Place::Ours)).filter(|s| !matches!(s, LookState::Looking)));
    assert!(matches!(state, LookState::Here(l) if l.offers.len() == 1), "the slow one shows the newer list too");
    let kept: serde_json::Value = serde_json::from_slice(&std::fs::read(data.path().join("downloads").join(LIST)).unwrap()).unwrap();
    assert_eq!(kept["number"], 8);
}

/// A newer list is taken only once its number is kept, and one is told that it was not.
#[test]
fn a_list_whose_number_is_not_kept_is_not_taken() {
    let (server, key, data) = (Server::new(), pair(), tempfile::tempdir().unwrap());
    let mut all = fetcher(&server, &key, data.path());
    let dir = data.path().join("downloads");
    sign(&server, &key, &list(7, &[]));
    found(&mut all, &Place::Ours);
    let new = list(8, &[&package(1, "1.fmpack").0]);
    sign(&server, &key, &new);
    let held = shared::wait(&dir, LOCK).unwrap();
    assert!(matches!(why_not(&mut all, &Place::Ours), NoListing::NotKept(_)));
    drop(held);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let may = |mode| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(mode)).unwrap();
        may(0o500);
        let came = look(&mut all, &Place::Ours);
        // What is kept already is shown all the same.
        sign(&server, &key, &list(7, &[]));
        let old = look(&mut all, &Place::Ours);
        may(0o700);
        assert!(matches!(came, LookState::Failed(NoListing::NotKept(_))), "{came:?}");
        assert!(matches!(old, LookState::Here(_)), "{old:?}");
        sign(&server, &key, &new);
    }
    assert_eq!(found(&mut all, &Place::Ours).offers.len(), 1);
    // Nor by a program that can keep nothing.
    all.dir = None;
    assert!(matches!(why_not(&mut all, &Place::Ours), NoListing::NotKept(_)));
}

/// What was kept is there and cannot be read: that is no first use, and an older list is not taken for the newest. Without the file it is one.
#[test]
fn a_record_that_cannot_be_read_is_no_first_use() {
    let (server, key, data) = (Server::new(), pair(), tempfile::tempdir().unwrap());
    let mut all = fetcher(&server, &key, data.path());
    let record = data.path().join("downloads").join(LIST);
    sign(&server, &key, &list(4, &[]));
    found(&mut all, &Place::Ours);
    sign(&server, &key, &list(3, &[]));
    let whole = std::fs::read(&record).unwrap();
    for spoilt in [&whole[..whole.len() / 2], b"", b"{}", b"[4]"] {
        std::fs::write(&record, spoilt).unwrap();
        let why = why_not(&mut all, &Place::Ours);
        assert!(matches!(&why, NoListing::Spoilt { file, .. } if Path::new(file) == record), "{why:?}");
        assert_eq!(std::fs::read(&record).unwrap(), spoilt, "nothing is written over it");
    }
    std::fs::remove_file(&record).unwrap();
    std::fs::create_dir(&record).unwrap();
    assert!(matches!(why_not(&mut all, &Place::Ours), NoListing::Spoilt { .. }));
    std::fs::remove_dir(&record).unwrap();
    found(&mut all, &Place::Ours);
}

/// Near is what one server's port says: only the host the person typed may be there, and what it, a list or a page leads to may not, wherever it is written.
#[test]
fn nothing_but_what_was_typed_leads_into_the_own_network() {
    static NEAR: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
    let (far, near, key, data) = (Server::new(), Server::new(), pair(), tempfile::tempdir().unwrap());
    NEAR.store(near.base.rsplit(':').next().unwrap().parse().unwrap(), Ordering::Relaxed);
    let mut all = fetcher(&far, &key, data.path());
    all.web.is_far = |at| at.port() != NEAR.load(Ordering::Relaxed);
    let (entry, bytes) = package(1, "x.fmpack");
    for server in [&far, &near] {
        server.put("/x.fmpack", Does::Gives(bytes.clone()));
    }
    // Ours may lead anywhere but there, by its own address or by a file's.
    far.put("/packages.toml", Does::LeadsTo(format!("{}/packages.toml", near.base)));
    assert_eq!(why_not(&mut all, &Place::Ours), NoListing::Near);
    sign(&far, &key, &list(1, &[&entry]));
    let ours = found(&mut all, &Place::Ours);
    far.put("/x.fmpack", Does::LeadsTo(format!("{}/x.fmpack", near.base)));
    assert_eq!(get(&mut all, &Wanted::Offer(Place::Ours, Arc::clone(&ours.offers[0].entry))), Err(NotFetched::Near));
    // Where a link leads on to, though the person said to go there, is not what they typed.
    let typed = Address::Package(format!("{}/x.fmpack", far.base));
    let on = format!("{}/x.fmpack", near.base);
    assert_eq!(get(&mut all, &Wanted::Link { typed: typed.clone(), on: None }), Err(NotFetched::LeadsOn(on.clone())));
    assert_eq!(get(&mut all, &Wanted::Link { typed, on: Some(on.clone()) }), Err(NotFetched::Near));
    assert!(near.asked().is_empty(), "nobody there was asked");

    // Typed, it is asked, and so are the files beside a list there.
    assert_eq!(get(&mut all, &Wanted::Link { typed: Address::Package(on), on: None }), Ok(bytes.clone()));
    near.put("/list.toml", Does::Gives(list(0, &[&entry])));
    let place = Place::Theirs(near.address("/list.toml"));
    let listing = found(&mut all, &place);
    assert_eq!(get(&mut all, &Wanted::Offer(place.clone(), Arc::clone(&listing.offers[0].entry))), Ok(bytes));
    // A name that was far when its list was read is not near for its files.
    all.looks.get_mut(&place).unwrap().lies.near = false;
    assert_eq!(get(&mut all, &Wanted::Offer(place, Arc::clone(&listing.offers[0].entry))), Err(NotFetched::Near));
}

/// A proxy that looks names up itself is asked for the very address that was typed and for GitHub's own, and for nothing else: where that lies nobody here can tell.
#[test]
fn a_proxy_is_asked_for_nothing_but_what_was_typed_and_github() {
    static PROXY: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
    let (proxy, key, data) = (Server::new(), pair(), tempfile::tempdir().unwrap());
    PROXY.store(proxy.base.rsplit(':').next().unwrap().parse().unwrap(), Ordering::Relaxed);
    let mut all = fetcher(&proxy, &key, data.path());
    all.web.proxy = || ureq::Proxy::new(&format!("http://127.0.0.1:{}", PROXY.load(Ordering::Relaxed))).ok();
    let (entry, bytes) = package(1, "x.fmpack");
    proxy.put("/list.toml", Does::Gives(list(0, &[&entry])));
    proxy.put("/x.fmpack", Does::Gives(bytes.clone()));
    let place = Place::Theirs(Address::List("http://list.example/list.toml".to_owned()));
    let listing = found(&mut all, &place);
    assert_eq!(proxy.asked(), ["list.example:80", "/list.toml"]);
    let refused = |at: &str| Err(NotFetched::ByProxy(at.to_owned()));
    assert_eq!(get(&mut all, &Wanted::Offer(place, Arc::clone(&listing.offers[0].entry))), refused("list.example"));
    let link = |at: &str, on: Option<&str>| Wanted::Link { typed: Address::Package(at.to_owned()), on: on.map(str::to_owned) };
    assert_eq!(get(&mut all, &link("http://list.example/a.fmpack", Some("https://other.example/x.fmpack"))), refused("other.example"));
    // Our own list and the files it names are held to the same.
    all.ours = Address::List("https://ours.example/packages.toml".to_owned());
    assert_eq!(why_not(&mut all, &Place::Ours), NoListing::ByProxy("ours.example".to_owned()));
    assert!(proxy.asked().is_empty(), "it was asked for none of them");

    assert_eq!(get(&mut all, &link("http://list.example/x.fmpack", None)), Ok(bytes));
    proxy.asked();
    // The one here is not GitHub, and is found out.
    let came = get(&mut all, &link("http://list.example/a.fmpack", Some("https://github.com/x.fmpack")));
    assert!(matches!(came, Err(NotFetched::NoAnswer(_) | NotFetched::TooSlow)), "{came:?}");
    assert_eq!(proxy.asked()[0], "github.com:443");
}

/// A proxy of the kind that cannot be asked is said, but for what is asked without it.
#[test]
fn a_socks_proxy_is_told() {
    let (server, key, data) = (Server::new(), pair(), tempfile::tempdir().unwrap());
    let mut all = fetcher(&server, &key, data.path());
    all.web.proxy = || ureq::Proxy::builder(ureq::ProxyProtocol::Socks5).host("127.0.0.1").port(1).no_proxy("127.0.0.1").build().ok();
    let place = Place::Theirs(Address::List("http://list.example/list.toml".to_owned()));
    assert_eq!(why_not(&mut all, &place), NoListing::Socks);
    server.put("/list.toml", Does::Gives(list(0, &[])));
    found(&mut all, &Place::Theirs(server.address("/list.toml")));
}

/// A name with both a far and a near address: near is what answered, and only that lets the files beside a list lie near.
#[test]
fn near_is_what_answered_and_not_what_a_name_could_mean() {
    use std::sync::atomic::AtomicU16;
    static FAR: AtomicU16 = AtomicU16::new(0);
    static NEAR: AtomicU16 = AtomicU16::new(0);
    let (far, near, key, data) = (Server::new(), Server::new(), pair(), tempfile::tempdir().unwrap());
    let port = |server: &Server| server.base.rsplit(':').next().unwrap().parse().unwrap();
    FAR.store(port(&far), Ordering::Relaxed);
    NEAR.store(port(&near), Ordering::Relaxed);
    let mut all = fetcher(&far, &key, data.path());
    all.web.is_far = |at| at.port() != NEAR.load(Ordering::Relaxed);
    all.web.names = |uri, config, timeout| {
        let mut both = near::system(&"http://127.0.0.1:1".parse().unwrap(), config, timeout)?;
        assert_eq!(uri.host(), Some("both.example"));
        let one = both[0];
        both.truncate(0);
        for port in [&NEAR, &FAR] {
            both.push(std::net::SocketAddr::new(one.ip(), port.load(Ordering::Relaxed)));
        }
        Ok(both)
    };
    let (entry, bytes) = package(1, "x.fmpack");
    for server in [&far, &near] {
        server.put("/list.toml", Does::Gives(list(0, &[&entry])));
        server.put("/x.fmpack", Does::Gives(bytes.clone()));
    }
    let place = Place::Theirs(Address::List("http://both.example/list.toml".to_owned()));
    let listing = found(&mut all, &place);
    assert!(!far.asked().is_empty() && near.asked().is_empty());
    let wanted = Wanted::Offer(place.clone(), Arc::clone(&listing.offers[0].entry));
    // The far one is gone when the file is fetched: at port 1 nobody answers, and no other test's server is given it.
    FAR.store(1, Ordering::Relaxed);
    assert!(matches!(get(&mut all, &wanted), Err(NotFetched::NoAnswer(_) | NotFetched::TooSlow)));
    assert!(near.asked().is_empty(), "the list was not near");
    // And when the list is asked for again, which the person typed: then it is near, and so may its files be.
    found(&mut all, &place);
    assert_eq!(get(&mut all, &wanted), Ok(bytes));
    assert_eq!(near.asked(), ["/list.toml", "/x.fmpack"]);
}

/// A stranger's list and what it leads to stay on its host, whatever it says; what it is asked for ends, and is no more than it may be.
#[test]
fn a_strangers_list_leads_nowhere_and_is_bounded() {
    let (server, other, key, data) = (Server::new(), Server::new(), pair(), tempfile::tempdir().unwrap());
    let mut all = fetcher(&server, &key, data.path());
    let place = Place::Theirs(server.address("/a/list.toml"));
    let mut of = |does: Does| {
        server.put("/a/list.toml", does);
        why_not(&mut all, &place)
    };
    let there = host(&other.base).to_owned();
    assert_eq!(of(Does::LeadsTo(format!("{}/list.toml", other.base))), NoListing::Elsewhere(there.clone()));
    assert_eq!(of(Does::LeadsTo("http://example.org/a".to_owned())), NoListing::Insecure);
    assert_eq!(of(Does::LeadsTo("FTP://example.org/a".to_owned())), NoListing::Insecure);
    for none in ["", "file:///etc/passwd", "https://anna:secret@example.org/", "https://"] {
        assert!(matches!(of(Does::LeadsTo(none.to_owned())), NoListing::NoAnswer(_)), "{none}");
    }
    assert!(matches!(of(Does::LeadsTo("list.toml".to_owned())), NoListing::NoAnswer(_)), "round and round");
    assert!(matches!(of(Does::Fails), NoListing::NoAnswer(_)));
    assert!(matches!(of(Does::Says(Some(9_000_000), Vec::new())), NoListing::NoList(_)), "by its word");
    assert!(matches!(of(Does::Says(None, vec![b'#'; 5_000_000])), NoListing::NoList(_)), "by its bytes");
    assert!(matches!(of(Does::Gives(b"<html>".to_vec())), NoListing::NoList(_)));
    assert_eq!(of(Does::Silent), NoListing::TooSlow);
    assert!(other.asked().is_empty(), "nobody else was asked");
    // Within the host it may lead on.
    let (entry, bytes) = package(1, "x/test.fmpack");
    server.put("/a/list.toml", Does::LeadsTo("/b/real.toml".to_owned()));
    server.put("/b/real.toml", Does::Gives(list(0, &[&entry])));
    let listing = found(&mut all, &place);

    // Its package: beside where the list was found, of the length and the sum it is said to have.
    let wanted = Wanted::Offer(place, Arc::clone(&listing.offers[0].entry));
    server.put("/b/x/test.fmpack", Does::Gives(bytes.clone()));
    assert_eq!(get(&mut all, &wanted), Ok(bytes.clone()));
    let mut changed = bytes.clone();
    changed[100] ^= 1;
    let longer = [&bytes[..], b"more"].concat();
    for (does, why) in [
        (Does::Gives(changed), NotFetched::Changed),
        (Does::Says(None, longer), NotFetched::Changed),
        (Does::Says(None, bytes[..99].to_vec()), NotFetched::Changed),
        (Does::LeadsTo(format!("{}/test.fmpack", other.base)), NotFetched::Elsewhere(there)),
        (Does::Silent, NotFetched::TooSlow),
    ] {
        server.put("/b/x/test.fmpack", does);
        assert_eq!(get(&mut all, &wanted), Err(why));
    }
    let mut far = (*listing.offers[0].entry).clone();
    far.file = PackageFile::read("https://example.org/test.fmpack").unwrap();
    let Wanted::Offer(place, _) = wanted else { panic!() };
    assert_eq!(get(&mut all, &Wanted::Offer(place, Arc::new(far))), Err(NotFetched::Elsewhere("example.org".to_owned())));
    assert!(other.asked().is_empty());
}

/// Where a list is said to be found is written as an address that was typed is, so that its files are held to the same host.
#[test]
fn where_a_list_is_found_is_an_address_like_a_typed_one() {
    let file = |at: &str, file: &str| super::list_at(at).file(&PackageFile::read(file).unwrap(), false);
    let own = Some("https://example.org/Test.fmpack".to_owned());
    for at in ["https://EXAMPLE.org", "https://Example.Org/", "https://example.org?of=a/b", "https://EXAMPLE.ORG/list.toml?of=a/b"] {
        assert_eq!(file(at, "Test.fmpack"), own, "{at}");
        assert_eq!(file(at, "https://example.org/Test.fmpack"), own, "{at}");
        assert_eq!(file(at, "https://other.example/Test.fmpack"), None, "{at}");
    }
    assert_eq!(file("https://example.org:8443/A%20b/list.toml", "Test.fmpack").as_deref(), Some("https://example.org:8443/A%20b/Test.fmpack"));
}

/// A list that leads on to its bare host has its files there: a name in it that looks like a host is a folder's, and nobody else is asked.
#[test]
fn a_list_at_the_root_of_its_host_names_no_other_host() {
    let (server, key, data) = (Server::new(), pair(), tempfile::tempdir().unwrap());
    let mut all = fetcher(&server, &key, data.path());
    let place = Place::Theirs(server.address("/list.toml"));
    let (mut entry, bytes) = package(1, "test.fmpack");
    // A name in a list has no colon, so the other host is one without a port.
    entry.file = PackageFile::read("localhost/test.fmpack").unwrap();
    server.put("/localhost/test.fmpack", Does::Gives(bytes.clone()));
    for query in ["", "?of=a/b"] {
        server.put("/list.toml", Does::LeadsTo(format!("{}{query}", server.base)));
        server.put(&format!("/{query}"), Does::Gives(list(0, &[&entry])));
        let listing = found(&mut all, &place);
        let wanted = Wanted::Offer(place.clone(), Arc::clone(&listing.offers[0].entry));
        assert_eq!(get(&mut all, &wanted), Ok(bytes.clone()), "{query}");
    }
}

/// One that sends a little now and then is stopped at once, by the person or by the time a file may take.
#[test]
fn a_slow_server_can_be_stopped_and_ends() {
    let (server, key, data) = (Server::new(), pair(), tempfile::tempdir().unwrap());
    server.put("/drips.fmpack", Does::Drips);
    let mut all = fetcher(&server, &key, data.path());
    let address = Address::Package(format!("{}/drips.fmpack", server.base));
    all.fetch(&Wanted::Link { typed: address.clone(), on: None }, wake());
    until(|| matches!(all.fetched(), FetchState::Fetching { done: 1.., total: 0 }).then_some(()));
    all.stop();
    assert_eq!(all.fetched(), FetchState::Failed(NotFetched::Stopped));
    assert_eq!(all.fetched(), FetchState::Idle, "told once");
    let bounds = Bounds { bytes: 1000, time: Duration::from_millis(200) };
    let came = all.web.get(Ask { address: address.text(), leads: Leads::OnePlace, typed: true, bounds }, &AtomicBool::new(false), &mut |_, _| {});
    assert_eq!(came, Err(NotGot::TooSlow));
}

/// The link of a single package. Where it leads on to another host the person is asked, and it is fetched from there once they said yes; one that leads on
/// again asks again.
#[test]
fn a_packages_own_address_is_fetched() {
    let (server, key, data) = (Server::new(), pair(), tempfile::tempdir().unwrap());
    let mut all = fetcher(&server, &key, data.path());
    let (_, bytes) = package(1, "x.fmpack");
    let wanted = Wanted::Link { typed: Address::Package(format!("{}/x.fmpack", server.base)), on: None };
    assert_eq!(get(&mut all, &wanted), Err(NotFetched::NotThere));
    server.put("/x.fmpack", Does::Gives(bytes.clone()));
    assert_eq!(get(&mut all, &wanted), Ok(bytes));
    server.put("/x.fmpack", Does::Says(Some(MAX_PACKAGE_BYTES + 1), Vec::new()));
    assert_eq!(get(&mut all, &wanted), Err(NotFetched::TooLarge));

    let (second, third) = (Server::new(), Server::new());
    let (_, bytes) = package(2, "x.fmpack");
    let to = |server: &Server| format!("{}/kept?for=a+moment", server.base);
    server.put("/x.fmpack", Does::LeadsTo(to(&second)));
    second.put("/kept?for=a+moment", Does::LeadsTo(to(&third)));
    third.put("/kept?for=a+moment", Does::Gives(bytes.clone()));
    assert_eq!(get(&mut all, &wanted), Err(NotFetched::LeadsOn(to(&second))));
    let Wanted::Link { typed, .. } = wanted else { panic!() };
    let on = |server| Wanted::Link { typed: typed.clone(), on: Some(to(server)) };
    assert_eq!(get(&mut all, &on(&second)), Err(NotFetched::LeadsOn(to(&third))));
    assert_eq!(get(&mut all, &on(&third)), Ok(bytes));
}

/// Every package in a folder is there with itself, what is none is named, and one that is changed after it was looked at is not taken for the one that was shown.
#[test]
fn a_folder_is_looked_through() {
    let (server, key, data) = (Server::new(), pair(), tempfile::tempdir().unwrap());
    let mut all = fetcher(&server, &key, data.path());
    let here = tempfile::tempdir().unwrap();
    let (one, two) = (package(1, "a.fmpack"), package(2, "b.FMPACK"));
    std::fs::write(here.path().join("a.fmpack"), &one.1).unwrap();
    std::fs::write(here.path().join("b.FMPACK"), &two.1).unwrap();
    std::fs::write(here.path().join("bad.fmpack"), b"no package").unwrap();
    std::fs::write(here.path().join("notes.txt"), b"mine").unwrap();
    std::fs::create_dir(here.path().join("folder.fmpack")).unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("mine.fmpack"), &one.1).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.path().join("mine.fmpack"), here.path().join("leads-out.fmpack")).unwrap();
    let place = Place::Theirs(Address::read(here.path().to_str().unwrap()).unwrap());
    let listing = found(&mut all, &place);
    assert_eq!(listing.offers.iter().map(|o| o.entry.as_ref()).collect::<Vec<_>>(), [&one.0, &two.0]);
    assert!(listing.offers.iter().all(|o| o.pack.is_some()));
    assert_eq!(
        listing.no_packages.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(),
        if cfg!(unix) { vec!["bad.fmpack", "leads-out.fmpack"] } else { vec!["bad.fmpack"] }
    );
    let wanted = Wanted::Offer(place.clone(), Arc::clone(&listing.offers[0].entry));
    assert_eq!(get(&mut all, &wanted), Ok(one.1));
    std::fs::write(here.path().join("a.fmpack"), &two.1).unwrap();
    assert_eq!(get(&mut all, &wanted), Err(NotFetched::Changed));
    std::fs::remove_file(here.path().join("a.fmpack")).unwrap();
    assert_eq!(get(&mut all, &wanted), Err(NotFetched::NotThere));

    // A list on this computer has its packages beside it, and leads to nobody on the web.
    let mut far = two.0.clone();
    (far.version, far.file) = (9, PackageFile::read("https://example.org/b.fmpack").unwrap());
    std::fs::write(here.path().join("mine.toml"), list(0, &[&two.0, &far])).unwrap();
    let place = Place::Theirs(Address::read(here.path().join("mine.toml").to_str().unwrap()).unwrap());
    let listing = found(&mut all, &place);
    let mut of = |n: usize| get(&mut all, &Wanted::Offer(place.clone(), Arc::clone(&listing.offers[n].entry)));
    assert_eq!((of(0), of(1)), (Ok(two.1), Err(NotFetched::Elsewhere("example.org".to_owned()))));

    let gone = Place::Theirs(Address::read(here.path().join("gone").to_str().unwrap()).unwrap());
    assert_eq!(why_not(&mut all, &gone), NoListing::NotThere);
}

/// However many names a folder has, no more are held than are shown, by their order; and what is no package's name counts against the time and not the number.
#[test]
fn a_folder_without_an_end_is_not_read_to_it() {
    let endless = |ending: &'static str| (0u64..).map(move |n| Ok(format!("{:06}{ending}", 999_999 - n).into()));
    let (some, more) = names(endless(".fmpack"), &AtomicBool::new(false)).unwrap();
    assert!(more && some.len() == MAX_FILES);
    let least = format!("{:06}.fmpack", 1_000_000 - MAX_NAMES);
    assert_eq!(some.first(), Some(&least));
    let (none, more) = names(endless(".txt"), &AtomicBool::new(false)).unwrap();
    assert!(more && none.is_empty());
}

/// The list in the repository is whole, and its files are where the program looks for them.
#[test]
fn the_list_in_the_repository_is_whole() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let at = about::PACKAGE_LIST.split_once("/raw/HEAD/").unwrap().1;
    let list = PackageList::read(&std::fs::read(root.join(at)).unwrap()).unwrap();
    assert!(list.left_out == 0 && !list.more);
    for entry in &list.entries {
        let PackageFile::Beside(parts) = &entry.file else { continue };
        let mut file = root.join(at).parent().unwrap().to_owned();
        file.extend(parts.iter().map(|p| p.as_str()));
        let bytes = std::fs::read(&file).unwrap();
        assert!(bytes.len() as u64 == entry.bytes && sum(&bytes) == entry.sha256, "{}", file.display());
        let pack = fantasymapcraft_tools::shelf::read(&bytes, &[], &mut || true).unwrap();
        let is = Entry::of(&pack, entry.file.clone(), entry.bytes, entry.sha256).unwrap();
        let says = Entry { preview: None, withdrawn: None, ..entry.clone() };
        assert_eq!(is, says, "the list says of it what it is");
    }
}
