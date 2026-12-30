//! Start (R5 V8a, the V8 brief §2 "Start and its setup", review rulings 1, 3, 6 and 7, verify
//! ruling 1): one resolved [`StartRecipe`] makes a map, then its setup steps run on it.
//!
//! **One Start is one replacement.** [`Editor::start_map`] creates a [`Starting`] with a fresh id
//! and asks [`Editor::replace_map`] for `After::Start(id)`. Only `proceed(After::Start(id))` with
//! the current id makes the map (`make_map`); it then records the editor's **adoption number**
//! (counted in `adopt`, bumped by every replacement: new, Open, recover) and the made map's
//! `MapId`, and the setup steps run only while both still match (the engine's session identity
//! is private, so the editor counts its own replacements). The Start is cleared, its follow-ups
//! never run, when the close prompt is cancelled, when the close is refused (a `settle_flight`
//! timeout, say), when `map.new` fails, when any other replacement goes ahead (Open, Recover,
//! Quit), and when a newer Start supersedes it.
//!
//! **Setup is one state.** Its steps (`look.apply`, if a look was chosen, `paper.set`, then
//! `world.generate`, the last two with their seeds sent) are admitted one at a time, the next only after the previous committed; the state
//! follows `settle()`'s settlements of its own transactions. A step that fails or ends in doubt
//! stops the rest, which are named, and what committed stays. Until the last admitted step has settled the map is
//! not editable (edits, editing keys and canvas input are refused, saying "Making your map…";
//! pan and zoom work), the title says "Making your map…", New map, Open and recover are refused,
//! and a quit waits. **No `.fmap` file is claimed or written at Start** (D170): the map is
//! attached at once (every commit durable in its recovery folder), and gets a file only when the
//! user saves. Without a recovery folder setup runs in memory only, and the warning is said before
//! any step is admitted.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use fantasymapcraft_base::{Explain, MapId, TxId};
use fantasymapcraft_derive::{CancelToken, NoProgress};
use fantasymapcraft_doc::{CoreKind, MapKind};
use fantasymapcraft_engine::tools::map::{Settlement, Shape};
use fantasymapcraft_engine::{Admission, Call, Caller, Settled, TxState};
use fantasymapcraft_pack::Pack;
use fantasymapcraft_platform::maps::session_nonce;
use fantasymapcraft_tools::world::LandKind;
use serde_json::{Value, json};

use super::{After, Editor, Focus, PendingEntry};
use crate::i18n::{message, tr, trf};

/// A new map's paper: the pack, the preset and the seed sent to `paper.set`.
#[derive(Clone, Debug, PartialEq)]
pub struct StartPaper {
    pub pack: String,
    pub preset: String,
    pub seed: u64,
}

/// A look of a loaded pack for a new map, sent to `look.apply`, and its name in English.
#[derive(Clone, Debug, PartialEq)]
pub struct StartLook {
    pub pack: String,
    pub look: String,
    pub name: String,
}

/// `world.generate`'s settings for a generated start, its seed sent with them.
#[derive(Clone, Debug, PartialEq)]
pub struct StartGenerated {
    pub land_share: f64,
    pub roughness: f64,
    pub landmasses: u32,
    pub size_spread: f64,
    pub detail: u32,
    pub land_seed: u64,
}

impl StartGenerated {
    /// Takes `kind`'s settings, the seed kept.
    pub(crate) fn take_kind(&mut self, kind: LandKind) {
        let k = kind.settings();
        *self = Self {
            land_share: k.land_share,
            roughness: k.roughness,
            landmasses: k.landmasses,
            size_spread: k.size_spread,
            detail: k.detail,
            land_seed: self.land_seed,
        };
    }

    /// Whether these are `kind`'s settings.
    pub(crate) fn is_kind(&self, kind: LandKind) -> bool {
        let mut of = self.clone();
        of.take_kind(kind);
        of == *self
    }
}

/// What a new map starts from.
#[derive(Clone, Debug, PartialEq)]
pub enum StartLand {
    /// Empty sea (World), or an empty City or Battle map.
    Empty,
    /// Land over the whole page: a map of an inland region (World only).
    Page,
    /// Land generated for the whole map (World only).
    Generated(StartGenerated),
}

/// One resolved start (ruling 3): everything a new map's steps need, every seed included, so two
/// sessions running one recipe get the same paper inputs and the same land (E7.1). The look, unless one is chosen, and
/// the packs are the host ones for the kind (`tools::packs::host_look`,
/// `tools::packs::host_packs`) in every session that runs it.
#[derive(Clone, Debug, PartialEq)]
pub struct StartRecipe {
    pub kind: MapKind,
    /// Only the old New map sheet sets one (Q21: the start screen has no title field).
    pub title: Option<String>,
    /// Half the map's longer side, in map units (`map.new`'s default unless chosen).
    pub half_extent_mu: u32,
    /// How large a place a City map is of; `None` when nobody said (All commands), as `map.new` has it.
    pub settlement: Option<Settlement>,
    /// The map's shape (#789): square unless chosen.
    pub shape: Shape,
    /// Whether that shape stands on its shorter side.
    pub upright: bool,
    /// A Battle map's size in cells, wide then high (D263 6a): 30 × 20 unless chosen. `None` when `map.new`'s
    /// parameters sized it by its extent instead; another kind of map is sized by its extent and shape.
    pub cells: Option<[u32; 2]>,
    /// Whether a Battle map lies on grass, outdoors, and not on rock (D338).
    pub outdoors: bool,
    pub map_seed: u64,
    /// The look chosen; `None` draws the map in the host's, as a new map has always been.
    pub look: Option<StartLook>,
    /// `None` for Battle, whose maps take no paper (`paper.set` is World and City only; ruling 6).
    pub paper: Option<StartPaper>,
    pub land: StartLand,
    /// "Map scale" (D217): sizes symbols and names together; 1 unless chosen.
    pub map_scale: f64,
    /// "Symbol scale" (D217): sizes symbols only; the extent's calibration unless chosen, so a
    /// recipe that never chose it makes exactly the map a new map made before the two numbers.
    pub symbol_scale: f64,
}

/// One step of a setup, after `map.new`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Look,
    Paper,
    Land,
}

impl Step {
    /// What the step makes, as "Made the map, but … could not be made" names it.
    fn what(self) -> &'static str {
        match self {
            Step::Look => tr("its look"),
            Step::Paper => tr("the paper"),
            Step::Land => tr("the land"),
        }
    }
}

/// The layer a map of `kind` opens on: the one its drawing starts in, Land for World, Streets for City.
pub(crate) fn first_layer(kind: MapKind) -> usize {
    let first = match kind {
        MapKind::World => CoreKind::WorldLand,
        MapKind::City => CoreKind::CityStreets,
        MapKind::Battle => CoreKind::BattleGround,
    };
    kind.core_kinds().iter().filter(|k| super::tab_of(**k) == Some(**k)).position(|k| *k == first).unwrap_or(0)
}

/// The steps a failed one stopped, named (" Left out too: the paper, the land."); empty if none.
fn left_out(next: &VecDeque<Step>) -> String {
    let names = next.iter().map(|s| s.what()).collect::<Vec<_>>().join(", ");
    if names.is_empty() { names } else { format!(" {}", trf("Left out too: {steps}.", &[("steps", &names)])) }
}

/// Eight bytes of a nonce as a seed.
fn seed_of(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0u64, |a, b| (a << 8) | u64::from(*b))
}

impl StartRecipe {
    /// An empty, paperless recipe of `kind` (the old New map sheet's, and `map.new`'s from All
    /// commands): fresh seeds, the default extent.
    pub fn empty(kind: MapKind, title: Option<String>) -> StartRecipe {
        let nonce = session_nonce();
        StartRecipe {
            kind,
            title,
            half_extent_mu: fantasymapcraft_engine::tools::map::DEFAULT_HALF_EXTENT_MU,
            settlement: None,
            shape: Shape::Square,
            upright: false,
            cells: Some(fantasymapcraft_engine::tools::map::DEFAULT_BATTLE_CELLS),
            outdoors: false,
            map_seed: seed_of(nonce.get(..8).unwrap_or_default()),
            look: None,
            paper: None,
            land: StartLand::Empty,
            map_scale: 1.0,
            symbol_scale: fantasymapcraft_doc::MapSettings::scale_for_extent(kind, f64::from(fantasymapcraft_engine::tools::map::DEFAULT_HALF_EXTENT_MU) * 2.0),
        }
    }

    /// The steps after `map.new`, in order: the look, if one was chosen, the paper, if any, then the land, if generated.
    pub(crate) fn steps(&self) -> VecDeque<Step> {
        let mut steps = VecDeque::new();
        if self.look.is_some() {
            steps.push_back(Step::Look);
        }
        if self.paper.is_some() {
            steps.push_back(Step::Paper);
        }
        if self.land != StartLand::Empty {
            steps.push_back(Step::Land);
        }
        steps
    }

    /// The same choices at the scales a new map has: their picture is the same at every scale.
    pub(crate) fn unscaled(&self) -> StartRecipe {
        StartRecipe { map_scale: 1.0, symbol_scale: self.usual_symbol_scale(), ..self.clone() }
    }

    /// The symbol scale such a map has unless another is chosen.
    pub(crate) fn usual_symbol_scale(&self) -> f64 {
        fantasymapcraft_doc::MapSettings::scale_for_extent(self.kind, f64::from(self.half_extent_mu) * 2.0)
    }

    /// A Battle map's size in cells, if it is sized so.
    pub(crate) fn battle_cells(&self) -> Option<[u32; 2]> {
        self.cells.filter(|_| self.kind == MapKind::Battle)
    }

    /// `map.new`'s parameters, its seed and extent (or a Battle map's cells) explicit.
    pub(crate) fn map_params(&self) -> Value {
        let kind = match self.kind {
            MapKind::World => "world",
            MapKind::City => "city",
            MapKind::Battle => "battle",
        };
        let mut params = json!({ "kind": kind, "seed": self.map_seed });
        if let Some(title) = self.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            params["title"] = json!(title);
        }
        // A Battle map is sized in cells (D263 6a), unless its extent was asked for.
        match self.battle_cells() {
            Some(cells) => params["cells"] = json!(cells),
            None => {
                params["half_extent_mu"] = json!(self.half_extent_mu);
                if let Some(settlement) = self.settlement.filter(|_| self.kind == MapKind::City) {
                    params["settlement"] = json!(settlement);
                }
                if self.shape != Shape::Square {
                    params["shape"] = json!(self.shape);
                    if self.upright {
                        params["upright"] = json!(true);
                    }
                }
            }
        }
        // Rock is what a Battle map lies on unless something else is said.
        if self.outdoors && self.kind == MapKind::Battle {
            params["ground"] = json!("grass");
        }
        // Only chosen numbers are sent: at the defaults these parameters are exactly the ones
        // a new map took before the two numbers, so its map is the same map.
        if self.map_scale != 1.0 {
            params["map_scale"] = json!(self.map_scale);
        }
        if self.symbol_scale != self.usual_symbol_scale() {
            params["symbol_scale"] = json!(self.symbol_scale);
        }
        params
    }

    /// A step's command and parameters, its seed sent (`None`: the recipe has no such step): the
    /// same for Start's setup and the start screen's picture (ruling 3).
    pub(crate) fn step(&self, step: Step) -> Option<(&'static str, Value)> {
        match (step, &self.paper, &self.land) {
            (Step::Look, ..) => self.look.as_ref().map(|l| ("look.apply", json!({ "pack": l.pack, "look": l.look }))),
            (Step::Paper, Some(p), _) => Some(("paper.set", json!({ "pack": p.pack, "preset": p.preset, "seed": p.seed }))),
            (Step::Land, _, StartLand::Generated(g)) => Some((
                "world.generate",
                json!({
                    "land_share": g.land_share, "roughness": g.roughness, "landmasses": g.landmasses,
                    "size_spread": g.size_spread, "detail": g.detail, "seed": g.land_seed,
                }),
            )),
            (Step::Land, _, StartLand::Page) => Some(("land.fill_polygon", json!({}))),
            _ => None,
        }
    }

    /// This recipe with empty land: what "Start with empty land" makes after its picture failed
    /// (ruling 4).
    pub(crate) fn with_empty_land(mut self) -> StartRecipe {
        self.land = StartLand::Empty;
        self
    }

    /// The recipe `map.new`'s parameters ask for (All commands): its kind, title, seed, extent and
    /// shape or cells, a fresh seed when none is given; why not, in plain words, when they cannot be read.
    pub(crate) fn of_map_new(params: Value) -> Result<StartRecipe, String> {
        use fantasymapcraft_engine::tools::map::{Kind, NewMap};
        // Read and checked as `map.new` reads them (review of #896): what the command refuses, such as `cells` beside
        // `half_extent_mu` or on another kind of map, is refused here too, not made into another map.
        let p: NewMap = fantasymapcraft_engine::tool::parse_params(&params).map_err(|e| message(&e.message()))?;
        let kind = match p.kind {
            Kind::World => MapKind::World,
            Kind::City => MapKind::City,
            Kind::Battle => MapKind::Battle,
        };
        let mut recipe = StartRecipe::empty(kind, p.title);
        if let Some(seed) = p.seed {
            recipe.map_seed = seed;
        }
        recipe.settlement = p.settlement;
        if let Some(half) = p.half_extent_mu.or(p.settlement.map(Settlement::half_extent_mu)) {
            recipe.half_extent_mu = half;
            // The extent's own symbol scale, until one is sent (as `map.new` reads it).
            recipe.symbol_scale = fantasymapcraft_doc::MapSettings::scale_for_extent(kind, f64::from(half) * 2.0);
        }
        recipe.shape = p.shape.unwrap_or_default();
        recipe.upright = p.upright;
        // As `map.new` reads them: cells given, else 30 × 20 on a Battle map sized neither way.
        recipe.cells = match p.cells {
            Some(cells) => Some(cells),
            None if p.half_extent_mu.is_some() || p.shape.is_some() => None,
            None => Some(fantasymapcraft_engine::tools::map::default_battle_cells(p.upright)),
        };
        recipe.outdoors = p.ground == Some(fantasymapcraft_engine::tools::map::LiesOn::Grass);
        if let Some(map_scale) = p.map_scale {
            recipe.map_scale = map_scale;
        }
        if let Some(symbol_scale) = p.symbol_scale {
            recipe.symbol_scale = symbol_scale;
        }
        Ok(recipe)
    }
}

/// Looks by kind of map: each one's name, and the choice that gives it.
pub(crate) type StartLooks = BTreeMap<MapKind, Vec<(String, Option<StartLook>)>>;

/// The looks a new map of any kind can be given, the host's own of each kind first with no [`StartLook`] (it needs no
/// step): its name and choice. Only the kinds of map with looks to choose from are in it, or whose own is of a package that is not
/// shown.
pub(crate) fn start_looks(packs: fantasymapcraft_engine::Loaded<'_>) -> Result<StartLooks, fantasymapcraft_engine::ToolError> {
    let mut all = BTreeMap::new();
    for kind in [MapKind::World, MapKind::City, MapKind::Battle] {
        // The look a new map of the kind is drawn in: its own where `map.new` gives it one (Battle), else the host's.
        let host = fantasymapcraft_tools::packs::new_map_look(kind)?;
        let mut looks: Vec<_> = fantasymapcraft_tools::look::offered_new_among(kind, packs, Some(&host))
            .into_iter()
            .filter(|o| packs.not_offered.offers(o.pack))
            .map(|o| {
                let (pack, look, name) = (o.pack.manifest().id.as_str().to_owned(), o.look.id.as_str().to_owned(), o.look.name.clone());
                (name.clone(), (!o.current).then_some(StartLook { pack, look, name }))
            })
            .collect();
        looks.sort_by_key(|(_, chosen)| chosen.is_some());
        if looks.len() > 1 || looks.first().is_some_and(|(_, own)| own.is_some()) {
            all.insert(kind, looks);
        }
    }
    Ok(all)
}

/// The colours the start screen draws small pictures of a new Battle map's ground in: those of the look it is made with.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GroundColours {
    pub(crate) rock: egui::Color32,
    pub(crate) floor: egui::Color32,
    pub(crate) wall: egui::Color32,
    pub(crate) grass: egui::Color32,
    pub(crate) tuft: egui::Color32,
    pub(crate) water: egui::Color32,
}

/// [`GroundColours`] of a new Battle map's look; a grey for a colour it does not have.
pub(crate) fn ground_colours() -> Result<GroundColours, fantasymapcraft_engine::ToolError> {
    use fantasymapcraft_pack::{Colour, Paint, Role};
    let packs: Vec<Arc<Pack>> = fantasymapcraft_tools::packs::host_packs()?.to_vec();
    let look = fantasymapcraft_tools::packs::new_map_look(MapKind::Battle)?;
    let palette = fantasymapcraft_derive::build::look_palette(&packs, &look, &Default::default());
    let of = |role: Role| match palette.as_ref().and_then(|p| p.paint(role)) {
        Some(Paint::Colour(Colour([r, g, b, _]))) => egui::Color32::from_rgb(*r, *g, *b),
        _ => egui::Color32::GRAY,
    };
    let grass = of(Role::Green);
    // As the map's own tufts are to its grass.
    let [r, g, b, _] = grass.to_array().map(|v| (f32::from(v) * 0.7) as u8);
    let tuft = egui::Color32::from_rgb(r, g, b);
    Ok(GroundColours { rock: of(Role::Stone), floor: of(Role::Floor), wall: of(Role::Wall), grass, tuft, water: of(Role::Water) })
}

/// The land seed Try another gives after `seed` (the V8 brief §2 "The recipe"): a hash of the
/// last one (SplitMix64's finaliser), so a run of Try another can be replayed from its first seed.
pub(crate) fn next_seed(seed: u64) -> u64 {
    let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// A Start under way (ruling 1): its id, its recipe and where it is.
pub(crate) struct Starting {
    pub(crate) id: u64,
    pub(crate) recipe: StartRecipe,
    pub(crate) phase: Phase,
}

/// Where a Start is. Done is no Start (`Editor::starting` is `None`).
pub(crate) enum Phase {
    /// The open map is being closed, or the close prompt is open.
    Asked,
    /// The new map is open and its steps are running.
    Setting(Setup),
}

/// A setup under way (ruling 7).
pub(crate) struct Setup {
    /// The adoption number and the map it made: its steps run only while both still match.
    adoption: u64,
    map: MapId,
    /// The steps not admitted yet.
    next: VecDeque<Step>,
    /// The step admitted and not settled yet, with its transaction.
    running: Option<(Step, TxId)>,
    /// What each committed step's outcome said (the land's report).
    made: Vec<(Step, Value)>,
    /// The step that failed or ended in doubt, and why.
    failed: Option<(Step, String)>,
    /// The committed steps' notices, said at the end.
    notices: Vec<String>,
    /// What the map's recovery folder means, in a sentence (said at the start and the end).
    tail: String,
}

/// The editor commands a setup lets through: the view and the regions' focus (no trap).
fn allowed_while_setting(id: &str) -> bool {
    id.starts_with("view.") || id.starts_with("focus.")
}

/// Where a new map's tools are, for its first message; `outdoors` for a Battle map on grass.
pub(super) fn tools_below(kind: MapKind, outdoors: bool) -> &'static str {
    match kind {
        MapKind::Battle if outdoors => tr("Tools are in the layers below: Water for streams, Trees for woods, Walls for rooms and doors."),
        MapKind::World => tr("Tools are in the layers below: Land for coasts and lakes, Water for rivers, Places for towns and roads."),
        MapKind::City => tr("Tools are in the layers below: Streets for streets and their houses, Walls for a town wall, Water for rivers."),
        MapKind::Battle => tr("Tools are in the layers below: Walls for rooms and doors, Props for furniture."),
    }
}

impl Editor {
    // ---- Start (R5 V8a) ---------------------------------------------------------------------

    /// [`StartRecipe::empty`] with a seed of this editor's own.
    pub(crate) fn empty_recipe(&self, kind: MapKind) -> StartRecipe {
        StartRecipe { map_seed: seed_of((self.host.nonce)().get(..8).unwrap_or_default()), ..StartRecipe::empty(kind, None) }
    }

    /// The look a new map of `kind` starts with: the host's, but where its package is not shown.
    pub(crate) fn first_look(&self, kind: MapKind) -> Option<StartLook> {
        self.start_looks.get(&kind)?.first()?.1.clone()
    }

    /// The start the screen offers for `kind` (the V8 brief §2 "Kinds and starts"; ruling 6):
    /// World with the first paper of `basics` and generated land at `world.generate`'s
    /// defaults, City with that paper, empty and a town wide, Battle empty with no paper. Fresh seeds.
    pub fn start_recipe(&self, kind: MapKind) -> StartRecipe {
        let mut recipe = self.empty_recipe(kind);
        let nonce = (self.host.nonce)();
        let paper_seed = seed_of(nonce.get(..8).unwrap_or_default());
        let land_seed = seed_of(nonce.get(8..).unwrap_or_default());
        if kind != MapKind::Battle {
            recipe.paper = self.papers.first().map(|(key, _)| {
                let (pack, preset) = super::packages::paper_of(key);
                StartPaper { pack: pack.to_owned(), preset: preset.to_owned(), seed: paper_seed }
            });
        }
        recipe.look = self.first_look(kind);
        if kind == MapKind::City {
            recipe.settlement = Some(Settlement::Town);
            recipe.half_extent_mu = Settlement::Town.half_extent_mu();
        }
        if kind == MapKind::World {
            // `world.generate`'s defaults, sent explicitly.
            let mut land = StartGenerated { land_share: 0.0, roughness: 0.0, landmasses: 1, size_spread: 0.0, detail: 1, land_seed };
            land.take_kind(LandKind::default());
            recipe.land = StartLand::Generated(land);
        }
        recipe
    }

    /// Start (ruling 1): one replacement that makes the map `recipe` resolves, then runs its
    /// setup on that map only. Refused while a setup runs; a Start not yet made is superseded.
    pub fn start_map(&mut self, recipe: StartRecipe) {
        if self.setting() {
            return self.refuse_while_setting();
        }
        self.starts += 1;
        let id = self.starts;
        self.starting = Some(Starting { id, recipe, phase: Phase::Asked });
        self.replace_map(After::Start(id));
        // Neither made nor asking: the close was refused (and said why). Nothing follows.
        let asking = matches!(&self.prompt, Some(super::Prompt::CloseUnsaved { then: After::Start(t) }) if *t == id);
        if self.starting.as_ref().is_some_and(|s| s.id == id && matches!(s.phase, Phase::Asked)) && !asking {
            self.starting = None;
            let before = self.said().unwrap_or_default().to_owned();
            let text = [before, tr("No new map was made.").to_owned()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ");
            self.warn(text);
        }
    }

    /// Start from the start screen (ruling 4): Start commits only what the picture showed. With
    /// the picture of `recipe` shown, or none to be had in the memory left, it starts now; after
    /// its picture failed, a generated start is made with empty land ("Start with empty land");
    /// while its picture is still coming, nothing starts, and the screen waits for it (true).
    /// The picture is let go once the screen is (Start made its map).
    pub(crate) fn start_from_screen(&mut self, recipe: StartRecipe) -> bool {
        let recipe = match self.picture.answer(&recipe) {
            super::preview::Answer::Coming => {
                self.picture.want(&recipe);
                return true;
            }
            super::preview::Answer::Failed => recipe.with_empty_land(),
            super::preview::Answer::Shown | super::preview::Answer::Unavailable => recipe,
        };
        self.start_map(recipe);
        if !self.screen_shown() {
            self.picture.release();
        }
        false
    }

    /// Whether a Start's setup is running: the map is not editable until it ends.
    pub fn setting(&self) -> bool {
        matches!(self.starting, Some(Starting { phase: Phase::Setting(_), .. }))
    }

    /// Whether the editor command `id` is refused while a setup runs.
    pub(crate) fn refused_while_setting(&self, id: &str) -> bool {
        self.setting() && !allowed_while_setting(id)
    }

    /// Says why something was refused while a setup runs.
    pub(crate) fn refuse_while_setting(&mut self) {
        self.say(tr("Making your map… Editing starts once it is made."));
    }

    /// The recipe of the current Start `id` while it is asked for (what `make_map` makes), else
    /// `None`: a superseded or cleared Start makes nothing.
    pub(crate) fn asked_recipe(&self, id: u64) -> Option<StartRecipe> {
        self.starting.as_ref().filter(|s| s.id == id && matches!(s.phase, Phase::Asked)).map(|s| s.recipe.clone())
    }

    /// The map `make_map` made for Start `id` is open (adopted, attached; `tail` says what its
    /// recovery folder means): with steps, its setup begins, the warning said first when it has
    /// no recovery folder, and the first step admitted. Whether a setup began (otherwise the Start
    /// is done, and `make_map` writes the file as before).
    pub(crate) fn begin_setup(&mut self, id: u64, tail: &str) -> bool {
        let Some(steps) = self.asked_recipe(id).map(|r| r.steps()) else { return false };
        let Some(map) = self.session.map().map(|m| m.meta().id) else { return false };
        if steps.is_empty() {
            self.starting = None;
            return false;
        }
        let setup =
            Setup { adoption: self.adoptions, map, next: steps, running: None, made: Vec::new(), failed: None, notices: Vec::new(), tail: tail.to_owned() };
        if let Some(s) = &mut self.starting {
            s.phase = Phase::Setting(setup);
        }
        // Said before any step is admitted: memory-only promises no recovery (verify ruling 1).
        let head = tr("Making your map…").to_owned();
        if self.recovery_keeps() {
            self.say(head)
        } else {
            self.warn(format!("{head} {tail}"))
        }
        self.sheet = None;
        self.focus = Some(Focus::Canvas);
        self.next_step();
        true
    }

    /// Admits the setup's next step, its seed sent, on the map it made; ends the setup when none
    /// is left or one is refused.
    fn next_step(&mut self) {
        loop {
            let open = self.session.map().map(|m| m.meta().id);
            let adoptions = self.adoptions;
            let Some(Starting { recipe, phase: Phase::Setting(setup), .. }) = &mut self.starting else { return };
            // Bound to the replacement that made the map (ruling 1): another map, never a step.
            if setup.adoption != adoptions || open != Some(setup.map) {
                self.starting = None;
                return;
            }
            let Some(step) = setup.next.pop_front() else { return self.finish_setup() };
            let Some((tool, params)) = recipe.step(step) else { continue };
            let authority = self.authority();
            let cancel = CancelToken::new();
            let call = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
            let registry = self.registry.clone();
            match registry.admit(&mut self.session, tool, params, &call) {
                Ok(Admission::Pending { admitted, spec }) => {
                    let title = registry.get(spec).map_or(spec, |s| s.title);
                    self.pending.push(PendingEntry { tx: admitted.tx, tool: spec, title, caller: Caller::Ui, run: None, shown: 0, said: None });
                    if let Some(Starting { phase: Phase::Setting(setup), .. }) = &mut self.starting {
                        setup.running = Some((step, admitted.tx));
                    }
                    return;
                }
                Ok(Admission::Done(outcome)) => {
                    if let Some(Starting { phase: Phase::Setting(setup), .. }) = &mut self.starting {
                        setup.notices.extend(outcome.notices.iter().map(message));
                        setup.made.push((step, outcome.value));
                    }
                }
                Err(r) => {
                    if let Some(Starting { phase: Phase::Setting(setup), .. }) = &mut self.starting {
                        setup.failed = Some((step, message(&r.message())));
                    }
                    return self.finish_setup();
                }
            }
        }
    }

    /// `settle()`'s hook (ruling 7): takes the settlements of the setup's step out of `settled`
    /// (the rest go through the editor's normal handling) and moves the setup on: committed, the
    /// next step is admitted; failed or in doubt, the setup ends with what committed.
    pub(crate) fn setup_settled(&mut self, settled: Vec<Settled>) -> Vec<Settled> {
        let Some(Starting { phase: Phase::Setting(setup), .. }) = &self.starting else { return settled };
        let Some((step, tx)) = setup.running else { return settled };
        // Bound to the replacement that made the map (ruling 1): on another map, it is let go.
        if setup.adoption != self.adoptions || self.session.map().map(|m| m.meta().id) != Some(setup.map) {
            self.starting = None;
            return settled;
        }
        let (mine, rest): (Vec<Settled>, Vec<Settled>) = settled.into_iter().partition(|s| s.tx() == tx);
        let gone = matches!(self.session.state(tx), Some(TxState::Cancelled | TxState::Failed));
        let committed = match mine.into_iter().next() {
            Some(Settled::Committed(c)) => Ok(c.outcome),
            Some(Settled::Failed { error, .. } | Settled::InDoubt { error, .. }) => Err(message(&error.message())),
            // Ended without a settlement of its own (withdrawn): the setup ends, said.
            None if gone => Err(tr("it was withdrawn").to_owned()),
            None => return rest,
        };
        self.pending.retain(|p| p.tx != tx);
        let Some(Starting { phase: Phase::Setting(setup), .. }) = &mut self.starting else { return rest };
        setup.running = None;
        match committed {
            Ok(outcome) => {
                setup.notices.extend(outcome.notices.iter().map(message));
                setup.made.push((step, outcome.value));
                self.next_step();
            }
            Err(why) => {
                setup.failed = Some((step, why));
                self.finish_setup();
            }
        }
        rest
    }

    /// The setup has ended: the map is announced (what was made, or "Made the map, but …") and
    /// Select is in hand on the first layer. No `.fmap` file is claimed or written (D170).
    fn finish_setup(&mut self) {
        let Some(Starting { recipe, phase: Phase::Setting(setup), .. }) = self.starting.take() else { return };
        let kind = tr(recipe.kind.english());
        let mut head = match &setup.failed {
            Some((step, why)) => {
                trf("Made the map, but {what} could not be made: {why}", &[("what", step.what()), ("why", why.trim_end_matches('.'))])
                    + "."
                    + &left_out(&setup.next)
            }
            None => match (&recipe.land, setup.made.iter().find(|(s, _)| *s == Step::Land)) {
                (StartLand::Generated(g), Some((_, value))) => {
                    let report = value.get("report");
                    let landmasses = report.and_then(|r| r.get("landmasses")).and_then(Value::as_u64).unwrap_or(u64::from(g.landmasses));
                    let share = report.and_then(|r| r.get("land_share")).and_then(Value::as_f64).unwrap_or(g.land_share);
                    trf(
                        "Made a new {kind} map: {n} landmasses, {share} % land.",
                        &[("kind", kind), ("n", &landmasses.to_string()), ("share", &format!("{:.0}", share * 100.0))],
                    )
                }
                _ => {
                    let title = self.session.map().map(|m| m.meta().title.clone()).unwrap_or_default();
                    trf("Made a new {kind}: {title}.", &[("kind", kind), ("title", &title)])
                }
            },
        };
        head = format!("{head} {}", tools_below(recipe.kind, recipe.outdoors));
        // Select in hand, on the kind's first layer, the canvas with the keyboard (D157).
        self.drop_brush();
        self.steps.deactivate();
        self.placing = None;
        // A new map: its session never had the Label tool (`adopt` let the old map's go).
        self.labeling = None;
        self.canvas.pan = false;
        self.layer = first_layer(recipe.kind);
        self.focus = Some(Focus::Canvas);
        let text = std::iter::once(head).chain(setup.notices).chain([setup.tail]).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ");
        if setup.failed.is_some() { self.warn(text) } else { self.say(text) }
    }

    /// A quit asked during setup waits for it to end (a few frames), then goes on as usual: the
    /// frame calls this once the setup has ended. Whether the window may close now.
    pub(crate) fn quit_after_setup(&mut self) -> bool {
        if !self.quit_waits || self.setting() {
            return false;
        }
        self.quit_waits = false;
        self.request_quit()
    }
}
