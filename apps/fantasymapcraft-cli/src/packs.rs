//! `pack`: the packs a person added, from the command line. They are the person's own, as the editor has them ([`PackShelf`]): an agent's
//! server (`mcp`) never comes here.

use std::sync::Arc;

use fantasymapcraft_base::Explain;
use fantasymapcraft_engine::NotOffered;
use fantasymapcraft_format::fmpack;
use fantasymapcraft_pack::{Mode, Pack, PackId};
use fantasymapcraft_platform::authority::AppPrivate;
use fantasymapcraft_tools::shelf::{Added, Found, Listed, PackShelf};
use serde_json::{Value, json};

use crate::args::{Args, Usage};
use crate::{Fail, Report, host_packs, io_fail, read_file, refused, tool_fail};

/// The packs a session loads, and which of them it does not offer: the program's own, and those the person added. Where the added ones
/// cannot be listed the program goes on without them, and says so.
pub(crate) fn loaded() -> Result<(Vec<Arc<Pack>>, NotOffered), Fail> {
    let ours = host_packs()?;
    let listed = match shelf().and_then(|mut s| s.list(&mut || true).map_err(|e| tool_fail(None, None, &e))) {
        Ok(listed) => listed,
        Err(Fail::Refused(why)) => {
            eprintln!("note: {}", why.body["error"].as_str().unwrap_or("The added symbol packages cannot be read."));
            Listed::default()
        }
        Err(e) => return Err(e),
    };
    Ok((listed.loaded(ours), listed.not_shown()))
}

fn shelf() -> Result<PackShelf, Fail> {
    let app = AppPrivate::default_location().map_err(|e| io_fail(Some("pack"), &e))?;
    Ok(PackShelf::new(app.packs().map_err(|e| io_fail(Some("pack"), &e))?))
}

/// `pack add FILE [--same-pack]`, `pack list`, `pack show FILE|ID`, `pack remove ID`, `pack on ID` and `pack off ID`; `--version N` says which where several of an id are here.
pub(crate) fn run(args: &Args) -> Result<Report, Fail> {
    let action = args.positional(0).ok_or_else(|| Usage("pack needs one of make, add, list, show, remove, on and off".into()))?;
    let flags: &[&str] = match action {
        "make" => &["out", "json"],
        "add" => &["same-pack", "same-version", "json"],
        "list" => &["json"],
        "show" | "remove" | "on" | "off" => &["version", "hash", "json"],
        _ => return Err(Usage(format!("pack has no `{action}`: use make, add, list, show, remove, on or off")).into()),
    };
    args.only_with(flags, if action == "list" { 1 } else { 2 })?;
    if action == "make" {
        return make(args);
    }
    let of = || args.positional(1).ok_or_else(|| Usage(format!("pack {action} needs {}", if action == "add" { "a package file" } else { "a package's id" })));
    let fail = |e| tool_fail(Some("pack"), None, &e);
    let ours: Vec<Arc<Pack>> = host_packs()?.to_vec();
    let mut shelf = shelf()?;
    let done = |result: Value, notices: Vec<String>| {
        let mut body = json!({ "tool": "pack", "status": "done", "result": result });
        if !notices.is_empty() {
            body["notices"] = json!(notices);
        }
        Ok(Report::ok(body))
    };
    match action {
        "list" => {
            let listed = shelf.list(&mut || true).map_err(fail)?;
            let own = ours.iter().map(|p| {
                let mut said = told(p);
                said["shown"] = json!(!listed.hidden.contains(&p.manifest().id));
                said
            });
            let mut notices = Vec::new();
            if listed.forgotten {
                notices.push("What was said of the added packages could not be read, so each is shown and stands in for no other version.".to_owned());
            }
            done(json!({ "added": listed.packs.iter().map(added).collect::<Vec<_>>(), "own": own.collect::<Vec<_>>() }), notices)
        }
        "add" => {
            let bytes = read_file(of()?, fmpack::MAX_FILE_BYTES)?;
            let stands_in = args.flag("same-pack");
            // A maker's own ZIP: a package has one way of being packed, and there is a command for it.
            let seen = shelf.consider(&bytes, &ours, &mut || true).map_err(|e| {
                let why = e.message().english().to_owned();
                if bytes.starts_with(b"PK") && why.contains("is not a FantasyMapCraft package") {
                    refused(Some("pack"), None, format!("{why} If you packed it yourself: `pack make FOLDER` makes a package of a folder."))
                } else {
                    fail(e)
                }
            })?;
            if !seen.here && !args.flag("same-version") && seen.others.iter().any(|o| o.version == seen.pack.manifest().version) {
                return Err(refused(
                    Some("pack"),
                    None,
                    format!(
                        "A package with id {} and version {} is here with different contents. Nothing was added. Use --same-version to keep both; pack list gives their content sums, and --hash chooses one.",
                        seen.pack.manifest().id,
                        seen.pack.manifest().version
                    ),
                ));
            }
            let new = shelf.add(&bytes, stands_in, &ours, &mut || true).map_err(fail)?;
            let mut notices = Vec::new();
            if new.here {
                notices.push("This very package was here already.".to_owned());
            }
            for other in &new.others {
                notices.push(match other.version == new.pack.manifest().version {
                    true => format!("Another package here calls itself {} {} too. Each is used only by the maps that were made with it.", new.pack.manifest().id, other.version),
                    false if stands_in => format!(
                        "It may stand in for version {} of itself: by its own account {} of those {} drawings are the same, and {} have one in their place.",
                        other.version, other.same, other.drawings, other.in_place
                    ),
                    false => format!(
                        "Version {} is here too. Maps made with one are not drawn with the other; with --same-pack this one may stand in where the other is not.",
                        other.version
                    ),
                });
            }
            let mut said = told(&new.pack);
            said["stands_in"] = json!(stands_in);
            done(said, notices)
        }
        "show" if of()?.ends_with(&format!(".{}", fmpack::EXTENSION)) => {
            let bytes = read_file(of()?, fmpack::MAX_FILE_BYTES)?;
            let seen = shelf.consider(&bytes, &ours, &mut || true).map_err(fail)?;
            let mut said = told(&seen.pack);
            said["here"] = json!(seen.here);
            done(said, Vec::new())
        }
        _ => {
            let id = PackId::new(of()?).map_err(|e| Usage(e.message().english()))?;
            let version = args.value("version").map(|v| v.parse::<u32>().map_err(|_| Usage("--version must be a whole number".into()))).transpose()?;
            if let Some(own) = ours.iter().find(|p| p.manifest().id == id) {
                return match action {
                    "show" => done(told(own), Vec::new()),
                    "on" | "off" => {
                        shelf.show_ours(&id, action == "on", &ours).map_err(fail)?;
                        done(json!({ "id": id.as_str(), "shown": action == "on" }), Vec::new())
                    }
                    _ => Err(refused(
                        Some("pack"),
                        None,
                        format!("{id} comes with the program and cannot be removed; `pack off {id}` leaves it out of the lists."),
                    )),
                };
            }
            let listed = shelf.list(&mut || true).map_err(fail)?;
            let sum = args.value("hash");
            if sum.is_some_and(|s| s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit())) {
                return Err(Usage("--hash needs the full content_hash from pack list".into()).into());
            }
            let one: Vec<&Added> = listed
                .packs
                .iter()
                .filter(|p| {
                    p.key.id == id && version.is_none_or(|v| p.key.version == v) && sum.is_none_or(|s| hex(&p.key.content_hash).eq_ignore_ascii_case(s))
                })
                .collect();
            let found = match one.as_slice() {
                [one] => *one,
                [] => return Err(refused(Some("pack"), None, format!("No package {id} was added. `pack list` names those there are."))),
                many => {
                    let versions = many.iter().map(|p| format!("version {} (sum {})", p.key.version, hex(&p.key.content_hash))).collect::<Vec<_>>().join(", ");
                    return Err(refused(Some("pack"), None, format!("Several packages {id} are here, {versions}: choose with --version or --hash SUM.")));
                }
            };
            match action {
                "show" => done(added(found), Vec::new()),
                "remove" => {
                    shelf.remove(&found.key).map_err(fail)?;
                    done(
                        json!({ "id": id.as_str(), "version": found.key.version }),
                        vec!["Maps that use it keep what they name, and show it again once the package is added again.".to_owned()],
                    )
                }
                _ => {
                    shelf.set(&found.key, Some(action == "on"), None).map_err(fail)?;
                    done(json!({ "id": id.as_str(), "version": found.key.version, "shown": action == "on" }), Vec::new())
                }
            }
        }
    }
}

/// What a pack is and says of itself. Its name, its makers and its note are the maker's words.
fn told(pack: &Pack) -> Value {
    let m = pack.manifest();
    let modes = |of: &dyn Fn(Mode) -> usize| Value::Object(m.modes.iter().map(|&mode| (mode.id().to_owned(), json!(of(mode)))).collect());
    let mut said = json!({
        "id": m.id.as_str(),
        "version": m.version,
        "content_hash": hex(&pack.content_hash()),
        "name": m.name,
        "licence": m.licence,
        "symbols": modes(&|mode| pack.symbols().filter(|s| s.mode() == mode).count()),
        "looks": pack.looks().map(|l| l.id.as_str()).collect::<Vec<_>>(),
        "papers": pack.papers().map(|p| p.id.as_str()).collect::<Vec<_>>(),
        "borders": pack.borders().map(|b| b.id.as_str()).collect::<Vec<_>>(),
    });
    if let Some(about) = pack.about() {
        said["authors"] = json!(about.authors);
        said["made"] = json!(about.made);
        said["note"] = json!(about.note);
    }
    said
}

fn hex(hash: &[u8; 32]) -> String {
    fantasymapcraft_pack::Sha256(*hash).to_string()
}

/// [`told`] of an added pack, with the person's word on it and what is with its file.
fn added(p: &Added) -> Value {
    let mut said =
        p.pack().map_or_else(|| json!({ "id": p.key.id.as_str(), "version": p.key.version, "content_hash": hex(&p.key.content_hash) }), |pack| told(pack));
    said["shown"] = json!(p.shown);
    said["stands_in"] = json!(p.stands_in);
    said["file"] = json!(p.file.as_str());
    let trouble = match &p.found {
        Found::Here(_) => None,
        Found::Gone => Some("its file is gone; add it again, or remove it".to_owned()),
        Found::Changed => Some("its file is not the one that was added; add it again, or remove it".to_owned()),
        Found::Refused(why) => Some(why.english()),
        Found::NoRoom => Some("it is not read in, for the added packages before it take all the memory they may".to_owned()),
    };
    if let Some(trouble) = trouble {
        said["trouble"] = json!(trouble);
    }
    said
}

/// What a system or a tool puts into a folder by itself (`.DS_Store`, `.git`, `Thumbs.db`): nobody means it to be in a package.
fn systems_own(name: &str) -> bool {
    name.starts_with('.') || ["Thumbs.db", "desktop.ini"].iter().any(|n| name.eq_ignore_ascii_case(n))
}

/// Makes the same bounded archive that adding reads, from regular files only.
fn make(args: &Args) -> Result<Report, Fail> {
    use fantasymapcraft_base::io::{EntryKind, Found, RefusalKind};
    use fantasymapcraft_pack::PackLimits;
    let folder = args.positional(1).ok_or_else(|| Usage("pack make needs a folder".into()))?;
    let root = std::path::Path::new(folder);
    let limits = PackLimits::default();
    let fail = |why: String| refused(Some("pack"), None, why);
    let mut pending = vec![String::new()];
    let mut files = Vec::new();
    let mut total = 0u64;
    while let Some(prefix) = pending.pop() {
        let at = root.join(&prefix);
        let probe = at.join("pack.toml").display().to_string();
        let target = crate::user().replace_target(&crate::request(&probe)?).map_err(|e| io_fail(Some("pack"), &e))?;
        let entries = target.dir.list().map_err(|e| io_fail(Some("pack"), &e))?;
        // A drawing must not be missing from the package unsaid.
        if let Some(name) = target.dir.unlisted().map_err(|e| io_fail(Some("pack"), &e))?.iter().find(|n| !systems_own(n)) {
            return Err(fail(format!("{prefix}{name}: not every computer can have a file of this name. Give it another.")));
        }
        for entry in entries {
            if systems_own(entry.name.as_str()) {
                continue;
            }
            let path = format!("{prefix}{}", entry.name.as_str());
            if entry.kind == EntryKind::Dir && prefix.is_empty() {
                pending.push(format!("{path}/"));
                continue;
            }
            if entry.kind != EntryKind::File {
                return Err(fail(format!("{path}: use a regular file, not a link or another folder.")));
            }
            let max = limits.of_file(&path).ok_or_else(|| fail(format!("{path}: this is not a file a package may contain.")))?;
            if files.len() as u64 >= limits.max_files {
                return Err(fail("The package has too many files.".into()));
            }
            let bytes = read_file(&root.join(&path).display().to_string(), max)?;
            total = total.saturating_add(bytes.len() as u64);
            if bytes.len() as u64 > max || total > limits.max_total_bytes {
                return Err(fail(format!("{path}: the package's file size limit is exceeded.")));
            }
            files.push((path, bytes));
        }
    }
    let given = files.iter().map(|(path, bytes)| (path.as_str(), bytes.as_slice())).collect::<Vec<_>>();
    let (bytes, pack) = fmpack::write(&given, &limits).map_err(|e| fail(e.message().english()))?;
    shelf()?.consider(&bytes, &host_packs()?, &mut || true).map_err(|e| tool_fail(Some("pack"), None, &e))?;
    let default = root.with_extension(fmpack::EXTENSION).display().to_string();
    let out = args.value("out").unwrap_or(&default);
    let target = crate::user().replace_target(&crate::request(out)?).map_err(|e| io_fail(Some("pack"), &e))?;
    let access = target.write_durable_over(Found::Nothing, &bytes).map_err(|e| match e.kind() {
        RefusalKind::AlreadyExists => fail(format!("{out} is there already, and stays as it is: give another name with --out.")),
        _ => io_fail(Some("pack"), &e),
    })?;
    let mut notices = vec![format!("The package is in {out}.")];
    notices.extend(access.told().iter().map(|m| m.english()));
    Ok(Report::ok(json!({"tool":"pack", "status":"done", "out":out, "result":told(&pack), "notices":notices})))
}
