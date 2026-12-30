//! Command specs: the one contract the desktop app, the CLI, MCP and automation dispatch through
//! (architecture §3.1). Adapted from storytold/craft-anything @ 44c89ba,
//! `crates/engine/src/tool.rs` (`ToolSpec`, `Effects`, `Caller`, `schema_of`, `cli_name`), MIT OR
//! Apache-2.0; see `third_party/vendored.toml`.
//!
//! Changed from upstream: the spec has this app's fields (dotted ids, an [`Area`], the [`ModeSet`]
//! it works in, a [`Status`], [`ParamLimits`], the read/write set of §3.6 and a `run` over a
//! transaction and the caller's authority); [`Effects`] is a small set of its own without the
//! `bitflags` dependency, with this app's effects; parameters are one type that gives both the
//! schema and the checks ([`Params::of`]), so the two cannot drift apart; the CLI name replaces
//! dots and underscores with hyphens; there are no toolsets, run-time tools or `Requires`.

use std::fmt;

use fantasymapcraft_base::Message;
use fantasymapcraft_doc::MapKind;
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::error::ToolError;
use crate::tx::{Authority, ReadWriteSet, Tx};

/// The side effects of a command. Every spec declares them; MCP hints, the file-access check and
/// the command palette's warnings come from them. The empty set is a read-only query.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Effects(u8);

impl Effects {
    /// A query: no effect at all.
    pub const READ_ONLY: Effects = Effects(0);
    /// Changes the document (a transaction, §3.2) or the session's state.
    pub const EDITS: Effects = Effects(1);
    /// May discard content (still undoable): removing a layer with its objects.
    pub const DESTRUCTIVE: Effects = Effects(1 << 1);
    /// Reads files the caller names.
    pub const READS_FILES: Effects = Effects(1 << 2);
    /// Writes files the caller names.
    pub const WRITES_FILES: Effects = Effects(1 << 3);
    /// A job: runs against a pinned snapshot and may take long (§3.1).
    pub const LONG_JOB: Effects = Effects(1 << 4);
    /// Changes the app's settings, not a map: no transaction ([`crate::settings`]).
    pub const SETTINGS: Effects = Effects(1 << 5);

    /// Works out a drawing of the map to answer, though it changes nothing: the session's memory is measured first, and the
    /// drawing kept within what is free ([`Tx::drawing_budget`]).
    pub const DRAWS: Effects = Effects(1 << 6);

    const NAMES: [(Effects, &'static str); 7] = [
        (Effects::EDITS, "edits"),
        (Effects::DESTRUCTIVE, "destructive"),
        (Effects::READS_FILES, "reads_files"),
        (Effects::WRITES_FILES, "writes_files"),
        (Effects::LONG_JOB, "long_job"),
        (Effects::SETTINGS, "settings"),
        (Effects::DRAWS, "draws"),
    ];

    pub const fn union(self, other: Effects) -> Effects {
        Effects(self.0 | other.0)
    }

    /// Whether every effect of `other` is in this set.
    pub const fn contains(self, other: Effects) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn intersects(self, other: Effects) -> bool {
        self.0 & other.0 != 0
    }

    /// No effect that changes anything: MCP's `readOnlyHint`.
    pub const fn read_only_hint(self) -> bool {
        !self.intersects(Effects::EDITS.union(Effects::DESTRUCTIVE).union(Effects::WRITES_FILES).union(Effects::SETTINGS))
    }

    /// MCP's `destructiveHint`: also for a command that writes files, which may replace one the
    /// caller names (an export over an existing file), so a client never auto-approves it as safe.
    pub const fn destructive_hint(self) -> bool {
        self.intersects(Effects::DESTRUCTIVE.union(Effects::WRITES_FILES))
    }

    /// Whether the command touches files, so its caller needs file authority (§4.2).
    pub const fn uses_files(self) -> bool {
        self.intersects(Effects::READS_FILES.union(Effects::WRITES_FILES))
    }

    /// The machine names of the effects, in a fixed order; empty for a query.
    pub fn names(self) -> Vec<&'static str> {
        Effects::NAMES.iter().filter(|(e, _)| self.contains(*e)).map(|(_, n)| *n).collect()
    }
}

impl fmt::Debug for Effects {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.names()).finish()
    }
}

/// The modes (map kinds) a command works in.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ModeSet(u8);

impl ModeSet {
    pub const WORLD: ModeSet = ModeSet(1);
    pub const CITY: ModeSet = ModeSet(1 << 1);
    pub const BATTLE: ModeSet = ModeSet(1 << 2);
    pub const ALL: ModeSet = ModeSet(0b111);
    /// The modes whose maps have paper (World and City, §2.5).
    pub const WITH_PAPER: ModeSet = ModeSet::WORLD.union(ModeSet::CITY);

    pub const fn union(self, other: ModeSet) -> ModeSet {
        ModeSet(self.0 | other.0)
    }

    pub const fn is_empty(self) -> bool {
        self.0 & ModeSet::ALL.0 == 0
    }

    fn of(kind: MapKind) -> ModeSet {
        match kind {
            MapKind::World => ModeSet::WORLD,
            MapKind::City => ModeSet::CITY,
            MapKind::Battle => ModeSet::BATTLE,
        }
    }

    pub fn contains(self, kind: MapKind) -> bool {
        self.0 & ModeSet::of(kind).0 != 0
    }

    /// The map kinds in the set, in a fixed order.
    pub fn kinds(self) -> Vec<MapKind> {
        [MapKind::World, MapKind::City, MapKind::Battle].into_iter().filter(|k| self.contains(*k)).collect()
    }
}

impl fmt::Debug for ModeSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.kinds()).finish()
    }
}

/// The group a command belongs to: the first word of its id. Registration is one line per area
/// ([`crate::Registry::register`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Area {
    Battle,
    Biome,
    Brush,
    Edge,
    Export,
    Finish,
    History,
    Houses,
    Junction,
    Label,
    Land,
    Layer,
    Look,
    Map,
    Object,
    Painted,
    Paper,
    Realm,
    Render,
    River,
    Route,
    Scatter,
    Settings,
    Stroke,
    Surface,
    Symbol,
    Walls,
    World,
}

impl Area {
    pub const ALL: [Area; 28] = [
        // sorted
        Area::Battle,
        Area::Biome,
        Area::Brush,
        Area::Edge,
        Area::Export,
        Area::Finish,
        Area::History,
        Area::Houses,
        Area::Junction,
        Area::Label,
        Area::Land,
        Area::Layer,
        Area::Look,
        Area::Map,
        Area::Object,
        Area::Painted,
        Area::Paper,
        Area::Realm,
        Area::Render,
        Area::River,
        Area::Route,
        Area::Scatter,
        Area::Settings,
        Area::Stroke,
        Area::Surface,
        Area::Symbol,
        Area::Walls,
        Area::World,
    ];

    /// The first word of every id in the area.
    pub const fn id(self) -> &'static str {
        match self {
            Area::Battle => "battle",
            Area::Biome => "biome",
            Area::Brush => "brush",
            Area::Edge => "edge",
            Area::Export => "export",
            Area::Finish => "finish",
            Area::History => "history",
            Area::Houses => "houses",
            Area::Junction => "junction",
            Area::Label => "label",
            Area::Land => "land",
            Area::Layer => "layer",
            Area::Look => "look",
            Area::Map => "map",
            Area::Object => "object",
            Area::Painted => "painted",
            Area::Paper => "paper",
            Area::Realm => "realm",
            Area::Render => "render",
            Area::River => "river",
            Area::Route => "route",
            Area::Scatter => "scatter",
            Area::Settings => "settings",
            Area::Stroke => "stroke",
            Area::Surface => "surface",
            Area::Symbol => "symbol",
            Area::Walls => "walls",
            Area::World => "world",
        }
    }

    /// The English name, a translation key.
    pub const fn english(self) -> &'static str {
        match self {
            Area::Battle => "Rooms and walls",
            Area::Biome => "Biomes",
            Area::Brush => "Brushes",
            Area::Edge => "Coast edges",
            Area::Export => "Export",
            Area::Finish => "Finish",
            Area::History => "History",
            Area::Houses => "Houses",
            Area::Junction => "Junctions",
            Area::Label => "Label",
            Area::Land => "Land",
            Area::Layer => "Layers",
            Area::Look => "Looks",
            Area::Map => "Map",
            Area::Object => "Object",
            Area::Painted => "Painted objects",
            Area::Paper => "Paper",
            Area::Realm => "Realm",
            Area::Render => "Previews",
            Area::River => "River",
            Area::Route => "Route",
            Area::Scatter => "Scatter",
            Area::Settings => "Settings",
            Area::Stroke => "Strokes",
            Area::Surface => "Areas",
            Area::Symbol => "Symbol",
            Area::Walls => "Town walls",
            Area::World => "World",
        }
    }
}

/// Who invoked a command. Programmatic callers never get dialogs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Caller {
    Ui,
    Cli,
    Mcp,
    Agent,
}

/// How finished a registered command is. Planned commands are not registered at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Status {
    Ready,
    /// Registered and reachable, but not complete: `what` is an English sentence (a translation
    /// key) saying what is missing, shown in every interface (AGENTS.md rule 15).
    Partial {
        what: &'static str,
    },
}

impl Status {
    /// What is missing, for every interface to show; `None` when ready.
    pub fn note(self) -> Option<Message> {
        match self {
            Status::Ready => None,
            Status::Partial { what } => Some(Message::new(what)),
        }
    }

    pub fn is_ready(self) -> bool {
        self == Status::Ready
    }
}

/// The largest parameter text any spec may accept, in bytes.
pub const MAX_PARAM_BYTES: u32 = 8 << 20;
/// The deepest nesting of arrays and objects any spec may accept.
pub const MAX_PARAM_DEPTH: u8 = 32;

/// Bounds on a command's parameters, checked before they are parsed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ParamLimits {
    /// 1 to [`MAX_PARAM_BYTES`]: the parameter text, or the parameters written as compact JSON.
    pub max_bytes: u32,
    /// 1 to [`MAX_PARAM_DEPTH`]: arrays and objects inside each other (the parameter object is 1).
    pub max_depth: u8,
}

impl ParamLimits {
    /// Small parameters: 64 KiB, nesting 8 deep.
    pub const SMALL: ParamLimits = ParamLimits { max_bytes: 64 << 10, max_depth: 8 };

    pub fn is_valid(self) -> bool {
        (1..=MAX_PARAM_BYTES).contains(&self.max_bytes) && (1..=MAX_PARAM_DEPTH).contains(&self.max_depth)
    }
}

/// A parameter type: its JSON Schema comes from `schemars` and is enforced before anything else
/// ([`crate::schema`]; registration refuses a schema with a keyword it does not enforce), its
/// parsing from `serde` (unknown fields refused), and `check` adds what the schema does not say
/// (lengths, ranges, finite numbers, ids).
pub trait ParamType: DeserializeOwned + JsonSchema {
    fn check(&self) -> Result<(), ToolError> {
        Ok(())
    }
}

/// A spec's parameters: the schema and the check of one [`ParamType`], made by [`Params::of`].
#[derive(Clone, Copy)]
pub struct Params {
    schema: fn() -> schemars::Schema,
    check: fn(&Value) -> Result<(), ToolError>,
}

impl Params {
    pub const fn of<P: ParamType>() -> Params {
        Params { schema: schema_of::<P>, check: check_params::<P> }
    }

    /// The JSON Schema of the parameters.
    pub fn schema(&self) -> schemars::Schema {
        (self.schema)()
    }

    /// Parses and checks `value` without keeping the result.
    pub fn check(&self, value: &Value) -> Result<(), ToolError> {
        (self.check)(value)
    }
}

/// The parameters of a command that takes none.
#[derive(serde::Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoParams {}

impl ParamType for NoParams {}

/// The JSON Schema of a parameter type.
pub fn schema_of<P: JsonSchema>() -> schemars::Schema {
    schemars::schema_for!(P)
}

fn check_params<P: ParamType>(value: &Value) -> Result<(), ToolError> {
    read_params::<P>(value).map(|_| ())
}

/// Parses and checks parameters: first against `P`'s JSON Schema ([`crate::schema`]), then read by
/// serde, then [`ParamType::check`]. It borrows the value, so it never owns (and drops) input of
/// unbounded depth, and refuses nesting past [`MAX_PARAM_DEPTH`] (and length past
/// [`MAX_PARAM_BYTES`]) without recursion before the schema check or serde reads anything (serde
/// recurses, also into a schema's unconstrained `true` positions).
pub fn parse_params<P: ParamType>(value: &Value) -> Result<P, ToolError> {
    read_params(value)
}

fn read_params<P: ParamType>(value: &Value) -> Result<P, ToolError> {
    crate::registry::bound_value(value, MAX_PARAM_DEPTH, MAX_PARAM_BYTES)?;
    let schema = schema_of::<P>();
    crate::schema::validate(schema.as_value(), value).map_err(|e| ToolError::bad_params(&e))?;
    let params = P::deserialize(value).map_err(|e| ToolError::bad_params(&e.to_string()))?;
    params.check()?;
    Ok(params)
}

/// What a command returns.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    /// The result as JSON (what the CLI prints and MCP returns).
    pub value: Value,
    /// An image, for previews.
    pub image: Option<fantasymapcraft_derive::Pixels>,
    /// What the result does not show as the finished app would (AGENTS.md rule 15).
    pub notices: Vec<Message>,
    /// The command's status, so a partial command says so with every result.
    pub status: Status,
}

impl Outcome {
    /// A result with this JSON and nothing else; the registry fills in the status.
    pub fn value(value: Value) -> Outcome {
        Outcome { value, image: None, notices: Vec::new(), status: Status::Ready }
    }
}

/// The function that runs a command.
pub type RunFn = fn(&mut Tx<'_>, &Authority, &Value) -> Result<Outcome, ToolError>;

/// A registered command (architecture §3.1).
#[derive(Clone, Copy)]
pub struct ToolSpec {
    /// `<area>.<action>` or `<area>.<object>.<action>`: lower-case words of letters, digits and
    /// `_`, at most 64 bytes in all. Checked at registration.
    pub id: &'static str,
    /// English text, a translation key.
    pub title: &'static str,
    /// For agents, the command line and `docs/tools.md`, in English alone: fields, ids and limits. The editor does not show it, and no
    /// translator is given it.
    pub summary: &'static str,
    /// What a person reads of it in the editor: a plain line, a translation key, without a field's name or an id.
    pub beginner: &'static str,
    pub area: Area,
    pub modes: ModeSet,
    pub effects: Effects,
    pub params: Params,
    pub limits: ParamLimits,
    pub status: Status,
    /// What the command reads and writes, from its checked parameters (§3.6).
    /// What the command reads and writes (§3.6) and how many ids it takes at admission, from its
    /// checked parameters and the view beneath it (`None` when no map is open).
    pub deps: fn(&Value, Option<&fantasymapcraft_doc::Map>) -> ReadWriteSet,
    pub run: RunFn,
}

impl fmt::Debug for ToolSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ToolSpec").field("id", &self.id).field("status", &self.status).finish()
    }
}

impl ToolSpec {
    /// The CLI's name for the command, which is also a valid MCP tool name: dots and underscores
    /// become hyphens (`land.fill_polygon` is `land-fill-polygon`). Unique across the registry.
    pub fn cli_name(&self) -> String {
        cli_name(self.id)
    }

    /// Whether [`Registry::prepare_job`](crate::Registry::prepare_job) takes it: a job, or a
    /// preview, which draws the map as a job does and would hold a host's frame.
    pub fn runs_apart(&self) -> bool {
        self.effects.contains(Effects::LONG_JOB) || self.id == crate::tools::render::PREVIEW
    }
}

pub(crate) fn cli_name(id: &str) -> String {
    id.replace(['.', '_'], "-")
}
