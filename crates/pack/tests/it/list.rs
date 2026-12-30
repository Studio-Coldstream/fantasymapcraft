//! Lists of packages to download and their addresses (docs/pack-format.md §11): strangers write both.

use craft_testkit::hostile::{HammerConfig, hammer};
use fantasymapcraft_pack::list::{Address, Entry, MAX_ENTRIES, MAX_PREVIEW_BYTES, NotAList, NotAnAddress, PackageFile, PackageList, host, is_one_place};
use fantasymapcraft_pack::{Pack, PackLimits, Sha256};

use crate::outside::{DUNE, PACK};

const HEAD: &str = "format = \"fantasymapcraft-package-list\"\nversion = 1\nnumber = 7\n";

fn entry(changed: &[(&str, &str)]) -> String {
    let sum = "ab".repeat(32);
    let sum = format!("{sum:?}");
    let mut all = vec![
        ("id", "\"anna.desert\""),
        ("version", "2"),
        ("name", "\"Desert\""),
        ("maker", "\"Anna\""),
        ("licence", "\"CC0-1.0\""),
        ("modes", "[\"world\"]"),
        ("symbols", "24"),
        ("bytes", "40000"),
        ("sha256", &sum),
        ("file", "\"files/desert 2.fmpack\""),
    ];
    for (key, value) in changed {
        all.retain(|(k, _)| k != key);
        all.push((key, value));
    }
    let lines: String = all.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("{k} = {v}\n")).collect();
    format!("[[package]]\n{lines}")
}

fn read(entries: &str) -> PackageList {
    PackageList::read(format!("{HEAD}{entries}").as_bytes()).unwrap()
}

/// An entry that says what no package can be is left out, and those beside it are read all the same; so is one of a later list with more to
/// say than this program knows.
#[test]
fn an_entry_that_cannot_be_is_left_out_and_the_others_stay() {
    let long = format!("{:?}", "x".repeat(300));
    let preview = format!("{:?}", "A".repeat(MAX_PREVIEW_BYTES * 2));
    let wrong: &[(&str, &str)] = &[
        // Only those with a maker's name before a dot are made by others.
        ("id", "\"world-parchment\""),
        ("id", "\"../anna.x\""),
        ("version", "0"),
        ("version", "-1"),
        ("name", "\"\""),
        ("name", &long),
        ("name", "\"a\\u202Eb\""),
        ("maker", "\"a\\nb\""),
        ("maker", &long),
        ("licence", "\"<script>\""),
        ("modes", "[]"),
        ("modes", "[\"space\"]"),
        ("symbols", "0"),
        ("symbols", "4000000000"),
        ("symbols", "-1"),
        ("bytes", "0"),
        ("bytes", "9000000000000000000"),
        ("sha256", "\"ab\""),
        ("file", ""),
        ("file", "\"../desert.fmpack\""),
        ("file", "\"/etc/desert.fmpack\""),
        ("file", "\"C:\\\\desert.fmpack\""),
        ("file", "\"a//desert.fmpack\""),
        ("file", "\"desert.exe\""),
        ("file", "\"http://example.org/desert.fmpack\""),
        ("file", "\"file:///home/desert.fmpack\""),
        ("file", "\"https://a@example.org/desert.fmpack\""),
        ("preview", "\"no base64!\""),
        ("preview", &preview),
        ("withdrawn", "\"\""),
    ];
    let good = entry(&[("id", "\"ben.ice\""), ("colour_of_next_year", "{ a = 1 }")]);
    for change in wrong {
        let list = read(&format!("{}{good}", entry(&[*change])));
        assert_eq!((list.left_out, list.entries.len(), list.number), (1, 1, 7), "{change:?}");
        assert_eq!(list.entries[0].id.as_str(), "ben.ice");
    }
    // The same version twice: whichever is the true one, only the first is shown.
    let list = read(&format!("{}{}{}", entry(&[]), entry(&[("name", "\"Another\"")]), entry(&[("version", "3")])));
    assert_eq!(list.entries.iter().map(|e| (e.version, e.name.as_str())).collect::<Vec<_>>(), [(2, "Desert"), (3, "Desert")]);
    assert_eq!(list.left_out, 1);
}

#[test]
fn a_list_is_told_from_what_is_none_and_from_a_later_one() {
    let of = |text: &str| PackageList::read(text.as_bytes());
    assert!(of(HEAD).unwrap().entries.is_empty());
    assert_eq!(of(&HEAD.replace("version = 1", "version = 2\npackage = 3")), Err(NotAList::Newer));
    for none in ["", "<html>Sign in</html>", "format = \"other\"\nversion = 1", &format!("{HEAD}package = 3"), &HEAD.replace("version = 1", "")] {
        assert!(matches!(of(none), Err(NotAList::Other(_))), "{none}");
    }
    let many: String = (0..MAX_ENTRIES + 5).map(|n| entry(&[("version", &(n + 1).to_string())])).collect();
    let list = read(&many);
    assert!(list.more && list.entries.len() == MAX_ENTRIES);
}

/// However deep or broken the text, reading it ends without breaking the program.
#[test]
fn lists_from_hostile_bytes_are_refused_or_within_their_limits() {
    let seed = format!("{HEAD}{}{}", entry(&[("preview", "\"iVBORw0KGgo=\"")]), entry(&[("id", "\"ben.ice\""), ("withdrawn", "\"Unsafe\"")]));
    hammer(&HammerConfig::new("a list of packages", 2000), seed.as_bytes(), |bytes| {
        for entry in PackageList::read(bytes).map(|l| l.entries).unwrap_or_default() {
            assert!(!entry.name.is_empty() && entry.bytes > 0 && !entry.modes.is_empty());
            assert_eq!(read(&entry.to_toml()).entries, [entry], "as it is written it is read");
        }
    });
    let deep = 200_000;
    for text in [
        format!("{HEAD}a = {}", "[".repeat(deep)),
        format!("{HEAD}{}a = 1", "a.".repeat(deep)),
        format!("{HEAD}[{}a]", "a.".repeat(deep)),
        format!("{HEAD}a = {}", "{a=".repeat(deep)),
        format!("{HEAD}{}", "[[package]]\n".repeat(deep)),
    ] {
        let _ = PackageList::read(text.as_bytes());
    }
}

/// What the program writes of a package for a list is read again as what the package is.
#[test]
fn what_is_written_of_a_package_is_read_again() {
    let files =
        [("pack.toml", PACK.as_bytes()), ("symbols/terrain.dune.1.toml", DUNE.as_bytes()), ("palettes/symbols.toml", crate::outside::PALETTE.as_bytes())];
    let pack = Pack::load(&files, &PackLimits::default()).unwrap();
    let mut of = Entry::of(&pack, PackageFile::read("öken.fmpack").unwrap(), 5, Sha256([3; 32])).unwrap();
    of.preview = Some(vec![1, 2, 3]);
    assert_eq!((of.name.as_str(), of.maker.as_str(), of.symbols), ("Öken 砂漠", "Anna", 1));
    assert_eq!(read(&of.to_toml()).entries, [of]);
}

#[test]
fn an_address_is_whole_and_safe_or_none() {
    let list = |text: &str| Ok(Address::List(text.to_owned()));
    assert_eq!(Address::read("https://Example.org/maps"), list("https://example.org/maps/packages.toml"));
    assert_eq!(Address::read(" HTTPS://example.org "), list("https://example.org/packages.toml"));
    assert_eq!(Address::read("https://example.org:8443/a/my.toml"), list("https://example.org:8443/a/my.toml"));
    // A host that looks like a file is a host.
    assert_eq!(Address::read("https://my.toml"), list("https://my.toml/packages.toml"));
    assert_eq!(Address::read("https://example.org/a/Dunes.FMPACK"), Ok(Address::Package("https://example.org/a/Dunes.FMPACK".to_owned())));
    for here in ["/home/anna/packs", "C:\\packs", "\\\\server\\packs"] {
        assert_eq!(Address::read(here), Ok(Address::Here(here.to_owned())));
    }
    assert_eq!(Address::read("HTTP://example.org/a"), Err(NotAnAddress::Insecure));
    for neither in [
        "",
        "packs",
        "example.org/packs",
        "../packs",
        "file:///home",
        "ftp://example.org/",
        "https://",
        "https:///a",
        "https://anna:secret@example.org/a",
        "https://example.org/a?b=c",
        "https://example.org/a#b",
        "https://example.org/../a",
        "https://example.org/a b",
        "https://example.org:0/a",
        "https://example.org:99999/a",
        "https://exämple.org/a",
        "https://ex..org/a",
        &format!("https://example.org/{}", "a".repeat(2000)),
    ] {
        assert_eq!(Address::read(neither), Err(NotAnAddress::Neither), "{neither}");
    }
}

/// What a person gave is kept as it is read, so that reading it again gives the same.
#[test]
fn an_address_is_read_again_as_itself() {
    for text in ["https://example.org", "https://example.org/a/x.fmpack", "https://example.org/a/list.toml", "/home/anna"] {
        let address = Address::read(text).unwrap();
        assert_eq!(Address::read(address.text()).unwrap(), address);
    }
}

/// A list on the web leads to files on its own host only, but for the project's own.
#[test]
fn a_list_leads_nowhere_else() {
    let list = Address::read("https://example.org/anna/list.toml").unwrap();
    let file = |text: &str| PackageFile::read(text).unwrap();
    assert_eq!(list.file(&file("files/öken 2.fmpack"), false).as_deref(), Some("https://example.org/anna/files/%C3%B6ken%202.fmpack"));
    let near = file("https://example.org/x.fmpack");
    assert_eq!(list.file(&near, false).as_deref(), Some("https://example.org/x.fmpack"));
    for elsewhere in ["https://example.com/x.fmpack", "https://example.org.example.com/x.fmpack", "https://example.org:444/x.fmpack"] {
        assert_eq!(list.file(&file(elsewhere), false), None);
        assert_eq!(list.file(&file(elsewhere), true).as_deref(), Some(elsewhere));
    }
    // The releases of GitHub are open to every list; the hosts it keeps their files at only from there.
    let release = "https://github.com/anna/x/releases/download/v1/x.fmpack";
    assert_eq!(list.file(&file(release), false).as_deref(), Some(release));
    let files = "release-assets.githubusercontent.com";
    assert_eq!(list.file(&file(&format!("https://{files}/x.fmpack")), false), None);
    assert!(is_one_place("github.com", files) && is_one_place("github.com", "raw.githubusercontent.com") && is_one_place("example.org", "example.org"));
    for (from, to) in [("example.org", files), (files, "github.com"), ("github.com", "anna.githubusercontent.com"), ("github.com", "github.com.example.org")] {
        assert!(!is_one_place(from, to), "{from} {to}");
    }
    assert_eq!(host("https://example.org:444/x"), "example.org:444");
}
