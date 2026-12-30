//! Names for what the dress pass makes (towns, rivers, mountain ranges, forests, seas and lakes), from a seed.
//!
//! **Our own.** The syllables, endings and forms below were written for this crate; no list of real
//! places, and no other product's tables, were copied or consulted. A name is a root of one to three
//! syllables (a start, a vowel, an end), and for some kinds an ending or a form around it ("{root}
//! River", "Lake {root}"). The roots are kept short and pronounceable: no two vowels or ends run
//! together, no more than three consonants meet where an ending joins, a root and its ending are
//! no longer than eleven letters together (a longer root stands alone), and no root is longer
//! than [`LONGEST_ROOT`] letters.
//!
//! **A language** ([`Language`]) chooses the tables, each a style of our own: plain short syllables;
//! a northern, harsh one of hard clusters; a soft, flowing one of open vowels; a southern one of the
//! desert; and an old-English-like one whose names are compounds of common English words ("ash",
//! "mill", "black") and endings such as "-ford", "-wick" and "-mere". Every table was written for
//! this crate, from no list of real names.
//!
//! **A style** ([`NameStyle`]): the language, how long names run ([`NameLength`]: roots of fewer or
//! more syllables, or words) and how often places take an ending or a descriptive form
//! ([`NameForms`]: "Port {root}", "{root} Green"; few gives bare roots and the plainest forms). The
//! default, medium and some, gives the names the tables give alone; a plain [`Namer::new`] is that.
//!
//! **Unique.** A [`Namer`] gives no root twice, so no two names on one map are alike; it tries again
//! (a bounded number of times) when a root is taken, then numbers it.
//!
//! **Canonical.** Every choice is a hash of the seed, the kind and a counter, so the same seed and the
//! same calls give the same names on every target.

use std::collections::BTreeSet;

use crate::noise::{derive, hash};

/// The longest root, in letters.
pub const LONGEST_ROOT: usize = 11;
/// The longest settlement name made of a root and an ending, in letters.
const LONGEST_NAME: usize = 11;
/// Tries for a root not taken before one is numbered.
const TRIES: i64 = 64;

/// The tables names are made from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Language {
    /// Short, plain syllables, with English words for the kinds of places.
    #[default]
    Plain,
    /// Hard clusters and closed syllables: a cold northern sound.
    Northern,
    /// Open vowels and soft consonants: a flowing, airy sound.
    Flowing,
    /// Long vowels and throaty consonants: a southern, desert sound.
    Southern,
    /// Compounds of common English words and old endings ("-ford", "-wick", "-mere").
    OldEnglish,
}

impl Language {
    /// Every language, in order.
    pub const ALL: [Language; 5] = [Language::Plain, Language::Northern, Language::Flowing, Language::Southern, Language::OldEnglish];
}

/// How long names run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NameLength {
    /// Mostly one syllable (or one word).
    Short,
    /// Mostly two.
    #[default]
    Medium,
    /// Mostly three (or two words).
    Long,
}

/// How often places take an ending or a descriptive form.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NameForms {
    /// Settlements are bare roots; rivers, ranges, forests and waters take their language's plainest form.
    Few,
    /// As the tables mix them.
    #[default]
    Some,
    /// Every settlement has an ending, and one in three a descriptive form ("Port {root}").
    Many,
}

/// The language and the settings names are made with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NameStyle {
    pub language: Language,
    pub length: NameLength,
    pub forms: NameForms,
}

impl From<Language> for NameStyle {
    fn from(language: Language) -> Self {
        NameStyle { language, ..NameStyle::default() }
    }
}

/// What is named; its form follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NameKind {
    City,
    Town,
    Village,
    /// A settlement by the sea, or one by a river: an ending to suit is likelier.
    Harbour,
    Ford,
    River,
    Range,
    Forest,
    Sea,
    Lake,
}

impl NameKind {
    fn stage(self) -> i64 {
        self as i64
    }
}

struct Tables {
    /// Words a root is made of: one of `words`, or one and one of `seconds`; empty for a language
    /// of syllables.
    words: &'static [&'static str],
    seconds: &'static [&'static str],
    starts: &'static [&'static str],
    vowels: &'static [&'static str],
    ends: &'static [&'static str],
    /// Endings joined to a settlement's root.
    settled: &'static [&'static str],
    harbour: &'static [&'static str],
    ford: &'static [&'static str],
    /// `{}` stands for the root.
    river: &'static [&'static str],
    range: &'static [&'static str],
    forest: &'static [&'static str],
    sea: &'static [&'static str],
    lake: &'static [&'static str],
    /// A settlement's descriptive forms, and a harbour's, with [`NameForms::Many`].
    described: &'static [&'static str],
    port: &'static [&'static str],
}

const PLAIN: Tables = Tables {
    words: &[],
    seconds: &[],
    starts: &["b", "br", "c", "d", "dr", "f", "g", "gr", "h", "k", "l", "m", "n", "p", "r", "s", "sh", "t", "th", "tr", "v", "w", "", ""],
    vowels: &["a", "a", "e", "e", "i", "o", "o", "u", "ai", "ea"],
    ends: &["", "", "", "n", "n", "r", "r", "l", "s", "m", "nd", "rn", "th", "ld", "st"],
    settled: &["", "", "", "", "ton", "by", "wick", "holt", "stead", "dale", "mere", "field", "bury"],
    harbour: &["haven", "port", "mouth", "strand", "", ""],
    ford: &["ford", "bridge", "ford", "", ""],
    river: &["{} River", "River {}", "the {}", "{} Water"],
    range: &["{} Mountains", "the {} Peaks", "{} Range", "the {} Heights"],
    forest: &["{} Wood", "{} Forest", "the {}wood", "{} Weald"],
    sea: &["{} Sea", "Sea of {}", "the {} Deep", "{} Bay"],
    lake: &["Lake {}", "{} Mere", "{} Water"],
    described: &["{} Green", "{} Cross", "Upper {}", "{} Market", "{} Hill"],
    port: &["Port {}", "{} Harbour", "{} Quay"],
};

const NORTHERN: Tables = Tables {
    words: &[],
    seconds: &[],
    starts: &["k", "kr", "sk", "st", "g", "gr", "h", "hr", "v", "b", "br", "d", "dr", "t", "tr", "j", "r", "s", "sn", "fr", "th", "", ""],
    vowels: &["a", "o", "u", "i", "e", "a", "o", "au", "ei", "y"],
    ends: &["", "", "", "k", "rk", "nd", "rg", "ld", "st", "r", "n", "g", "sk", "t", "lf"],
    settled: &["", "", "", "gard", "holm", "stad", "vald", "skar", "rok", "heim", "nes", "by"],
    harbour: &["vik", "naust", "strand", "", ""],
    ford: &["vad", "bru", "", ""],
    river: &["{} River", "the {} Run", "{} Water", "the {}"],
    range: &["the {} Fells", "{} Crags", "the {} Teeth", "{} Spine"],
    forest: &["{} Wood", "the {}mark", "{} Pines", "the {} Firs"],
    sea: &["{} Sea", "the {} Deep", "Sea of {}", "the {} Ice"],
    lake: &["{} Tarn", "Lake {}", "{} Water"],
    described: &["{} Hold", "{} Hall", "Old {}", "{} Keep", "{} Howe"],
    port: &["Port {}", "{} Landing", "{} Moorings"],
};

const FLOWING: Tables = Tables {
    words: &[],
    seconds: &[],
    starts: &["l", "s", "th", "n", "m", "f", "v", "r", "y", "sh", "c", "lh", "", "", ""],
    vowels: &["a", "e", "i", "ia", "ae", "a", "o", "e", "ai", "i"],
    ends: &["", "", "", "", "l", "n", "r", "s", "th", "l", "n", "ss"],
    settled: &["", "", "", "elle", "ion", "ara", "ith", "essa", "arin", "iel", "ue", "alis"],
    harbour: &["mara", "nesse", "lune", "", ""],
    ford: &["ilin", "aro", "", ""],
    river: &["the {}", "{} Stream", "the {} Water", "{} River"],
    range: &["the {} Spires", "{} Heights", "the {} Crowns", "the Silver {}"],
    forest: &["{} Wood", "the {} Glade", "{} Boughs", "the Green {}"],
    sea: &["{} Sea", "the {} Shallows", "Sea of {}", "the {} Mirror"],
    lake: &["{} Mere", "Lake {}", "the {} Pool"],
    described: &["{} Bower", "{} Vale", "Fair {}", "{} Haven", "{} Light"],
    port: &["{} Harbour", "Port {}", "{} Shore"],
};

const SOUTHERN: Tables = Tables {
    words: &[],
    seconds: &[],
    starts: &["z", "q", "kh", "sh", "s", "r", "m", "n", "b", "d", "t", "j", "h", "", "", "dh"],
    vowels: &["a", "a", "i", "u", "aa", "e", "ou", "a", "i", "ai"],
    ends: &["", "", "", "r", "n", "m", "d", "z", "b", "sh", "q", "l", "h", "rr"],
    settled: &["", "", "", "ara", "esh", "un", "assa", "im", "adar", "oum", "ir"],
    harbour: &["qal", "sur", "", ""],
    ford: &["ain", "ub", "", ""],
    river: &["{} River", "the {}", "{} Flow", "the {} Waters"],
    range: &["the {} Peaks", "{} Ridge", "the {} Anvils", "the Red {}"],
    forest: &["{} Grove", "the {} Palms", "{} Thicket", "the {} Shade"],
    sea: &["{} Sea", "the {} Gulf", "Sea of {}", "the {} Reach"],
    lake: &["Lake {}", "the {} Pool", "{} Springs"],
    described: &["{} Wells", "{} Gate", "Old {}", "{} Market", "{} Walls"],
    port: &["Port {}", "{} Harbour", "{} Wharf"],
};

const OLD_ENGLISH: Tables = Tables {
    words: &[
        "ash", "oak", "elm", "thorn", "birch", "alder", "hazel", "holly", "willow", "yew", "rush", "reed", "fern", "heath", "moss", "stone", "flint", "chalk",
        "clay", "sand", "marsh", "brook", "mill", "kiln", "barn", "cross", "bell", "black", "white", "red", "green", "grey", "brown", "gold", "silver", "long",
        "high", "low", "broad", "cold", "deep", "fair", "old", "new", "north", "south", "east", "west", "wolf", "fox", "hart", "crow", "raven", "swan", "hawk",
        "otter", "badger", "ox", "horse", "hound", "salt", "iron", "wool", "honey", "apple", "cherry", "barley", "wheat", "oat", "bramble", "nettle", "lark",
        "wren", "finch", "dun", "ember", "frost", "hay", "lamb", "maple", "pike", "rook", "bright", "kings", "abbots", "rye", "sheep", "elder",
    ],
    seconds: &[
        "brook", "stone", "ridge", "hollow", "well", "mill", "hill", "wood", "moor", "marsh", "bank", "gate", "green", "cliff", "dene", "fen", "mead", "pool",
        "combe", "hythe", "thorn", "lea", "croft", "beck",
    ],
    starts: &[""],
    vowels: &[""],
    ends: &[""],
    settled: &["", "", "ford", "wick", "mere", "ton", "ham", "ley", "bury", "field", "worth", "stead", "by", "dale", "holt", "well", "cote", "hurst", "thorpe"],
    harbour: &["haven", "mouth", "port", "sea", ""],
    ford: &["ford", "bridge", "wade", ""],
    river: &["the {}", "{} Brook", "River {}", "{} Water"],
    range: &["the {} Fells", "{} Edge", "the {} Downs", "the {} Tors"],
    forest: &["{} Wood", "the {} Chase", "{} Weald", "{} Holt"],
    sea: &["the {} Sound", "{} Sea", "{} Bay", "the {} Reach"],
    lake: &["{} Mere", "{} Water", "Lake {}"],
    described: &["{} Green", "{} Cross", "Upper {}", "{} Market", "Nether {}", "{} End"],
    port: &["{} Harbour", "Port {}", "{} Staithe"],
};

impl Language {
    fn tables(self) -> &'static Tables {
        match self {
            Language::Plain => &PLAIN,
            Language::Northern => &NORTHERN,
            Language::Flowing => &FLOWING,
            Language::Southern => &SOUTHERN,
            Language::OldEnglish => &OLD_ENGLISH,
        }
    }
}

/// Gives names from one seed, never the same root twice.
pub struct Namer {
    seed: u64,
    language: Language,
    length: NameLength,
    forms: NameForms,
    taken: BTreeSet<String>,
    count: i64,
}

impl Namer {
    /// A namer in `language` at the default length and forms.
    pub fn new(seed: u64, language: Language) -> Namer {
        Namer::styled(seed, language.into())
    }

    /// A namer in `style`.
    pub fn styled(seed: u64, style: NameStyle) -> Namer {
        Namer { seed: derive(seed, 9), language: style.language, length: style.length, forms: style.forms, taken: BTreeSet::new(), count: 0 }
    }

    /// A pick from `of` by the `n`th draw of `stage`.
    fn pick<'t>(&self, of: &'t [&'t str], stage: i64, n: i64) -> &'t str {
        let i = hash(self.seed, stage, n) % (of.len().max(1) as u64);
        of.get(i as usize).copied().unwrap_or("")
    }

    /// A root drawn by draw `n`: one to three syllables, capitalised.
    fn root(&self, n: i64) -> String {
        let t = self.language.tables();
        let draw = hash(self.seed, 100, n) % 10;
        if !t.words.is_empty() {
            return self.compound(t, n, draw);
        }
        let syllables = match (self.length, draw) {
            (NameLength::Short, 0..=6) | (NameLength::Medium, 0) => 1,
            (NameLength::Short, _) | (NameLength::Medium, 1..=8) | (NameLength::Long, 0..=3) => 2,
            _ => 3,
        };
        let mut root = String::new();
        for s in 0..syllables {
            let k = n.wrapping_mul(8).wrapping_add(s);
            let start = self.pick(t.starts, 101, k);
            // A syllable after one that ended in a consonant starts with one at most.
            let start = if root.ends_with(|c: char| !"aeiou".contains(c)) && !start.is_empty() && s > 0 { &start[..1] } else { start };
            let vowel = self.pick(t.vowels, 102, k);
            // A vowel after a vowel would run together: the start keeps them apart, else the vowel is dropped.
            let vowel = if start.is_empty() && root.ends_with(|c: char| "aeiou".contains(c)) { "" } else { vowel };
            let end = if s + 1 == syllables { self.pick(t.ends, 103, k) } else { self.pick(&t.ends[..3], 103, k) };
            root.push_str(start);
            root.push_str(vowel);
            root.push_str(end);
        }
        if !root.contains(|c: char| "aeiouy".contains(c)) {
            root.push('a');
        }
        if root.len() < 3 {
            root.push('n');
        }
        root.truncate(LONGEST_ROOT);
        capitalised(&root)
    }

    /// A root of one or two words by draw `n` (`draw` of ten decides how many), capitalised: short
    /// names are mostly one word, long ones two.
    fn compound(&self, t: &Tables, n: i64, draw: u64) -> String {
        let two = match self.length {
            NameLength::Short => draw >= 7,
            NameLength::Medium => draw >= 5,
            NameLength::Long => true,
        };
        let first = self.pick(t.words, 104, n);
        let mut root = first.to_owned();
        if two {
            let second = self.pick(t.seconds, 105, n);
            // "Ashash" would not be said, nor a run of four consonants at the join.
            if second != first && consonants_at_end(first) + consonants_at_start(second) <= 3 && first.len() + second.len() <= LONGEST_ROOT {
                root.push_str(second);
            }
        }
        capitalised(&root)
    }

    /// A name for a place of `kind`, not like any given before.
    pub fn name(&mut self, kind: NameKind) -> String {
        let t = self.language.tables();
        self.count += 1;
        let base = self.count.wrapping_mul(1024).wrapping_add(kind.stage());
        for attempt in 0..TRIES {
            let n = base.wrapping_add(attempt.wrapping_mul(1 << 20));
            let root = self.root(n);
            if self.taken.contains(&root) {
                continue;
            }
            let name = self.form(t, kind, &root, n);
            if self.taken.contains(&name) {
                continue;
            }
            self.taken.insert(root);
            self.taken.insert(name.clone());
            return name;
        }
        // Past the tries: the last root, numbered until it is free.
        let root = self.root(base);
        let mut k = 2;
        loop {
            let name = format!("{} {k}", self.form(t, kind, &root, base));
            if self.taken.insert(name.clone()) {
                return name;
            }
            k += 1;
        }
    }

    fn form(&self, t: &Tables, kind: NameKind, root: &str, n: i64) -> String {
        let stage = 200 + kind.stage();
        // Words keep their letters: a compound whose join would run too many consonants together
        // stands without its ending instead.
        let words = !t.words.is_empty();
        let joined = |endings: &[&'static str]| {
            let ending = match self.forms {
                NameForms::Few => "",
                NameForms::Some => self.pick(endings, stage, n),
                NameForms::Many => {
                    let some: Vec<&'static str> = endings.iter().copied().filter(|e| !e.is_empty()).collect();
                    let i = hash(self.seed, stage, n) % (some.len().max(1) as u64);
                    some.get(i as usize).copied().unwrap_or("")
                }
            };
            // "Holt" + "ton", not "Holtton".
            let ending = if root.ends_with(|c: char| ending.starts_with(c)) { &ending[1..] } else { ending };
            // A long root stands alone: "Thogrowkairbridge" would not be said.
            let ending = if root.len() + ending.len() > LONGEST_NAME { "" } else { ending };
            let ending = if words && consonants_at_end(root) + consonants_at_start(ending) > 3 { "" } else { ending };
            // No more than three consonants run together at the join: "Opal" + "strand" is "Opastrand".
            let mut root = root.to_owned();
            while consonants_at_end(&root) + consonants_at_start(ending) > 3 && root.len() > 2 {
                root.pop();
            }
            format!("{root}{ending}")
        };
        let around = |forms: &[&str]| {
            let form = if self.forms == NameForms::Few { forms.first().copied().unwrap_or("{}") } else { self.pick(forms, stage, n) };
            capitalised(&form.replace("{}", root))
        };
        // With many forms, one settlement in three is described ("Port {root}") rather than joined.
        let described = self.forms == NameForms::Many && hash(self.seed, 300 + kind.stage(), n).is_multiple_of(3);
        let settled = |endings: &[&'static str], described_as: &[&str]| if described { around(described_as) } else { joined(endings) };
        match kind {
            NameKind::City | NameKind::Town | NameKind::Village => settled(t.settled, t.described),
            NameKind::Harbour => settled(t.harbour, t.port),
            NameKind::Ford => settled(t.ford, t.described),
            NameKind::River => around(t.river),
            NameKind::Range => around(t.range),
            NameKind::Forest => around(t.forest),
            NameKind::Sea => around(t.sea),
            NameKind::Lake => around(t.lake),
        }
    }
}

/// `s` with its first letter in capitals.
fn capitalised(s: &str) -> String {
    let mut chars = s.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

fn vowel(c: char) -> bool {
    "aeiouyAEIOUY".contains(c)
}

fn consonants_at_end(s: &str) -> usize {
    s.chars().rev().take_while(|&c| !vowel(c)).count()
}

fn consonants_at_start(s: &str) -> usize {
    s.chars().take_while(|&c| !vowel(c)).count()
}
