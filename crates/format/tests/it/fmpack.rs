//! A pack as one file (docs/pack-format.md §1): one file for one content, told for what it is by its first bytes, and refused before it costs
//! much where it is none.

use craft_testkit::hostile::{HammerConfig, hammer};
use fantasymapcraft_doc::{Bookkeeping, MapKind};
use fantasymapcraft_format::fmpack::{HEAD_BYTES, MIMETYPE, needs_newer, read, says, write};
use fantasymapcraft_format::zip::{self, Entry};
use fantasymapcraft_format::{BundleLimits, FormatError};
use fantasymapcraft_pack::{Pack, PackError, PackLimits};

const PACK: &str = "format = 3\nid = \"anna.desert\"\nversion = 1\nname = \"Desert\"\nauthors = [\"Anna\"]\nlicence = \"CC0-1.0\"\nmade = \"hand\"\n\
                    modes = [\"world\"]\nsymbol_palettes = { world = \"symbols\" }\n";
const PALETTE: &str = "id = \"symbols\"\nname = \"Desert\"\nmode = \"world\"\nroles = { ground = \"#d8c49a\" }\nprint = { ground = { grey = 255 } }\n";
const DUNE: &str = "id = \"terrain.dune.1\"\nmode = \"world\"\nslot = \"terrain.dune\"\nweight = 1\nview = \"oblique\"\nsize = [4096, 2048]\nanchor = [2048, 2048]\n\
                    default_size = 1024\nfootprint = { outer = [[0, 1024], [0, 2048], [4096, 2048], [4096, 1024]] }\n\
                    [[parts]]\nrole = \"ground\"\nkind = \"fill\"\nfill = [{ outer = [[0, 2048], [4096, 2048], [2048, 0]] }]\n";
const FILES: [(&str, &[u8]); 3] =
    [("symbols/terrain.dune.1.toml", DUNE.as_bytes()), ("pack.toml", PACK.as_bytes()), ("palettes/symbols.toml", PALETTE.as_bytes())];

fn limits() -> PackLimits {
    PackLimits::default()
}

fn opened(bytes: &[u8]) -> Result<Pack, FormatError> {
    read(bytes, &limits(), &mut || true)
}

fn archive(entries: &[Entry<'_>]) -> Vec<u8> {
    zip::write(entries, &BundleLimits::default()).unwrap()
}

/// The entries of the pack file of [`FILES`], as this test would lay them out itself.
fn entries() -> Vec<Entry<'static>> {
    let [dune, manifest, palette] = FILES;
    vec![
        Entry::stored("mimetype", MIMETYPE.as_bytes()),
        Entry::stored(manifest.0, manifest.1),
        Entry::deflated(palette.0, palette.1),
        Entry::deflated(dune.0, dune.1),
    ]
}

#[test]
fn a_pack_has_one_file_whatever_order_it_is_given_in() {
    let (file, pack) = write(&FILES, &limits()).unwrap();
    let mut other = FILES;
    other.reverse();
    assert_eq!(write(&other, &limits()).unwrap().0, file);
    let back = opened(&file).unwrap();
    assert_eq!(back.key(), pack.key());
    // The hash is of what is in it, not of how it is packed.
    assert_eq!(opened(&archive(&entries())).unwrap().key(), pack.key());
    // What the reader would refuse is not written.
    assert!(write(&FILES[1..], &limits()).is_ok(), "a pack may have no drawings");
    assert!(matches!(write(&FILES[..1], &limits()), Err(FormatError::Pack(PackError::NoManifest))));
}

/// The first bytes say what the file is, in every format there will be, whatever comes after them.
#[test]
fn a_pack_for_a_later_program_is_told_by_its_first_bytes() {
    let (file, _) = write(&FILES, &limits()).unwrap();
    let start = |bytes: &[u8]| bytes[..bytes.len().min(usize::try_from(HEAD_BYTES).unwrap())].to_vec();
    assert!(says(&start(&file)).unwrap().is_ok_and(|head| head.id == "anna.desert" && head.version == 1));
    assert!(needs_newer(&file).is_none());

    let later = PACK.replace("format = 3", "format = 9\nneeds = \"7.0\"\nmusic = true");
    let first = [Entry::stored("mimetype", MIMETYPE.as_bytes()), Entry::stored("pack.toml", later.as_bytes())];
    let mut bytes = archive(&first);
    bytes.truncate(zip::stored_at(&bytes, zip::stored_at(&bytes, 0).unwrap().1).unwrap().1);
    bytes.extend_from_slice(b"laid out in a way nobody knows yet");
    for refused in [needs_newer(&bytes).unwrap(), opened(&bytes).unwrap_err()] {
        assert!(matches!(&refused, FormatError::Pack(PackError::Newer { name, needs: Some(needs) }) if name == "Desert" && needs == "7.0"), "{refused:?}");
    }
}

#[test]
fn what_is_no_pack_file_is_said_to_be_none() {
    let not = |entries: &[Entry<'_>]| matches!(opened(&archive(entries)), Err(FormatError::NotAPack { .. }));
    let with = |at: usize, entry: Entry<'static>| {
        let mut all = entries();
        all[at] = entry;
        all
    };
    let mut swapped = entries();
    swapped.swap(2, 3);
    assert!(not(&swapped), "out of order");
    let mut late = entries();
    late.swap(1, 2);
    assert!(not(&late), "pack.toml is not the second");
    assert!(not(&with(1, Entry::deflated("pack.toml", PACK.as_bytes()))), "pack.toml packed");
    assert!(not(&with(0, Entry::stored("mimetype", b"application/zip"))));
    assert!(not(&entries()[..1]) && not(&entries()[1..]));
    let mut bk = Bookkeeping::default();
    let map = fantasymapcraft_doc::Map::new(crate::meta(MapKind::World), &mut bk).unwrap();
    let map = crate::bundle_bytes(&map, &bk, 1);
    assert!(matches!(opened(&map), Err(FormatError::NotAPack { .. })) && says(&map).is_none(), "a map is no pack");
    assert!(matches!(opened(b""), Err(FormatError::NotAPack { .. })));
    // A file no pack has is refused by its name.
    let odd: Vec<Entry<'_>> = entries().into_iter().chain([Entry::stored("zebra.png", b"x")]).collect();
    assert!(opened(&archive(&odd)).unwrap_err().to_string().contains("zebra.png"));
}

/// Every size is looked at before anything is unpacked, and nobody waits for a pack that is no longer wanted.
#[test]
fn a_pack_file_is_held_to_its_limits_and_can_be_stopped_between_files() {
    let (file, _) = write(&FILES, &limits()).unwrap();
    let within = |limits: PackLimits| read(&file, &limits, &mut || true);
    let small = PackLimits { max_symbol_bytes: 64, max_toml_bytes: 64, max_ledger_bytes: 64, ..limits() };
    assert!(matches!(within(small), Err(FormatError::TooLarge { what: "entry", .. })));
    assert!(matches!(within(PackLimits { max_files: 2, ..limits() }), Err(FormatError::TooManyEntries { .. })));
    assert!(matches!(within(PackLimits { max_total_bytes: 256, ..limits() }), Err(FormatError::TooLarge { .. })));
    // What is claimed to be small and unpacks to more is damaged, and no more than claimed was ever held.
    let zeros = vec![0u8; 1 << 16];
    let bomb: Vec<Entry<'_>> = entries().into_iter().chain([Entry::deflated("themes/a.toml", &zeros)]).collect();
    let mut bomb = archive(&bomb);
    let (from, to) = ((1u32 << 16).to_le_bytes(), 4u32.to_le_bytes());
    let at: Vec<usize> = (0..bomb.len() - 4).filter(|&i| bomb[i..i + 4] == from).collect();
    assert_eq!(at.len(), 2, "in its header and in the directory");
    at.iter().for_each(|&i| bomb[i..i + 4].copy_from_slice(&to));
    assert!(matches!(opened(&bomb), Err(FormatError::Checksum { entry }) if entry == "themes/a.toml"));

    let mut asked = 0;
    let all = {
        read(&file, &limits(), &mut || {
            asked += 1;
            true
        })
        .unwrap();
        asked
    };
    assert!(all > FILES.len());
    for stop in 0..all {
        let mut left = stop;
        let mut go_on = || {
            left = left.saturating_sub(1);
            left > 0
        };
        assert!(matches!(read(&file, &limits(), &mut go_on), Err(FormatError::Pack(PackError::Stopped))), "{stop}");
    }
}

/// Each file has the limit of its kind, looked at with its path before anything is unpacked: these are damaged, and nobody gets to see that.
#[test]
fn a_file_past_its_own_limit_or_of_no_kind_is_refused_before_it_is_unpacked() {
    let long = format!("{PALETTE}{}", "#".repeat(100 << 10));
    let refused = |name: &'static str, text: &str, limits: &PackLimits| {
        let mut all: Vec<Entry<'_>> = entries().into_iter().filter(|e| e.name != name).chain([Entry::deflated(name, text.as_bytes())]).collect();
        all[2..].sort_by_key(|e| e.name);
        let mut bytes = archive(&all);
        // Its checksum, in its header and in the directory: whoever unpacks it finds it damaged.
        let crc = crc32fast::hash(text.as_bytes()).to_le_bytes();
        let at: Vec<usize> = (0..bytes.len() - 4).filter(|&i| bytes[i..i + 4] == crc).collect();
        assert_eq!(at.len(), 2);
        at.iter().for_each(|&i| bytes[i] ^= 1);
        read(&bytes, limits, &mut || true).unwrap_err()
    };
    let palette = refused("palettes/symbols.toml", &long, &limits());
    assert!(matches!(&palette, FormatError::Pack(PackError::FileTooLarge { entry, .. }) if entry == "palettes/symbols.toml"), "{palette:?}");
    let stray = refused("symbols/zebra.png", "x", &limits());
    assert!(matches!(&stray, FormatError::Pack(PackError::UnknownEntry { entry }) if entry == "symbols/zebra.png"), "{stray:?}");
    // A symbol as large as that is within its own, and so it is unpacked, and found damaged.
    let symbol = refused("symbols/terrain.dune.1.toml", &format!("{DUNE}{}", "#".repeat(100 << 10)), &limits());
    assert!(matches!(symbol, FormatError::Checksum { .. }), "{symbol:?}");
}

/// The whole pack that the specification prints (docs/pack-format.md §7.6) is one.
#[test]
fn the_pack_in_the_specification_is_read() {
    let text = include_str!("../../../../docs/pack-format.md").replace("\r\n", "\n");
    let (_, example) = text.split_once("The pack made of it has four entries").unwrap();
    let (example, _) = example.split_once("\n## ").unwrap();
    let printed: Vec<(&str, &[u8])> = example
        .split("```toml\n")
        .collect::<Vec<_>>()
        .windows(2)
        .map(|w| {
            // The file's name is the last one named before its text.
            let path = w[0].split('`').rfind(|word| word.ends_with(".toml")).unwrap();
            (path, w[1].split_once("```").unwrap().0.as_bytes())
        })
        .collect();
    let (file, pack) = write(&printed, &limits()).unwrap();
    assert_eq!((printed.len(), pack.symbols().count()), (3, 1));
    assert_eq!(opened(&file).unwrap().key(), pack.key());
}

/// Whatever the bytes, the file is refused or the pack in it is whole, and writes to a file with the same content.
#[test]
fn a_hostile_pack_file_is_refused_or_whole() {
    let (file, pack) = write(&FILES, &limits()).unwrap();
    let key = pack.key();
    hammer(&HammerConfig::new("pack file", 4000), &file, move |bytes| {
        let Ok(pack) = opened(bytes) else { return };
        assert_eq!(pack.key(), key, "every byte of a pack is under a checksum");
        let _ = says(bytes);
    });
    // With the checksums right and the files themselves hostile.
    for (path, seed) in FILES {
        hammer(&HammerConfig::new(&format!("pack file with a hostile {path}"), 1000), seed, move |bytes| {
            let mut all = entries();
            let entry = all.iter_mut().find(|e| e.name == path).unwrap();
            entry.data = bytes.to_vec().into();
            let Ok(pack) = opened(&archive(&all)) else { return };
            let files: Vec<(&str, &[u8])> = FILES.iter().map(|&(p, b)| if p == path { (p, bytes) } else { (p, b) }).collect();
            let (again, _) = write(&files, &limits()).unwrap();
            assert_eq!(opened(&again).unwrap().key(), pack.key());
        });
    }
}
