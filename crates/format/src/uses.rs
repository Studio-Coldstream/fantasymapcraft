//! What a map file uses that is newer than version 1's first release, and which programs open it (`docs/map-format.md` §5).
//!
//! `meta.json` lists each such feature the map uses, with a name a person understands and the program that brought it. A
//! program that does not know one of them does not open the file, and says which program does ([`FormatError::Newer`]). A map
//! that uses none has no list, and every program that reads version 1 opens it.

use fantasymapcraft_doc::object::FILL_BY_OUTLINE;
use fantasymapcraft_doc::unwritable;
use fantasymapcraft_doc::{LoadedMap, Map, Payload};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::FormatError;
use crate::bundle::{DRAFT, VERSION};

/// The most features one file lists.
pub const MAX_USES: usize = 64;
/// The longest id of a feature, in bytes, and its longest name, in characters.
pub const MAX_USE_NAME: usize = 64;
/// The longest program version of a feature, in bytes.
pub const MAX_SINCE: usize = 16;
/// The most features a refusal names; more are said as "…".
const SAID: usize = 4;

/// A feature of the format that came after version 1's first release: a field, a kind, a core layer or an archive entry.
/// Not a pack's format: a map holds no more of a pack than what names it. Once released its id is never given to another.
#[derive(Clone, Copy, Debug)]
pub struct Feature {
    /// `a-z`, `0-9`, `.` and `-`.
    pub id: &'static str,
    /// What it puts on the map, in words that say it to whoever opens the map without it, in English: "Upright maps", "Rocks with tops". Empty
    /// where there is nothing to see: then only the version is told.
    pub name: &'static str,
    /// The first program that reads it: "1.3".
    pub since: &'static str,
    /// Whether a map uses it, so that a program without it cannot show or keep it whole. A file is read by it too ([`agree`]), so what counts
    /// as using a feature stays as it was once maps were saved with it.
    pub used: fn(&Map) -> bool,
}

/// The feature that every map uses since what nothing used was taken out of the draft (`former`).
const SHORT_SETTINGS: &str = "short-settings";

/// The features a build that knows `known` reads in a file, `unstable` if it is a draft's.
pub(crate) fn read_by(known: &[Feature], unstable: bool) -> Vec<Feature> {
    let drafts = DRAFTS.iter().filter(|d| unstable && !known.iter().any(|f| f.id == d.id));
    known.iter().chain(drafts).copied().collect()
}

/// The features this build writes and reads, by id. While version 1 is a draft they are those of [`DRAFTS`]; its first release has none, so
/// the list is empty from the moment it is final, and what comes after goes here.
pub const FEATURES: &[Feature] = if DRAFT { DRAFTS } else { &[] };

/// What the drafts of version 1 brought once builds that lack it were given out, which refuse such a map by it. Read in a draft's file for
/// as long as those are read.
pub const DRAFTS: &[Feature] = &[
    Feature {
        id: "drawing-references",
        name: "Floors, walls and grounds made by others",
        since: "0.1.5",
        used: |map| {
            map.settings().ground_drawn_as.is_some()
                || map.objects().iter().any(|o| match o.payload() {
                    Payload::Surface(s) => s.drawn_as.is_some(),
                    Payload::WallPlan(p) => p.drawing_refs().next().is_some(),
                    _ => false,
                })
        },
    },
    Feature {
        id: "fills-by-outline",
        name: "Trees and mountains set close to roads and water",
        since: "0.1.2",
        used: |map| map.objects().iter().any(|o| matches!(o.payload(), Payload::FillArea(f) if f.recipe_version == FILL_BY_OUTLINE)),
    },
    Feature {
        id: "opening-sides",
        name: "Doors and windows turned to a side",
        since: "0.2.0",
        used: |map| map.objects().iter().any(|o| matches!(o.payload(), Payload::WallPlan(p) if p.openings.iter().any(|o| o.faces.is_some()))),
    },
    Feature { id: "pack-names", name: "A package made by others", since: "0.1.4", used: |map| map.packs().iter().any(|p| p.name.is_some()) },
    Feature {
        id: "raised-rocks",
        name: "Rocks with tops",
        since: "0.1.3",
        // The mark alone, rock or not: programs before refuse a map with a field they do not know, and what is painted next is drawn by it.
        used: |map| map.settings().raised_rocks,
    },
    Feature {
        id: SHORT_SETTINGS,
        // Nothing to see. It has a name all the same, for the programs it is for show the id where there is none.
        name: "An updated file format",
        since: "0.1.3",
        // Every map this build writes: the builds before ask for a field that is gone, and would call the map damaged.
        used: |_| true,
    },
    Feature {
        id: "title-border",
        name: "A title border made by others",
        since: "0.1.5",
        used: |map| map.objects().iter().any(|o| matches!(o.payload(), Payload::Decoration(fantasymapcraft_doc::Decoration::Title(t)) if t.drawn_as.is_some())),
    },
    Feature {
        id: "water-through-rock",
        name: "Water through cliffs",
        since: "0.1.1",
        used: |map| map.objects().iter().any(|o| matches!(o.payload(), Payload::Surface(s) if s.water_through)),
    },
];

/// What `map` uses that earlier programs do not know, as it stands in a sentence ("water through cliffs"), and the first program that opens such a
/// map; `None` when nothing. What every map lists is not of this one, and nobody put it there: it is not told.
pub fn needed(map: &Map) -> Option<(String, Option<String>)> {
    let listed: Vec<Listed> =
        used(map, FEATURES).into_iter().filter(|u| u.id != SHORT_SETTINGS).map(|u| Listed { id: u.id, name: u.name, since: u.since }).collect();
    let needs = unknown(&listed, &[])?;
    crate::error::listed(&needs).map(|names| (names, needs.since))
}

/// A feature as a file lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Use {
    /// Its name for programs, which never changes.
    #[schemars(regex(pattern = "^[a-z0-9.-]{1,64}$"))]
    pub id: String,
    /// What it puts on the map, in English; left out where there is nothing to see.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[schemars(length(min = 1, max = MAX_USE_NAME))]
    pub name: String,
    /// The first version of FantasyMapCraft that opens a map with it.
    #[schemars(regex(pattern = "^[0-9]+([.][0-9]+)*$"), length(max = MAX_SINCE))]
    pub since: String,
}

/// The features of `known` that `map` uses, as its file lists them.
pub(crate) fn used(map: &Map, known: &[Feature]) -> Vec<Use> {
    let mut uses: Vec<Use> =
        known.iter().filter(|f| (f.used)(map)).map(|f| Use { id: f.id.to_owned(), name: f.name.to_owned(), since: f.since.to_owned() }).collect();
    uses.sort_by(|a, b| a.id.cmp(&b.id));
    uses
}

/// `Ok` if `uses`, all of which is known, lists the features of `known` that `map` uses and no other. A program without one goes by the list
/// alone, so a map it cannot keep whole must not come without, nor one it can be refused. A draft's file from before [`SHORT_SETTINGS`] does not
/// list that, and is read as if it did.
pub(crate) fn agree(uses: &[Use], map: &LoadedMap, known: &[Feature], unstable: bool) -> Result<(), FormatError> {
    let fits = |f: &Feature| {
        let listed = uses.iter().any(|u| u.id == f.id);
        map.is(f.used) == listed || unstable && !listed && f.id == SHORT_SETTINGS
    };
    if known.iter().all(fits) { Ok(()) } else { Err(FormatError::Inconsistent { field: "uses" }) }
}

/// `Ok` if `uses` is a list a writer may write: sorted by id, each once, within the bounds.
pub(crate) fn check(uses: &[Use]) -> Result<(), FormatError> {
    let id = |s: &str| !s.is_empty() && s.len() <= MAX_USE_NAME && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-'));
    let name = |s: &str| !s.trim().is_empty() && s.chars().count() <= MAX_USE_NAME && !s.chars().any(unwritable);
    let sorted = uses.windows(2).all(|w| matches!(w, [a, b] if a.id < b.id));
    if uses.len() <= MAX_USES && sorted && uses.iter().all(|u| id(&u.id) && (u.name.is_empty() || name(&u.name)) && version(&u.since).is_some()) {
        Ok(())
    } else {
        Err(FormatError::Inconsistent { field: "uses" })
    }
}

/// The numbers of a program version, `1.3` or `1.3.2`.
fn version(since: &str) -> Option<Vec<u32>> {
    if since.len() > MAX_SINCE {
        return None;
    }
    since.split('.').map(|n| if n.bytes().all(|b| b.is_ascii_digit()) { n.parse().ok() } else { None }).collect()
}

/// What an older program can say of the features a file lists, whatever else a later program wrote beside them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Needs {
    /// What each is called, as far as a refusal names them; without those that are nothing to see.
    pub names: Vec<String>,
    /// Whether there are more.
    pub more: bool,
    /// The first program that knows them all, where the file says so rightly.
    pub since: Option<String>,
}

/// What stands at each place of the list, read by any program: a later one may say more of a feature.
#[derive(Deserialize)]
pub(crate) struct Listed {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    since: String,
}

impl Listed {
    /// The ids of `listed`.
    pub(crate) fn ids(listed: Vec<Listed>) -> Vec<String> {
        listed.into_iter().map(|l| l.id).collect()
    }
}

/// What of `listed` a build that knows `known` does not know; `None` when it knows them all.
pub(crate) fn unknown(listed: &[Listed], known: &[Feature]) -> Option<Needs> {
    let missing: Vec<&Listed> = listed.iter().filter(|l| !known.iter().any(|f| f.id == l.id)).collect();
    if missing.is_empty() {
        return None;
    }
    // The file's own text: shown, so without what cannot be written, and cut.
    let shown = |s: &str| s.trim().chars().filter(|c| !unwritable(*c)).take(MAX_USE_NAME).collect::<String>();
    let named: Vec<String> = missing.iter().map(|l| shown(&l.name)).filter(|name| !name.is_empty()).take(SAID + 1).collect();
    let versions: Option<Vec<(Vec<u32>, &str)>> = missing.iter().map(|l| version(&l.since).map(|v| (v, l.since.as_str()))).collect();
    let since = versions.and_then(|v| v.into_iter().max().map(|(_, since)| since.to_owned()));
    Some(Needs { more: named.len() > SAID, names: named.into_iter().take(SAID).collect(), since })
}

/// Which programs open a file, by what its `meta.json` says: its version, whether that was a draft, and the features it uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileFormat {
    pub(crate) version: u32,
    pub(crate) unstable: bool,
    /// Whether it has what only version 0 and the earlier drafts had, a second number or another type
    /// ([`FORMER_MIMETYPE`](crate::bundle::FORMER_MIMETYPE)): their programs do not open a file without it.
    pub(crate) early_draft: bool,
    /// Sorted.
    pub(crate) uses: Vec<String>,
    /// The version of this program that wrote it; `None` where its `app_version` tells none.
    pub(crate) by: Option<Release>,
}

/// A version of this program: its numbers, without zeros at the end, and whether it is one on the way to them (`0.1.2-dev`), which is older.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Release {
    numbers: Vec<u32>,
    before: bool,
}

impl Release {
    /// Of an `app_version`: `fantasymapcraft/0.1.2`, `fantasymapcraft-cli/0.1.2`, or the number alone. Nothing for another program's, whose
    /// numbers are not ours, and for what is no number.
    pub(crate) fn of(app_version: &str) -> Option<Release> {
        let number = match app_version.split_once('/') {
            Some(("fantasymapcraft" | "fantasymapcraft-cli", number)) => number,
            Some(_) => return None,
            None => app_version,
        };
        let (number, before) = number.split_once('-').map_or((number, false), |(number, _)| (number, true));
        Some(Release { numbers: numbers(number)?, before })
    }

    /// Whether it knows what came with version `since`.
    fn knows(&self, since: &str) -> bool {
        numbers(since).is_some_and(|since| if self.before { self.numbers > since } else { self.numbers >= since })
    }
}

/// The numbers of a version without zeros at the end: 0.1 is 0.1.0.
fn numbers(of: &str) -> Option<Vec<u32>> {
    let mut all = version(of)?;
    while all.last() == Some(&0) {
        all.pop();
    }
    Some(all)
}

impl FileFormat {
    /// That of the file this build writes of `map`.
    pub fn written(map: &Map) -> FileFormat {
        let uses = used(map, FEATURES).into_iter().map(|u| u.id).collect();
        FileFormat { version: VERSION, unstable: DRAFT, early_draft: false, uses, by: None }
    }

    /// Whether writing this over the file `old` raises that file's format, which nobody does without being told to (§5.4 of the
    /// specification): whether it is an older program's file, and older programs could not open it then. One last written by a program
    /// that knows what this uses is none, whatever it used itself.
    pub fn raises(&self, old: &FileFormat) -> bool {
        self.raises_among(old, FEATURES)
    }

    /// [`FileFormat::raises`] of a build that knows `known`.
    pub(crate) fn raises_among(&self, old: &FileFormat, known: &[Feature]) -> bool {
        let past_a_draft = old.unstable && !self.unstable || old.early_draft && !self.early_draft;
        let knew = |id: &String| old.by.as_ref().zip(known.iter().find(|f| f.id == id)).is_some_and(|(by, feature)| by.knows(feature.since));
        self.version > old.version || past_a_draft || self.uses.iter().any(|id| !old.uses.contains(id) && !knew(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(id: &str, name: &str, since: &str) -> Listed {
        Listed { id: id.into(), name: name.into(), since: since.into() }
    }

    fn known(id: &'static str) -> Feature {
        Feature { id, name: "Known", since: "1.1", used: |_| true }
    }

    /// Only what a program lacks is named, with the program that has all of it, however the numbers are written.
    #[test]
    fn a_program_names_what_it_lacks_and_the_first_program_that_has_it_all() {
        let file = [listed("known", "Known", "1.1"), listed("rain", "Rain", "1.9"), listed("upright", "Upright maps", "1.10.2")];
        let needs = unknown(&file, &[known("known")]).unwrap();
        assert_eq!((needs.names, needs.since.as_deref(), needs.more), (vec!["Rain".to_owned(), "Upright maps".to_owned()], Some("1.10.2"), false));
        assert_eq!(unknown(&file[..1], &[known("known")]), None);

        // A list that is not as it should be still tells what it can, and shows nothing that is not text.
        let odd: Vec<Listed> = (0..100).map(|n| listed(&format!("f{n}"), &format!("\u{202e}\u{7}{}", "x".repeat(500)), "soon")).collect();
        let needs = unknown(&odd, &[]).unwrap();
        assert!(needs.more && needs.since.is_none() && needs.names.len() <= SAID);
        assert!(needs.names.iter().all(|n| n.chars().all(|c| c == 'x') && n.len() <= MAX_USE_NAME));
        // One that is nothing to see is lacked all the same, and only its version told.
        let file = [listed("rain", "Rain", "1.2"), listed("tidier", " ", "1.3")];
        let needs = unknown(&file, &[]).unwrap();
        assert_eq!((needs.names, needs.since.as_deref()), (vec!["Rain".to_owned()], Some("1.3")));
        assert_eq!(unknown(&file[1..], &[]).unwrap(), Needs { since: Some("1.3".to_owned()), ..Needs::default() });
    }

    #[test]
    fn a_format_is_raised_by_whatever_an_older_program_would_refuse() {
        let format = |version, unstable, uses: &[&str]| FileFormat {
            version,
            unstable,
            early_draft: false,
            uses: uses.iter().map(|u| (*u).to_owned()).collect(),
            by: None,
        };
        let first = format(1, false, &[]);
        for (new, old) in [
            (&first, format(0, true, &[])),
            (&first, format(1, true, &[])),
            (&format(1, true, &[]), format(0, true, &[])),
            (&format(1, true, &[]), FileFormat { early_draft: true, ..format(1, true, &[]) }),
            (&format(1, false, &["rain"]), first.clone()),
            (&format(1, false, &["rain", "upright"]), format(1, false, &["rain"])),
            (&format(2, false, &[]), first.clone()),
        ] {
            assert!(new.raises(&old), "{new:?} over {old:?}");
        }
        for (new, old) in [(&first, first.clone()), (&first, format(1, false, &["rain"])), (&first, format(2, false, &[]))] {
            assert!(!new.raises(&old), "{new:?} over {old:?}");
        }
    }

    /// A file that a program wrote which knows the feature is none of an older program: the feature comes into it unasked. One of a program
    /// before it, of another program, or of one that does not say its number is asked about.
    #[test]
    fn a_file_of_a_program_that_knows_the_feature_takes_it_unasked() {
        let rain = [Feature { since: "0.1.2", ..known("rain") }];
        let format = |by: &str, uses: &[&str]| FileFormat {
            version: VERSION,
            unstable: DRAFT,
            early_draft: false,
            uses: uses.iter().map(|u| (*u).to_owned()).collect(),
            by: Release::of(by),
        };
        let new = format("", &["rain"]);
        for by in ["fantasymapcraft/0.1.2", "fantasymapcraft-cli/0.1.2", "0.1.2", "0.1.2.0", "0.1.10", "0.2", "9", "1.0-dev", "fantasymapcraft/0.1.3-dev"] {
            assert!(!new.raises_among(&format(by, &[]), &rain), "{by}");
        }
        for by in ["fantasymapcraft/0.1.1", "0.1.0", "0.1", "0.1.0-dev", "0.1.2-dev", "", "test", "0.1.x", "other/9.0", "fantasymapcraft/", "0.1.2+3", "v0.1.2"]
        {
            assert!(new.raises_among(&format(by, &[]), &rain), "{by}");
        }
        // What it does not know itself is asked about, whoever wrote the file.
        assert!(format("", &["fog"]).raises_among(&format("0.1.2", &[]), &rain));
        assert!(FileFormat { version: VERSION + 1, ..new.clone() }.raises_among(&format("0.1.2", &["rain"]), &rain));
    }
}
