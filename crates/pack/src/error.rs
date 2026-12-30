//! Why a pack, or a file of one, was refused (the error contract of `base::message`).

use std::fmt;

use fantasymapcraft_base::{Arg, Explain, Message};
use fantasymapcraft_brush_model::BrushModelError;
use fantasymapcraft_geom::GeomError;

/// A refusal from `pack`: a file that breaks the pack format's rules, input past a limit, or a
/// pack that is not the exact one asked for. Nothing is clamped, dropped or substituted without
/// saying so.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum PackError {
    /// A theme table or reference breaks the schema contract.
    BadTheme {
        field: &'static str,
    },
    /// A value is not a finite number, or is outside its range.
    OutOfRange {
        field: &'static str,
    },
    /// A slot's size in `pack.toml`'s `[sizes]` is outside `MIN_SIZE_PERCENT` to `MAX_SIZE_PERCENT`.
    BadSize {
        slot: String,
        found: u32,
    },
    /// A slot in `pack.toml`'s `[kept_slots]` is offered too: in `area_slots`, or to take instead of another.
    KeptSlot {
        slot: String,
    },
    /// `[kept_slots]` names a slot to take instead that has no symbol of a mode the kept one has.
    KeptWithoutInstead {
        slot: String,
        instead: String,
        mode: crate::Mode,
    },
    /// A list has fewer than `min` or more than `max` items.
    Count {
        field: &'static str,
        found: u64,
        min: u64,
        max: u64,
    },
    /// A list or table read from data has more than `max` items; reading stopped there.
    TooMany {
        field: &'static str,
        max: u64,
    },
    /// A text is longer than `max` bytes; reading stopped there.
    TooLong {
        field: &'static str,
        max: u64,
    },
    /// A list or table names the same thing twice, or a list that must be in order is not.
    Duplicate {
        field: &'static str,
    },
    /// A list that must be in order is not sorted.
    Unsorted {
        field: &'static str,
    },
    /// A pack or item id that is empty, too long, or has characters other than `a-z`, `0-9`, `.`,
    /// `_`, `-`.
    BadId,
    /// A colour that is not `#rrggbb` or `#rrggbbaa`.
    BadColour,
    /// A licence that is not an SPDX expression's characters.
    BadLicence,
    /// A style key that is not a core layer id of the look's mode (`world.land`).
    BadStyleKey,
    /// A coast treatment on a style other than its mode's land layer (`world.land`, `city.ground`).
    CoastOffLand {
        key: String,
    },
    /// A pack format this build does not read.
    UnknownFormat {
        found: u32,
    },
    /// A pack in a format later than this build reads, by what it says of itself.
    Newer {
        name: String,
        needs: Option<String>,
    },
    /// A pack made by others, as the dot in its id says, that is not in their format, or one of ours that is.
    FormatOfAnother {
        id: String,
        found: u32,
    },
    /// The id of a pack made by others is not a maker's name, a dot and the pack's own, is too long, or no folder could have its name.
    BadPackId {
        id: String,
    },
    /// An id with an empty part, or a part that begins with a dash.
    BadParts {
        id: String,
    },
    /// A text that nobody can read on one line: blank, or with characters no name may have.
    Unreadable {
        field: &'static str,
    },
    /// What a pack made by others has in `entry` that this version would not draw.
    NotYet {
        entry: String,
        what: String,
    },
    /// A symbol with colours of its own.
    OwnColours,
    /// A slot whose first word is not one of the format's for its kind of map.
    UnknownSlot {
        slot: String,
    },
    /// The record of a pack's earlier versions breaks a rule.
    BadHistory {
        field: &'static str,
    },
    /// A look is filled by a pack that is not one of ours.
    FilledBy {
        look: String,
    },
    /// A paper made by a recipe this version does not make new sheets with.
    PaperRecipe {
        paper: String,
        found: u32,
    },
    /// A pattern that is not drawn, or not in this role.
    PatternNotDrawn {
        palette: String,
        role: &'static str,
        pattern: String,
    },
    /// No palette of a kind of map is named for the pack's symbols of it, or what is named is none.
    NoSymbolPalette {
        mode: crate::Mode,
    },
    /// The palette named for a pack's symbols lacks a role one of them uses.
    UnpaintedRole {
        palette: String,
        symbol: String,
        role: &'static str,
    },
    /// Reading was stopped.
    Stopped,
    /// A look uses a feature introduced in a newer pack format than `pack.toml` declares.
    NeedsFormat {
        look: String,
        feature: &'static str,
        found: u32,
        needed: u32,
    },
    /// A file is larger than its limit; nothing of it was parsed.
    FileTooLarge {
        entry: String,
        max: u64,
    },
    /// The pack has more files, or more bytes in all, than its limits allow; nothing was parsed.
    PackTooLarge {
        what: &'static str,
        max: u64,
    },
    /// A path that is not one of the pack format's files.
    UnknownEntry {
        entry: String,
    },
    /// Two files have the same path.
    DuplicateEntry {
        entry: String,
    },
    /// The pack has no `pack.toml`.
    NoManifest,
    /// A file could not be read as its kind (bad syntax, a missing field, a refused value).
    Parse {
        entry: String,
        detail: String,
    },
    /// A symbol rule was refused at this file entry, retaining its typed cause.
    Symbol {
        entry: String,
        rule: Box<PackError>,
    },
    /// A file's name does not match the id it declares.
    NameMismatch {
        entry: String,
    },
    /// A look names a paper preset or brush the pack does not have.
    UnknownReference {
        look: String,
        kind: &'static str,
        id: String,
    },
    /// A look's mode is not one of the pack's modes.
    ModeNotDeclared {
        look: String,
    },
    /// A palette or symbol is for a mode the pack does not declare.
    ModeNotInPack {
        kind: &'static str,
        id: String,
    },
    /// A look names a palette of another mode.
    PaletteOfAnotherMode {
        look: String,
    },
    /// Battle looks have no paper.
    NoPaperHere,
    /// A colour role the pack format does not have.
    UnknownRole,
    /// A colour role that is not in the vocabulary of the palette's or symbol's mode.
    RoleNotInMode {
        role: &'static str,
        mode: &'static str,
    },
    /// A Battle palette paints a role with an alpha that is drawn opaque (only the translucent
    /// roles, the grid and the shadow, take one).
    OpaqueRole {
        role: &'static str,
    },
    /// A palette paints a role its print mapping leaves out, or maps a role it does not paint.
    PrintMapping {
        role: &'static str,
    },
    /// A symbol part has no geometry, or both a fill and a line.
    PartGeometry,
    /// What is wrong with the part `part`, from 1, of a border's piece that is `size` large.
    BorderPart {
        part: u64,
        size: [i64; 2],
        fault: BorderFault,
    },
    /// A symbol's anchor lies outside its footprint.
    AnchorOutsideFootprint,
    /// A symbol's geometry is not written in canonical form (the pack-build tool writes it so).
    NotCanonical,
    /// A symbol's point or anchor lies outside its box.
    OutsideSymbol,
    /// A symbol draws nothing, or has an empty fill.
    EmptySymbol,
    /// The exact pack (id, version and content) is not available. `others` are the versions of
    /// the same pack that are, sorted; one equal to `version` has other content.
    Missing {
        id: String,
        version: u32,
        others: Vec<u32>,
    },
    /// A symbol a map names by its exact drawing: its pack is not available, and none of `others`,
    /// the versions of the same pack that are, sorted, is known to have that same drawing.
    ItemMissing {
        id: String,
        version: u32,
        item: String,
        others: Vec<u32>,
    },
    /// Loaded packs of one id, of `versions`, sorted, each claim to have the drawing a map names, and
    /// what they have differs.
    ItemConflict {
        id: String,
        item: String,
        versions: Vec<u32>,
    },
    /// The pack has no such symbol.
    NoSymbol {
        id: String,
        item: String,
    },
    /// A SHA-256 that is not 64 lower-case hexadecimal digits.
    BadDigest,
    /// A date that is not a calendar day written `YYYY-MM-DD`.
    BadDate,
    /// A ledger value breaks its rule (an input with both or neither of a path and a pack, a
    /// method that is not one line).
    BadLedger {
        field: &'static str,
    },
    /// A ledger entry records a licence pack files may not have.
    LedgerLicence {
        entry: String,
    },
    /// A ledger entry of `kind` lacks a field its kind requires (`required`), or has one it must
    /// not.
    LedgerField {
        entry: String,
        kind: &'static str,
        field: &'static str,
        required: bool,
    },
    /// The ledger lists itself.
    LedgerListsItself,
    /// The ledger lists `entry` after a path that sorts after it.
    LedgerOrder {
        entry: String,
    },
    /// The ledger lists `entry` twice.
    LedgerDuplicate {
        entry: String,
    },
    /// A file of the pack has no ledger entry.
    LedgerMissingEntry {
        entry: String,
    },
    /// The ledger lists a file the pack does not have.
    LedgerExtraEntry {
        entry: String,
    },
    /// A file's bytes do not have the SHA-256 its ledger entry records.
    LedgerHash {
        entry: String,
    },
    /// A derived entry names a local input that is not another file of the pack with the hash
    /// it records.
    LedgerInput {
        entry: String,
    },
    /// The pack has no `ledger.toml`, and the caller requires one.
    NoLedger,
    Brush(BrushModelError),
    Geom(GeomError),
}

fn count(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn literal(s: &str) -> Arg {
    Arg::Literal(s.to_owned())
}

/// See [`PackError::BorderPart`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorderFault {
    /// Neither or both of a fill and a line, or an empty one.
    Drawing,
    Outside,
    /// An outline or a line of which nothing would be seen.
    Nothing,
}

impl Explain for PackError {
    fn message(&self) -> Message {
        use PackError as E;
        match self {
            E::BadTheme { field } => Message::new("The theme has an invalid {field}.").with("field", literal(field)),
            E::OutOfRange { field } => Message::new("The package value {field} is not a number in its allowed range.").with("field", literal(field)),
            E::BadSize { slot, found } => Message::new("pack.toml's [sizes] places {slot} at {found} percent; it must be from {min} to {max}.")
                .with("slot", literal(slot))
                .with("found", count((*found).into()))
                .with("min", count(crate::manifest::MIN_SIZE_PERCENT.into()))
                .with("max", count(crate::manifest::MAX_SIZE_PERCENT.into())),
            E::KeptSlot { slot } => Message::new(
                "pack.toml's [kept_slots] keeps {slot} for maps that have it: it cannot be in area_slots too, nor be the slot to take instead of another.",
            )
            .with("slot", literal(slot)),
            E::KeptWithoutInstead { slot, instead, mode } => {
                Message::new("pack.toml's [kept_slots] takes {instead} instead of {slot}, but the package has no symbol of {instead} for {mode} maps.")
                    .with("instead", literal(instead))
                    .with("slot", literal(slot))
                    .with("mode", literal(mode.id()))
            }
            E::Count { field, found, min, max } => Message::new("The list {field} has {found} items; it must have from {min} to {max}.")
                .with("field", literal(field))
                .with("found", count(*found))
                .with("min", count(*min))
                .with("max", count(*max)),
            E::TooMany { field, max } => Message::new("The list {field} has more than {max} items.").with("field", literal(field)).with("max", count(*max)),
            E::TooLong { field, max } => Message::new("The text {field} is longer than {max} bytes.").with("field", literal(field)).with("max", count(*max)),
            E::Duplicate { field } => Message::new("The list {field} names the same thing twice, or is out of order.").with("field", literal(field)),
            E::Unsorted { field } => Message::new("The list {field} is not sorted.").with("field", literal(field)),
            E::BadId => Message::new("A package or item id must be 1 to 64 characters of lower-case letters, digits, dots, underscores and hyphens."),
            E::BadColour => Message::new("A colour must be written #rrggbb or #rrggbbaa in hexadecimal."),
            E::BadLicence => Message::new("A package's licence must be an SPDX licence expression."),
            E::BadStyleKey => Message::new("A style must be keyed by a core layer id of the look's mode, such as world.land."),
            E::CoastOffLand { key } => {
                Message::new("A coast treatment belongs on the land layer's style (world.land or city.ground), not on {key}.").with("key", literal(key))
            }
            E::UnknownFormat { found } => Message::new("This package is in format {found}, which this version cannot read.").with("found", count((*found).into())),
            E::Newer { name, needs: Some(needs) } => Message::new("The package “{name}” is made for FantasyMapCraft {needs} or later.")
                .with("name", literal(name))
                .with("needs", literal(needs)),
            E::Newer { name, needs: None } => Message::new("The package “{name}” is made for a newer FantasyMapCraft.").with("name", literal(name)),
            E::FormatOfAnother { id, found } => {
                let text = if id.contains('.') {
                    "The package {id} is in format {found}, which is for the packages that come with the program; a package made by others is in format {outside}."
                } else {
                    "The package {id} is in format {found}, which is for packages made by others: their ids are the maker's name, a dot and the package's own, such as anna.desert."
                };
                let message = Message::new(text).with("id", literal(id)).with("found", count((*found).into()));
                if id.contains('.') { message.with("outside", count(crate::OUTSIDE_FORMAT.into())) } else { message }
            }
            E::BadPackId { id } => Message::new("{id} is not an id for a package made by others: the maker's name, a dot and the package's own, such as anna.desert, at most {max} characters, beginning with none of con, prn, aux, nul, com0 to com9 and lpt0 to lpt9.")
                .with("id", literal(id))
                .with("max", count(crate::check::len64(crate::outside::MAX_OUTSIDE_ID))),
            E::BadParts { id } => Message::new("The id {id} has an empty part, or a part that begins with a hyphen.").with("id", literal(id)),
            E::Unreadable { field } => Message::new("The text {field} is blank, or has a character that cannot be shown in a line of text.").with("field", literal(field)),
            E::NotYet { entry, what } => Message::new("{entry} has {what}, which a package made by others cannot have: this version would not draw it.")
                .with("entry", literal(entry))
                .with("what", literal(what)),
            E::OwnColours => Message::new("The symbol has colours of its own (own), which this version does not draw."),
            E::UnknownSlot { slot } => Message::new("{slot} is not a kind of thing for its kind of map: its first word must be terrain, tree, settlement, landmark or ornament (World), town or ornament (City), or prop or opening (Battle), and a dot and its own name must follow.")
                .with("slot", literal(slot)),
            E::BadHistory { field } => Message::new("history.toml has an invalid {field}.").with("field", literal(field)),
            E::FilledBy { look } => {
                Message::new("The look {look} is filled by a package that is not one of the program's own (filled_by).").with("look", literal(look))
            }
            E::PaperRecipe { paper, found } => Message::new("The paper {paper} is of recipe {found}; this version makes new sheets by recipe {known} only.")
                .with("paper", literal(paper))
                .with("found", count((*found).into()))
                .with("known", count(crate::PAPER_RECIPE.into())),
            E::PatternNotDrawn { palette, role, pattern } => {
                Message::new("The palette {palette} paints {role} with the pattern {pattern}. The one pattern drawn is stipple, in the role shade, and in the colour the palette has for ink.")
                    .with("palette", literal(palette))
                    .with("role", literal(role))
                    .with("pattern", literal(pattern))
            }
            E::NoSymbolPalette { mode } => {
                Message::new("pack.toml's [symbol_palettes] names no palette of the package for its symbols for {mode} maps.").with("mode", literal(mode.id()))
            }
            E::UnpaintedRole { palette, symbol, role } => {
                Message::new("The symbol {symbol} has a part in the role {role}, which the palette for the package's symbols, {palette}, has no colour for.")
                    .with("symbol", literal(symbol))
                    .with("role", literal(role))
                    .with("palette", literal(palette))
            }
            E::Stopped => Message::new("Reading the package was stopped."),
            E::NeedsFormat { look, feature, found, needed } => {
                Message::new("The look {look} uses {feature}, which requires pack format {needed}; pack.toml declares format {found}.")
                    .with("look", literal(look))
                    .with("feature", literal(feature))
                    .with("needed", count((*needed).into()))
                    .with("found", count((*found).into()))
            }
            E::FileTooLarge { entry, max } => {
                Message::new("The package file {entry} is larger than {max} bytes.").with("entry", literal(entry)).with("max", count(*max))
            }
            E::PackTooLarge { what, max } => Message::new("The package has more than {max} {what}.").with("what", literal(what)).with("max", count(*max)),
            E::UnknownEntry { entry } => Message::new("{entry} is not a file a package may contain.").with("entry", literal(entry)),
            E::DuplicateEntry { entry } => Message::new("The package has two files named {entry}.").with("entry", literal(entry)),
            E::NoManifest => Message::new("The package has no pack.toml."),
            E::Parse { entry, detail } => {
                Message::new("The package file {entry} could not be read: {detail}").with("entry", literal(entry)).with("detail", literal(detail))
            }
            E::Symbol { entry, rule } => {
                Message::new("The package file {entry} could not be read: {detail}").with("entry", literal(entry)).with("detail", literal(&rule.to_string()))
            }
            E::NameMismatch { entry } => Message::new("The package file {entry} declares an id other than its name.").with("entry", literal(entry)),
            E::UnknownReference { look, kind, id } => Message::new("The look {look} names the {kind} {id}, which the package does not have.")
                .with("look", literal(look))
                .with("kind", literal(kind))
                .with("id", literal(id)),
            E::ModeNotDeclared { look } => Message::new("The look {look} is for a mode the package does not declare.").with("look", literal(look)),
            E::ModeNotInPack { kind, id } => {
                Message::new("The {kind} {id} is for a mode the package does not declare.").with("kind", literal(kind)).with("id", literal(id))
            }
            E::PaletteOfAnotherMode { look } => Message::new("The look {look} names a palette of another mode.").with("look", literal(look)),
            E::NoPaperHere => Message::new("Battle looks have no paper."),
            E::UnknownRole => Message::new("A colour role must be one of the pack format's roles, such as ground, ink or water_ink."),
            E::RoleNotInMode { role, mode } => {
                Message::new("The colour role {role} is not one of the {mode} mode's roles.").with("role", literal(role)).with("mode", literal(mode))
            }
            E::OpaqueRole { role } => {
                Message::new("A battle palette paints {role} with an alpha; only its grid and shadow roles are drawn translucent.").with("role", literal(role))
            }
            E::PrintMapping { role } => {
                Message::new("A palette's print mapping must cover exactly the roles it paints; {role} differs.").with("role", literal(role))
            }
            E::BorderPart { part, size: [wide, high], fault } => {
                let text = match fault {
                    BorderFault::Drawing => "Part {n} of the border's piece of {wide} by {high} must have exactly one of a fill and a line, with something in it.",
                    BorderFault::Outside => "Part {n} of the border's piece of {wide} by {high} has a point outside that size.",
                    BorderFault::Nothing => "Part {n} of the border's piece of {wide} by {high} has an outline with no area, or a line with no length.",
                };
                Message::new(text)
                    .with("n", Arg::Int(i64::try_from(*part).unwrap_or(i64::MAX)))
                    .with("wide", Arg::Int(*wide))
                    .with("high", Arg::Int(*high))
            }
            E::PartGeometry => Message::new("A symbol part must have exactly one of a fill and a line."),
            E::AnchorOutsideFootprint => Message::new("A symbol's anchor lies outside its footprint."),
            E::NotCanonical => Message::new("A symbol's geometry is not in the canonical form the pack tool writes."),
            E::OutsideSymbol => Message::new("A symbol's point or anchor lies outside its box."),
            E::EmptySymbol => Message::new("The symbol draws nothing, or has an empty fill."),
            E::Missing { id, version, others } => {
                let others = others.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
                Message::new("Version {version} of the package {id}, with the content this map was made with, is not available. Available versions: {others}.")
                    .with("id", literal(id))
                    .with("version", count((*version).into()))
                    .with("others", literal(&others))
            }
            E::ItemMissing { id, version, item, others } => {
                let text = if others.is_empty() {
                    "The symbol {item} is from version {version} of the package {id}, which is not loaded."
                } else {
                    "The symbol {item} is from version {version} of the package {id}, which is not loaded, and is not known to be the same drawing in the loaded version: {others}. Choose a symbol from that one in its place."
                };
                let others = others.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
                let message = Message::new(text).with("item", literal(item)).with("id", literal(id)).with("version", count((*version).into()));
                if others.is_empty() { message } else { message.with("others", literal(&others)) }
            }
            E::ItemConflict { id, item, versions } => {
                let versions = versions.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
                Message::new("The loaded versions of the package {id} ({versions}) disagree on the drawing of the symbol {item}, so none is used: remove all but one of them.")
                    .with("id", literal(id))
                    .with("versions", literal(&versions))
                    .with("item", literal(item))
            }
            E::NoSymbol { id, item } => Message::new("Package {pack} has no symbol called {item}.").with("pack", literal(id)).with("item", literal(item)),
            E::BadDigest => Message::new("A SHA-256 must be written as 64 lower-case hexadecimal digits."),
            E::BadDate => Message::new("A date must be a calendar day written YYYY-MM-DD."),
            E::BadLedger { field } => Message::new("The ledger has an invalid {field}.").with("field", literal(field)),
            E::LedgerLicence { entry } => {
                Message::new("The ledger records a licence for {entry} that pack files may not have; pack art is CC0-1.0.").with("entry", literal(entry))
            }
            E::LedgerField { entry, kind, field, required } => {
                let text = if *required {
                    "The ledger entry for {entry} is {kind} and lacks {field}, which that kind requires."
                } else {
                    "The ledger entry for {entry} is {kind} and has {field}, which that kind must not have."
                };
                Message::new(text).with("entry", literal(entry)).with("kind", literal(kind)).with("field", literal(field))
            }
            E::LedgerListsItself => Message::new("The ledger lists ledger.toml; it lists every file of the pack but itself."),
            E::LedgerOrder { entry } => Message::new("The ledger lists {entry} out of path order.").with("entry", literal(entry)),
            E::LedgerDuplicate { entry } => Message::new("The ledger lists {entry} twice.").with("entry", literal(entry)),
            E::LedgerMissingEntry { entry } => Message::new("The pack file {entry} has no ledger entry.").with("entry", literal(entry)),
            E::LedgerExtraEntry { entry } => Message::new("The ledger lists {entry}, which the pack does not have.").with("entry", literal(entry)),
            E::LedgerHash { entry } => Message::new("The pack file {entry} does not have the SHA-256 its ledger entry records.").with("entry", literal(entry)),
            E::LedgerInput { entry } => {
                Message::new("The ledger entry for {entry} names an input that is not another file of the pack with the recorded SHA-256.")
                    .with("entry", literal(entry))
            }
            E::NoLedger => Message::new("The pack has no ledger.toml."),
            E::Brush(e) => e.message(),
            E::Geom(e) => e.message(),
        }
    }
}

impl fmt::Display for PackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for PackError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Symbol { rule, .. } => Some(rule.as_ref()),
            _ => None,
        }
    }
}

impl From<BrushModelError> for PackError {
    fn from(e: BrushModelError) -> Self {
        PackError::Brush(e)
    }
}

impl From<GeomError> for PackError {
    fn from(e: GeomError) -> Self {
        PackError::Geom(e)
    }
}
