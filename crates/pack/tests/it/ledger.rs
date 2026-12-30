//! The pack's ledger (`ledger.toml`, R4 plan §3.3): complete and consistent with the files, or
//! the pack is refused with the error that names what is wrong.

use fantasymapcraft_pack::{
    AssetKind, CalendarDate, DerivedInput, GeneratorRef, ItemId, Ledger, LedgerEntry, PackError, PackLimits, Receipt, RenderRecord, Sha256, TransformRef,
    read_ledger,
};

use crate::{LEDGER, PALETTE, basic, files, ledgered, load, with};

fn ledger() -> Ledger {
    read_ledger(LEDGER, &PackLimits::default()).unwrap()
}

fn text(ledger: &Ledger) -> Vec<u8> {
    toml::to_string(ledger).unwrap().into_bytes()
}

/// The basic pack's files with `ledger` as its ledger.
fn load_with(ledger: &Ledger) -> Result<fantasymapcraft_pack::Pack, PackError> {
    let bytes = text(ledger);
    load(&with(&ledgered(), "ledger.toml", &bytes))
}

/// `result` is a refusal of the ledger file whose reason is `want` (a check that runs as the
/// ledger is read reaches the caller as the file's parse error, with its message).
fn refused_as(result: Result<fantasymapcraft_pack::Pack, PackError>, want: &PackError) {
    match result {
        Err(PackError::Parse { entry, detail }) => {
            assert_eq!(entry, "ledger.toml");
            assert!(detail.contains(&want.to_string()), "{detail:?} does not say {want}");
        }
        other => panic!("expected the ledger refused with {want}, got {other:?}"),
    }
}

fn entry_mut<'a>(ledger: &'a mut Ledger, path: &str) -> &'a mut LedgerEntry {
    ledger.entries.iter_mut().find(|e| e.path == path).unwrap()
}

fn receipt() -> Option<Receipt> {
    Some(Receipt { id: 99.try_into().unwrap(), on: CalendarDate::parse("2026-12-02").unwrap() })
}

/// An entry of `kind` for `path`, with exactly the fields its kind requires.
fn entry_of(kind: AssetKind, path: &str) -> LedgerEntry {
    let mut e = ledger().entries.into_iter().find(|e| e.path == path).unwrap();
    e.kind = kind;
    e.receipt = None;
    e.method = None;
    match kind {
        AssetKind::Generated => {
            e.receipt = receipt();
            e.generator = Some(GeneratorRef { id: ItemId::new("hill.ink").unwrap(), version: 3.try_into().unwrap(), seed: 812_734 });
            e.params_sha256 = Some(Sha256::of(b"snapshot"));
        }
        AssetKind::Authored => {
            e.receipt = receipt();
            e.method = Some("hand-set".into());
        }
        AssetKind::Derived => {
            e.receipt = receipt();
            e.transform = Some(TransformRef { id: ItemId::new("print.from-colour").unwrap(), version: 1.try_into().unwrap() });
            e.inputs = Some(vec![DerivedInput { path: Some("palettes/parchment.toml".into()), pack: None, pipeline: None, sha256: Sha256::of(PALETTE) }]);
        }
        AssetKind::Preview => {
            e.render = Some(RenderRecord {
                algorithm: ItemId::new("cpu-reference").unwrap(),
                size: [512, 384],
                specimen_sha256: Sha256::of(b"specimen"),
                look: ItemId::new("parchment").unwrap(),
                inputs_sha256: Sha256::of(b"inputs"),
            });
        }
    }
    e
}

/// A complete ledger loads, with an entry for every file but itself whose hash is the file's; a
/// pack without one loads too, and is reported only to a caller that requires the record.
#[test]
fn a_complete_ledger_loads() {
    let pack = load(&ledgered()).unwrap();
    let ledger = pack.require_ledger().unwrap();
    let listed: Vec<&str> = ledger.entries.iter().map(|e| e.path.as_str()).collect();
    let mut on_disk: Vec<&str> = files().iter().map(|(p, _)| *p).collect();
    on_disk.sort_unstable();
    assert_eq!(listed, on_disk);
    for (path, bytes) in files() {
        assert_eq!(ledger.entry(path).unwrap().sha256, Sha256::of(bytes), "{path}");
    }

    let unrecorded = basic();
    assert!(unrecorded.ledger().is_none());
    assert_eq!(unrecorded.require_ledger().unwrap_err(), PackError::NoLedger);
}

/// Every file has exactly one entry, and every entry a file.
#[test]
fn a_missing_or_extra_entry_is_refused() {
    let mut missing = ledger();
    missing.entries.retain(|e| e.path != "symbols/hill.toml");
    assert_eq!(load_with(&missing).unwrap_err(), PackError::LedgerMissingEntry { entry: "symbols/hill.toml".into() });

    let mut extra = ledger();
    let mut ghost = extra.entries.last().unwrap().clone();
    ghost.path = "themes/wanting.toml".into();
    extra.entries.push(ghost);
    assert_eq!(load_with(&extra).unwrap_err(), PackError::LedgerExtraEntry { entry: "themes/wanting.toml".into() });

    // A file taken out of the pack leaves its entry behind.
    let without_symbol: Vec<_> = ledgered().into_iter().filter(|(p, _)| *p != "symbols/hill.toml").collect();
    assert_eq!(load(&without_symbol).unwrap_err(), PackError::LedgerExtraEntry { entry: "symbols/hill.toml".into() });
}

#[test]
fn an_unsorted_or_duplicate_path_is_refused() {
    let mut unsorted = ledger();
    unsorted.entries.swap(0, 1);
    let second = unsorted.entries[1].path.clone();
    refused_as(load_with(&unsorted), &PackError::LedgerOrder { entry: second });

    let mut twice = ledger();
    let copy = twice.entries[2].clone();
    twice.entries.insert(2, copy.clone());
    refused_as(load_with(&twice), &PackError::LedgerDuplicate { entry: copy.path });
}

#[test]
fn the_ledger_may_not_list_itself() {
    let mut itself = ledger();
    let mut entry = itself.entries[0].clone();
    entry.path = "ledger.toml".into();
    let at = itself.entries.partition_point(|e| e.path.as_str() < "ledger.toml");
    itself.entries.insert(at, entry);
    refused_as(load_with(&itself), &PackError::LedgerListsItself);
}

/// The hash binds the bytes: a changed file, or a changed record, no longer matches.
#[test]
fn a_wrong_sha256_is_refused() {
    let changed = [PALETTE, b"\n# changed\n"].concat();
    assert_eq!(load(&with(&ledgered(), "palettes/parchment.toml", &changed)).unwrap_err(), PackError::LedgerHash { entry: "palettes/parchment.toml".into() });

    let mut wrong = ledger();
    entry_mut(&mut wrong, "pack.toml").sha256 = Sha256::of(b"something else");
    assert_eq!(load_with(&wrong).unwrap_err(), PackError::LedgerHash { entry: "pack.toml".into() });
}

/// A change made to one entry.
type Change = fn(&mut LedgerEntry);

/// Each kind loads with exactly its fields; without one it requires, or with one of another
/// kind's, it is refused naming the kind and the field.
#[test]
fn each_kind_has_exactly_its_fields() {
    let path = "palettes/parchment-print.toml";
    for kind in [AssetKind::Generated, AssetKind::Authored, AssetKind::Derived] {
        let mut ok = ledger();
        *entry_mut(&mut ok, path) = entry_of(kind, path);
        assert!(load_with(&ok).is_ok(), "{kind:?}");
    }
    let lacks: [(AssetKind, &str, Change); 9] = [
        (AssetKind::Generated, "generator", |e| e.generator = None),
        (AssetKind::Generated, "params_sha256", |e| e.params_sha256 = None),
        (AssetKind::Generated, "receipt", |e| e.receipt = None),
        (AssetKind::Authored, "method", |e| e.method = None),
        (AssetKind::Authored, "receipt", |e| e.receipt = None),
        (AssetKind::Derived, "transform", |e| e.transform = None),
        (AssetKind::Derived, "inputs", |e| e.inputs = None),
        (AssetKind::Derived, "receipt", |e| e.receipt = None),
        (AssetKind::Preview, "render", |e| e.render = None),
    ];
    for (kind, field, drop) in lacks {
        let mut bad = ledger();
        let entry = entry_mut(&mut bad, path);
        *entry = entry_of(kind, path);
        drop(entry);
        let want = PackError::LedgerField { entry: path.into(), kind: kind.as_str(), field, required: true };
        refused_as(load_with(&bad), &want);
    }
    let extras: [(AssetKind, &str, Change); 3] = [
        (AssetKind::Authored, "generator", |e| e.generator = entry_of(AssetKind::Generated, "pack.toml").generator),
        (AssetKind::Generated, "method", |e| e.method = Some("by hand".into())),
        (AssetKind::Preview, "receipt", |e| e.receipt = receipt()),
    ];
    for (kind, field, add) in extras {
        let mut bad = ledger();
        let entry = entry_mut(&mut bad, path);
        *entry = entry_of(kind, path);
        add(entry);
        let want = PackError::LedgerField { entry: path.into(), kind: kind.as_str(), field, required: false };
        refused_as(load_with(&bad), &want);
    }
}

/// A derived entry's local input is another file of the pack, read at the hash it records.
#[test]
fn a_derived_input_must_be_a_file_of_the_pack_at_its_hash() {
    let path = "palettes/parchment-print.toml";
    let input = |e: &mut LedgerEntry| e.inputs.as_mut().unwrap()[0].clone();
    let mut stale = ledger();
    let entry = entry_mut(&mut stale, path);
    *entry = entry_of(AssetKind::Derived, path);
    let mut old = input(entry);
    old.sha256 = Sha256::of(b"an older palette");
    entry.inputs = Some(vec![old]);
    assert_eq!(load_with(&stale).unwrap_err(), PackError::LedgerInput { entry: path.into() });

    let mut absent = ledger();
    let entry = entry_mut(&mut absent, path);
    *entry = entry_of(AssetKind::Derived, path);
    let mut gone = input(entry);
    gone.path = Some("palettes/gone.toml".into());
    entry.inputs = Some(vec![gone]);
    assert_eq!(load_with(&absent).unwrap_err(), PackError::LedgerInput { entry: path.into() });
}

/// A pipeline input (a parameter snapshot, say) lies outside the pack: it loads without a file of
/// the pack, held only to its form, a plain repository path under `pipelines/`; and an input
/// names exactly one kind.
#[test]
fn a_pipeline_input_is_a_plain_path_under_pipelines() {
    let path = "palettes/parchment-print.toml";
    let with_input = |input: DerivedInput| {
        let mut l = ledger();
        let entry = entry_mut(&mut l, path);
        *entry = entry_of(AssetKind::Derived, path);
        entry.inputs = Some(vec![input]);
        l
    };
    let pipeline = |p: &str| DerivedInput { path: None, pack: None, pipeline: Some(p.into()), sha256: Sha256::of(b"a snapshot") };
    let snapshot = format!("pipelines/snapshots/{}.toml", Sha256::of(b"a snapshot"));
    let pack = load_with(&with_input(pipeline(&snapshot))).unwrap();
    let inputs = pack.require_ledger().unwrap().entry(path).unwrap().inputs.clone().unwrap();
    assert_eq!(inputs[0].pipeline.as_deref(), Some(snapshot.as_str()));

    for bad in [
        "packs/world/palettes/x.toml",
        "pipelines/",
        "pipelines",
        "/pipelines/x.toml",
        "pipelines//x.toml",
        "pipelines/./x.toml",
        "pipelines/../plan/x.toml",
        "pipelines/a\\b.toml",
        "pipelines/c:x.toml",
        "pipelines/x\n.toml",
        "pipelinesx/y.toml",
    ] {
        refused_as(load_with(&with_input(pipeline(bad))), &PackError::BadLedger { field: "inputs.pipeline" });
    }
    let long = format!("pipelines/{}.toml", "a".repeat(120));
    assert!(load_with(&with_input(pipeline(&long))).is_err());
    let mut two = pipeline(&snapshot);
    two.path = Some("palettes/parchment.toml".into());
    refused_as(load_with(&with_input(two)), &PackError::BadLedger { field: "inputs" });
}

/// An input of a kind this reader does not know is refused, naming its key, never read as
/// another kind: so a reader older than `pipeline` refuses one by name, and this one a later kind.
#[test]
fn an_input_of_an_unknown_kind_is_refused_by_name() {
    let text = String::from_utf8(text(&ledger())).unwrap();
    let derived = text.replacen(
        "[[entry]]\npath = \"palettes/parchment-print.toml\"",
        "[[entry]]\npath = \"palettes/parchment-print.toml\"\ntransform = { id = \"palette.print\", version = 1 }\ninputs = [{ repository = \"docs/x.toml\", sha256 = \"130548554417d0f4dc5dcd299059d00887c056e5ecb67e84391fb28f0d38b76f\" }]",
        1,
    );
    assert_ne!(derived, text);
    match load(&with(&ledgered(), "ledger.toml", derived.as_bytes())) {
        Err(PackError::Parse { entry, detail }) => {
            assert_eq!(entry, "ledger.toml");
            assert!(detail.contains("repository"), "{detail:?} does not name the unknown kind");
        }
        other => panic!("expected the ledger refused, got {other:?}"),
    }
}

/// Pack files are CC0-1.0 (D46); other licences of the repository's list, the font licences
/// among them, are refused (fonts are referenced, never pack files).
#[test]
fn only_the_pack_art_licence_is_recorded() {
    for licence in ["MIT", "OFL-1.1", "CC-BY-4.0", "MIT OR Apache-2.0", "cc0-1.0"] {
        let mut bad = ledger();
        entry_mut(&mut bad, "pack.toml").licence = licence.into();
        refused_as(load_with(&bad), &PackError::LedgerLicence { entry: "pack.toml".into() });
    }
}

/// Receipt dates are real calendar days in one spelling.
#[test]
fn dates_are_calendar_days() {
    assert!(CalendarDate::parse("2028-02-29").is_ok());
    for bad in ["2026-02-30", "2027-02-29", "2026-13-01", "2026-2-3", "20261202", "2026-12-02T10:00", "+002026-12-02", "2026-12-02 "] {
        assert_eq!(CalendarDate::parse(bad), Err(PackError::BadDate), "{bad:?}");
        let ledger = String::from_utf8(LEDGER.to_vec()).unwrap().replacen("on = \"2026-11-25\"", &format!("on = \"{bad}\""), 1);
        refused_as(load(&with(&ledgered(), "ledger.toml", ledger.as_bytes())), &PackError::BadDate);
    }
}
