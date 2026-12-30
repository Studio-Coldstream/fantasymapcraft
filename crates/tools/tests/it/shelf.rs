//! The packs a person added (`shelf`): the very file, the person's word beside it, two windows, crashes, and what somebody does to the folder.

use std::sync::Arc;

use fantasymapcraft_base::io::{DirCap, Name, OwnedDir};
use fantasymapcraft_engine::NotOffered;
use fantasymapcraft_format::fmpack;
use fantasymapcraft_pack::{Mode, Pack, PackId, PackKey, PackLimits, Sha256};
use fantasymapcraft_testkit::memfs::{Fault, MemFs, Outcome};
use fantasymapcraft_tools::packs::host_packs;
use fantasymapcraft_tools::shelf::{Added, Found, Listed, PackShelf};

const DUNE: &str = "id = \"terrain.dune.1\"\nmode = \"world\"\nslot = \"terrain.dune\"\nweight = 1\nview = \"oblique\"\nsize = [4096, 2048]\nanchor = [2048, 2048]\n\
                    default_size = 1024\nfootprint = { outer = [[0, 1024], [0, 2048], [4096, 2048], [4096, 1024]] }\n\
                    [[parts]]\nrole = \"ground\"\nkind = \"fill\"\nfill = [{ outer = [[0, 2048], [4096, 2048], [TOP, 0]] }]\n";

/// The pack file of `id` at `version`, its dune's top at `top`, that says it has the same dune as `was`.
pub(crate) fn file(id: &str, version: u32, top: i64, was: Option<&Pack>) -> (Vec<u8>, Pack) {
    let manifest = format!(
        "format = 3\nid = \"{id}\"\nversion = {version}\nname = \"Desert\"\nauthors = [\"Anna\"]\nlicence = \"CC0-1.0\"\nmade = \"hand\"\nmodes = [\"world\"]\n\
         symbol_palettes = {{ world = \"symbols\" }}\n"
    );
    let palette = "id = \"symbols\"\nname = \"Desert\"\nmode = \"world\"\nroles = { ground = \"#d8c49a\" }\nprint = { ground = { grey = 255 } }\n";
    let dune = DUNE.replace("TOP", &top.to_string());
    let history = was.map(|was| {
        let hash = Sha256(was.content_hash());
        format!("[[earlier]]\nversion = {}\ncontent_hash = \"{hash}\"\nsame = [\"terrain.dune.1\"]\n", was.manifest().version)
    });
    let mut files: Vec<(&str, &[u8])> =
        vec![("pack.toml", manifest.as_bytes()), ("palettes/symbols.toml", palette.as_bytes()), ("symbols/terrain.dune.1.toml", dune.as_bytes())];
    files.extend(history.iter().map(|h| ("history.toml", h.as_bytes())));
    fmpack::write(&files, &PackLimits::default()).unwrap()
}

fn shelf(fs: &MemFs) -> PackShelf {
    PackShelf::new(OwnedDir::new(Box::new(fs.dir("packs"))))
}

fn ours() -> Vec<Arc<Pack>> {
    host_packs().unwrap().to_vec()
}

fn listed(shelf: &mut PackShelf) -> Listed {
    shelf.list(&mut || true).unwrap()
}

fn add(shelf: &mut PackShelf, bytes: &[u8], stands_in: bool) -> Result<(), String> {
    shelf.add(bytes, stands_in, &ours(), &mut || true).map(|_| ()).map_err(|e| fantasymapcraft_base::Explain::message(&e).english())
}

/// What is there, in words: each pack's id and version, whether it is shown and stands in, and what its file is.
fn told(listed: &Listed) -> Vec<String> {
    let word = |p: &Added| match &p.found {
        Found::Here(_) => "here",
        Found::Gone => "gone",
        Found::Changed => "changed",
        Found::Refused(_) => "refused",
        Found::NoRoom => "no room",
    };
    listed.packs.iter().map(|p| format!("{} {} shown={} stands_in={} {}", p.key.id, p.key.version, p.shown, p.stands_in, word(p))).collect()
}

fn names(fs: &MemFs) -> Vec<Name> {
    let mut names: Vec<Name> = fs.dir("packs").list().unwrap().into_iter().map(|e| e.name).filter(|n| n.as_str().ends_with(".fmpack")).collect();
    names.sort_unstable_by(|a, b| a.as_str().cmp(b.as_str()));
    names
}

fn read(fs: &MemFs, name: &Name) -> Vec<u8> {
    let mut source = fs.dir("packs").open_read(name).unwrap();
    let (mut all, mut chunk) = (Vec::new(), [0; 4096]);
    loop {
        match source.read(&mut chunk).unwrap() {
            0 => return all,
            n => all.extend_from_slice(&chunk[..n]),
        }
    }
}

#[test]
fn an_added_pack_is_its_very_file_and_stays_until_it_is_removed() {
    let fs = MemFs::new();
    let (bytes, pack) = file("anna.desert", 1, 2048, None);
    add(&mut shelf(&fs), &bytes, false).unwrap();
    assert_eq!(read(&fs, &names(&fs)[0]), bytes);
    // Another program later finds it, after ours.
    let mut later = shelf(&fs);
    let all = listed(&mut later);
    assert_eq!(told(&all), ["anna.desert 1 shown=true stands_in=false here"]);
    let loaded = all.loaded(ours());
    assert_eq!((loaded.len(), loaded.last().unwrap().key()), (ours().len() + 1, pack.key()));
    assert_eq!(all.not_shown(), NotOffered::default());
    // Added again it is the same one, and may be given another word.
    add(&mut later, &bytes, true).unwrap();
    assert_eq!(told(&listed(&mut later)), ["anna.desert 1 shown=true stands_in=true here"]);
    assert!(listed(&mut later).packs[0].pack().unwrap().may_speak_for(7));

    later.remove(&pack.key()).unwrap();
    assert!(names(&fs).is_empty() && told(&listed(&mut shelf(&fs))).is_empty());
    later.remove(&pack.key()).unwrap();
}

/// Showing a pack or not, and letting it stand in, are the person's words beside it: the file stays, and only what is offered changes.
#[test]
fn what_is_shown_is_said_beside_the_packs_ours_too() {
    let fs = MemFs::new();
    let (one, two) = (file("anna.desert", 1, 2048, None), file("anna.desert", 2, 1024, None));
    let mut s = shelf(&fs);
    add(&mut s, &one.0, false).unwrap();
    add(&mut s, &two.0, true).unwrap();
    s.set(&one.1.key(), Some(false), None).unwrap();
    assert_eq!(told(&listed(&mut shelf(&fs))), ["anna.desert 1 shown=false stands_in=false here", "anna.desert 2 shown=true stands_in=true here"]);
    let theirs = |s: &mut PackShelf| listed(s).not_shown().theirs.into_iter().collect::<Vec<_>>();
    assert_eq!(theirs(&mut s), [one.1.key()], "that very one, and not the other version");
    s.set(&two.1.key(), Some(false), None).unwrap();
    assert_eq!(theirs(&mut s), [one.1.key(), two.1.key()]);
    assert_eq!(listed(&mut s).loaded(ours()).len(), ours().len() + 2, "what is not shown is loaded all the same, for the maps that use it");
    assert_eq!(read(&fs, &names(&fs)[0]), one.0);

    // Ours too, but each kind of map keeps a look to begin with.
    let id = |s: &str| PackId::new(s).unwrap();
    s.show_ours(&id("world-pencil"), false, &ours()).unwrap();
    assert!(listed(&mut shelf(&fs)).not_shown().ours.contains(&id("world-pencil")));
    s.show_ours(&id("world-pencil"), true, &ours()).unwrap();
    assert!(!listed(&mut s).not_shown().ours.contains(&id("world-pencil")));
    let hidden = |s: &mut PackShelf| ours().iter().filter(|p| s.show_ours(&p.manifest().id, false, &ours()).is_ok()).count();
    assert!(hidden(&mut s) < ours().len());
    let off = listed(&mut s).not_shown();
    for mode in [Mode::World, Mode::City, Mode::Battle] {
        assert!(ours().iter().any(|p| off.offers(p) && p.looks().any(|l| l.mode == mode)), "{mode:?}");
    }
}

/// Before a pack is added a person is told what there is of it here, by its own account; and what calls itself one of ours is not taken.
#[test]
fn a_pack_is_looked_at_before_it_is_added_and_none_passes_for_ours() {
    let fs = MemFs::new();
    let mut s = shelf(&fs);
    let one = file("anna.desert", 1, 2048, None);
    let two = file("anna.desert", 2, 2048, Some(&one.1));
    let copy = file("anna.desert", 1, 1024, None);
    add(&mut s, &one.0, false).unwrap();
    let seen = s.consider(&two.0, &ours(), &mut || true).unwrap();
    assert!(!seen.here);
    assert_eq!(seen.others.iter().map(|o| (o.version, o.same, o.drawings)).collect::<Vec<_>>(), [(1, 1, 1)]);
    assert_eq!(names(&fs).len(), 1, "looking adds nothing");
    assert!(s.consider(&one.0, &ours(), &mut || true).unwrap().here);
    // Two that call themselves the same are two packs.
    assert_eq!(s.consider(&copy.0, &ours(), &mut || true).unwrap().others.iter().map(|o| (o.version, o.same)).collect::<Vec<_>>(), [(1, 0)]);
    add(&mut s, &copy.0, false).unwrap();
    assert_eq!(told(&listed(&mut s)).len(), 2);

    let palette = "id = \"p\"\nname = \"P\"\nmode = \"world\"\nroles = { ink = \"#000000\" }\nprint = { ink = { grey = 0 } }\n";
    let manifest = "format = 2\nid = \"world-parchment\"\nversion = 99\nname = \"Parchment\"\nlicence = \"CC0-1.0\"\nmodes = [\"world\"]\n";
    let (false_one, _) = fmpack::write(&[("pack.toml", manifest.as_bytes()), ("palettes/p.toml", palette.as_bytes())], &PackLimits::default()).unwrap();
    let refused = add(&mut s, &false_one, true).unwrap_err();
    assert!(refused.contains("world-parchment") && refused.contains("not used"), "{refused}");
    assert!(add(&mut s, b"PK nothing", true).unwrap_err().contains("not a FantasyMapCraft package"));
    assert_eq!(names(&fs).len(), 2);
}

/// Two windows: each sees what the other did, and neither writes over it.
#[test]
fn two_windows_share_the_packs() {
    let fs = MemFs::new();
    let (mut a, mut b) = (shelf(&fs), shelf(&fs));
    let (one, two) = (file("anna.desert", 1, 2048, None), file("bo.reef", 1, 2048, None));
    assert!(told(&listed(&mut b)).is_empty());
    add(&mut a, &one.0, true).unwrap();
    add(&mut b, &two.0, false).unwrap();
    b.set(&two.1.key(), Some(false), None).unwrap();
    let both = ["anna.desert 1 shown=true stands_in=true here", "bo.reef 1 shown=false stands_in=false here"];
    assert_eq!((told(&listed(&mut a)), told(&listed(&mut b))), (both.map(str::to_owned).to_vec(), both.map(str::to_owned).to_vec()));
    // The same pack in the same memory while its file is the same.
    let pack = |s: &mut PackShelf| listed(s).packs[0].pack().unwrap().clone();
    assert!(Arc::ptr_eq(&pack(&mut a), &pack(&mut a)));
    // While one is at it the other is told, and nothing is lost.
    let held = fs.dir("packs").try_lock(&Name::new("lock").unwrap()).unwrap();
    assert!(b.remove(&one.1.key()).is_err() && names(&fs).len() == 2);
    drop(held);
    b.remove(&one.1.key()).unwrap();
    assert_eq!(told(&listed(&mut a)), both[1..]);
}

/// A file that somebody changed, damaged or deleted gives no pack and is said to; the others go on. Adding the pack again mends it.
#[test]
fn a_file_that_somebody_touched_is_told_and_never_used_for_another() {
    let fs = MemFs::new();
    let mut s = shelf(&fs);
    let (one, two, other) = (file("anna.desert", 1, 2048, None), file("bo.reef", 1, 2048, None), file("anna.desert", 1, 1024, None));
    add(&mut s, &one.0, true).unwrap();
    add(&mut s, &two.0, false).unwrap();
    let mine = names(&fs)[0].clone();
    for (bytes, word) in [(&other.0[..], "changed"), (&two.0[..], "changed"), (&one.0[..one.0.len() - 9], "refused"), (b"", "refused")] {
        fs.plant("packs", &mine, bytes);
        let all = listed(&mut s);
        assert_eq!(told(&all), [format!("anna.desert 1 shown=true stands_in=true {word}"), "bo.reef 1 shown=true stands_in=false here".into()]);
        assert_eq!(all.loaded([]).iter().map(|p| p.key()).collect::<Vec<PackKey>>(), [two.1.key()]);
    }
    fs.dir("packs").remove(&mine).unwrap();
    assert_eq!(told(&listed(&mut s))[0], "anna.desert 1 shown=true stands_in=true gone");
    add(&mut s, &one.0, true).unwrap();
    assert_eq!(told(&listed(&mut s))[0], "anna.desert 1 shown=true stands_in=true here");

    // A file put there by hand is a pack nobody said anything of; one that is none is not listed as somebody's.
    fs.plant("packs", &Name::new("holiday.fmpack").unwrap(), b"not a pack");
    // A word nobody can read is as none was said, and the packs are there.
    fs.plant("packs", &Name::new("packs.json").unwrap(), b"{");
    let all = listed(&mut s);
    assert!(all.forgotten);
    assert_eq!(told(&all), ["anna.desert 1 shown=true stands_in=false here", "bo.reef 1 shown=true stands_in=false here"]);
    fs.plant("packs", &Name::new("packs.json").unwrap(), b"{\"format\":\"fantasymapcraft-packs\",\"version\":2,\"new\":1}");
    assert!(s.list(&mut || true).is_err() && s.set(&one.1.key(), Some(false), None).is_err(), "a later program's word is left alone");
}

/// Adding and removing cut short at any step, by a crash or a full disk: each pack is there whole or not at all, what was there before
/// stays, and the next time it goes through.
#[test]
fn a_change_cut_short_leaves_every_pack_whole_or_gone() {
    let (one, two) = (file("anna.desert", 1, 2048, None), file("bo.reef", 1, 2048, None));
    let start = || {
        let fs = MemFs::new();
        add(&mut shelf(&fs), &one.0, true).unwrap();
        fs
    };
    let steps = |act: &dyn Fn(&mut PackShelf)| {
        let fs = start();
        let before = fs.ops();
        act(&mut shelf(&fs));
        before..fs.ops()
    };
    let adding = |s: &mut PackShelf| {
        let _ = add(s, &two.0, true);
    };
    let removing = |s: &mut PackShelf| {
        let _ = s.remove(&one.1.key());
    };
    for (what, act) in [("add", &adding as &dyn Fn(&mut PackShelf)), ("remove", &removing)] {
        for at in steps(act) {
            for fault in [Fault::Crash, Fault::DiskFull, Fault::RenameFails, Fault::SyncFails] {
                let fs = start();
                fs.inject(at, fault.clone());
                act(&mut shelf(&fs));
                if fs.is_crashed() {
                    fs.reboot_with(Outcome::Seeded(at));
                }
                let all = listed(&mut shelf(&fs));
                let words = told(&all);
                assert!(words.iter().all(|w| w.ends_with(" here") || what == "remove" && w.ends_with(" gone")), "{what} at {at}, {fault:?}: {words:?}");
                assert!(!all.forgotten);
                if what == "add" {
                    assert!(words.contains(&"anna.desert 1 shown=true stands_in=true here".to_owned()), "{at}, {fault:?}: {words:?}");
                }
                act(&mut shelf(&fs));
                assert_eq!(told(&listed(&mut shelf(&fs))).len(), if what == "add" { 2 } else { 0 }, "{what} again after {at}, {fault:?}");
            }
        }
    }
}

/// A file laid into the folder by hand that calls itself one of ours is none of ours: it is told, gives no pack, and never stands in for ours. So it is
/// each time the folder is read, whether it was read before or not.
#[test]
fn a_file_laid_in_the_folder_never_passes_for_one_of_ours() {
    let palette = "id = \"p\"\nname = \"P\"\nmode = \"world\"\nroles = { ink = \"#000000\" }\nprint = { ink = { grey = 0 } }\n";
    let manifest = "format = 2\nid = \"world-parchment\"\nversion = 99\nname = \"Parchment\"\nlicence = \"CC0-1.0\"\nmodes = [\"world\"]\n";
    let (bytes, pack) = fmpack::write(&[("pack.toml", manifest.as_bytes()), ("palettes/p.toml", palette.as_bytes())], &PackLimits::default()).unwrap();
    let fs = MemFs::new();
    let short = Sha256(pack.content_hash()).to_string()[..12].to_owned();
    fs.plant("packs", &Name::new(&format!("world-parchment-99-{short}.fmpack")).unwrap(), &bytes);
    let mut s = shelf(&fs);
    for _ in 0..2 {
        let all = listed(&mut s);
        assert_eq!(told(&all), ["world-parchment 99 shown=true stands_in=false refused"]);
        assert_eq!(all.loaded(ours()).len(), ours().len());
    }
    let key = listed(&mut s).packs[0].key.clone();
    s.remove(&key).unwrap();
    assert!(names(&fs).is_empty(), "and it can be taken away");
}

/// Another window takes the pack away while this one finds it there: what was asked for is there afterwards all the same.
#[test]
fn adding_a_pack_that_another_window_just_removed_adds_it() {
    let fs = MemFs::new();
    let (bytes, pack) = file("anna.desert", 1, 2048, None);
    add(&mut shelf(&fs), &bytes, false).unwrap();
    // How often one reading of the file asks whether to go on: the next question is of the file in the folder, which has been read by then.
    let mut once = 0;
    fmpack::read(&bytes, &PackLimits::default(), &mut || {
        once += 1;
        true
    })
    .unwrap();
    let (mut asked, mut other) = (0, shelf(&fs));
    let new = shelf(&fs)
        .add(&bytes, true, &ours(), &mut || {
            asked += 1;
            if asked == once + 1 {
                other.remove(&pack.key()).unwrap();
            }
            true
        })
        .unwrap();
    assert!(asked > once, "the other came in between");
    assert_eq!(told(&listed(&mut shelf(&fs))), ["anna.desert 1 shown=true stands_in=true here"]);
    assert_eq!(read(&fs, &names(&fs)[0]), bytes);
    assert!(!new.here, "and it is told as added, not as found");
}
