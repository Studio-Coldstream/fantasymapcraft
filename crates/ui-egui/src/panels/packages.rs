//! Asset packages (D357): the window that shows what brings symbols, papers, looks and title borders, installed or to download, and which of them the lists show.
//!
//! It is a question of the editor's ([`crate::app::Prompt::Packages`]), over the map and over the start screen alike, as those of the Help menu are. What there is
//! and what is done with it is [`crate::app::packages`]'s.
//!
//! Shown or not is about the lists alone. A map that uses a package is drawn the same.
//!
//! **Before a package is taken** its card is shown: a sheet of its drawings, what it says of itself, and, where another version of it is here, the
//! question whether it may be used in its place. Nothing is written until Add, which does not have the keyboard.
//!
//! The drawings are made beside the window, one after another, only as many as there is room for, and only while their card is in sight.

use std::collections::BTreeMap;
use std::sync::Arc;

use egui::{Color32, Context, Key, RichText, TextureHandle, TextureOptions, Ui, Vec2};
use fantasymapcraft_base::Message;
use fantasymapcraft_derive::{CancelToken, NoProgress, Pixels};
use fantasymapcraft_doc::MapKind;
use fantasymapcraft_pack::{Colour, ItemId, Made, Mode, Pack, PackKey};
use fantasymapcraft_tools::shelf::{Considered, Found};

use super::form;
use super::library::{group_of, render_batch_at};
use crate::app::packages::{Adding, Ask, From, Need, OURS, Refusal, needed_for, own_packs};
use crate::app::{Editor, Place, Wanted};
use crate::canvas::Lacks;
use crate::i18n::{message, tr, tr_text, trf, trn};
use crate::jobs::Worker;
use crate::theme::{QUESTION_TITLE_GAP, Tokens};

/// How wide the window is, in lines of the body text.
const WIDE: f32 = 50.0;
/// The drawings on a card, and on the sheet of a package that is about to be added: how many, and how large in points.
pub(super) const DRAWINGS: usize = 9;
const SHEET: usize = 24;
const DRAWING: f32 = 44.0;
pub(super) const APART: f32 = 6.0;
/// What the drawings of a package without a look are on.
const GROUND: Colour = Colour([0xf0, 0xea, 0xdb, 0xff]);
/// How wide the column of a card's tick and buttons is, in lines of the body text.
pub(super) const ACTS: f32 = 9.0;

/// What the cards are of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum What {
    #[default]
    All,
    Symbols,
    Papers,
    Looks,
    Borders,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Part {
    #[default]
    Installed,
    ToDownload,
}

/// The window's state.
#[derive(Default)]
pub(crate) struct Window {
    part: Part,
    what: What,
    maps: Option<MapKind>,
    /// The one to bring into sight: it was just added.
    pub(crate) to: Option<PackKey>,
    /// The one asked about before it is removed.
    removing: Option<PackKey>,
    /// Its question just came: the keyboard goes there.
    asking: bool,
    /// The drawings that were made, by the content of their package; `None` of one that could not be.
    pictures: BTreeMap<([u8; 32], One), Option<TextureHandle>>,
    /// Which drawings show a content, where there is room for so many.
    shown: BTreeMap<([u8; 32], usize), Arc<[One]>>,
    drawing: Option<Drawing>,
    /// The keyboard goes to the first control: the window was just opened, or what had it is gone.
    pub(super) refocus: bool,
    /// It was opened anew: what the map lacks is told at its top, wherever the list was left.
    entered: bool,
    /// "To download" is on and the places were looked at for that.
    opened: bool,
    /// The keyboard goes to Stop, as what is fetched is on its way, and back to its Download once that failed.
    pub(super) to_stop: bool,
    pub(super) to_failed: bool,
    /// How many cards of a place are shown, where that is not the usual number.
    pub(super) many: BTreeMap<Place, usize>,
    /// How high what is on its way was drawn last, and the text of the card before a package is taken, without its buttons.
    transfer: f32,
    asked: Option<f32>,
    /// The little pictures of lists, by the sum of their package; `None` of one that is none.
    pub(super) previews: BTreeMap<[u8; 32], Option<TextureHandle>>,
}

/// The drawings being made, of the content `of`.
struct Drawing {
    of: [u8; 32],
    made: std::sync::mpsc::Receiver<(One, Option<Pixels>)>,
    worker: Worker<()>,
    /// Its card was in sight since the last frame began.
    wanted: bool,
}

/// A package as its card tells of it.
struct Card {
    key: PackKey,
    ours: bool,
    name: String,
    /// Its name as its controls are read out: with its version where another of that name is here.
    called: String,
    shown: bool,
    pack: Option<Arc<Pack>>,
    /// What is with its file, in words.
    trouble: Option<String>,
}

impl Window {
    /// Whether `card` is among what the cards are narrowed to.
    fn fits(&self, card: &Card) -> bool {
        card.pack.as_ref().map_or(self.what == What::All && self.maps.is_none(), |p| self.fits_one(counts(p), &p.manifest().modes))
    }

    /// Whether a package with so many symbols, papers, looks and title borders for maps of `modes` is.
    pub(super) fn fits_one(&self, [symbols, papers, looks, borders]: [usize; 4], modes: &[Mode]) -> bool {
        (match self.what {
            What::All => true,
            What::Symbols => symbols > 0,
            What::Papers => papers > 0,
            What::Looks => looks > 0,
            What::Borders => borders > 0,
        }) && self.maps.is_none_or(|k| modes.iter().any(|m| kind_of(*m) == k))
    }

    /// Opened anew.
    pub(crate) fn enter(&mut self) {
        (self.refocus, self.removing, self.part, self.opened) = (true, None, Part::Installed, false);
        self.entered = true;
    }

    /// Shows what there is to download.
    pub(crate) fn show_downloads(&mut self) {
        (self.refocus, self.removing, self.part) = (true, None, Part::ToDownload);
    }

    /// A question about a package comes up, or is answered: the part that was shown stays.
    pub(crate) fn ask(&mut self) {
        self.refocus = true;
    }

    /// The pictures are gone with the graphics device: they are drawn again when they are next in sight.
    pub(crate) fn forget_pictures(&mut self) {
        self.pictures.clear();
        self.previews.clear();
    }

    /// The bytes its textures hold, for the session's cache ledger.
    pub(crate) fn bytes(&self) -> u64 {
        let of = |t: &TextureHandle| t.size().iter().fold(4u64, |n, side| n.saturating_mul(*side as u64));
        self.pictures.values().chain(self.previews.values()).flatten().map(of).fold(0, u64::saturating_add)
    }

    /// The drawings of `pack` that are to be shown, up to `most`, with those that are made; what is missing is made one after another beside the window,
    /// for as long as this is asked each frame ([`Self::rest`]).
    fn pictures(&mut self, ctx: &Context, pack: &Arc<Pack>, most: usize) -> Vec<TextureHandle> {
        let of = pack.content_hash();
        let shown = Arc::clone(self.shown.entry((of, most)).or_insert_with(|| some_of(pack, most).into()));
        let mut ended = false;
        if let Some(drawing) = &mut self.drawing {
            drawing.wanted |= drawing.of == of;
            // Before what it made last is taken, so that nothing it made after is missed.
            ended = drawing.worker.poll().is_some();
            for (one, picture) in drawing.made.try_iter() {
                let load = |p: Pixels| {
                    let size = [p.width() as usize, p.height() as usize];
                    ctx.load_texture("a package's drawing", egui::ColorImage::from_rgba_premultiplied(size, p.rgba()), TextureOptions::LINEAR)
                };
                self.pictures.insert((drawing.of, one), picture.map(load));
            }
        }
        if ended {
            self.drawing = None;
        }
        let missing: Vec<One> = shown.iter().filter(|one| !self.pictures.contains_key(&(of, (*one).clone()))).cloned().collect();
        if !missing.is_empty() && self.drawing.is_none() {
            let (send, made) = std::sync::mpsc::channel();
            let (pack, wake) = (Arc::clone(pack), ctx.clone());
            let px = (DRAWING * ctx.pixels_per_point()).ceil() as u32 * 2;
            let draw = move |cancel: &CancelToken| {
                for one in missing {
                    let picture = draw_one(&pack, &one, px, cancel);
                    if cancel.is_cancelled() || send.send((one, picture)).is_err() {
                        return;
                    }
                    wake.request_repaint();
                }
            };
            let worker = Worker::start_waking("a package's drawings", ctx.clone(), draw).ok();
            self.drawing = worker.map(|worker| Drawing { of, made, worker, wanted: true });
        }
        shown.iter().filter_map(|one| self.pictures.get(&(of, one.clone()))?.clone()).collect()
    }

    /// Once a frame, before the window is drawn: drawings nobody saw a card for in the last one are made no further.
    pub(crate) fn rest(&mut self) {
        self.drawing.take_if(|d| !std::mem::take(&mut d.wanted));
    }

    /// Whether drawings are being made, and how many there are (tests).
    pub(crate) fn drawn(&self) -> (bool, usize) {
        (self.drawing.is_some(), self.pictures.len())
    }
}

/// One drawing of a package.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum One {
    /// By its kind and its id.
    Symbol(String, ItemId),
    Paper(String),
    Border(String),
}

/// `one` of `pack`, `px` pixels large.
fn draw_one(pack: &Arc<Pack>, one: &One, px: u32, cancel: &CancelToken) -> Option<Pixels> {
    match one {
        One::Symbol(slot, id) => {
            let mode = pack.manifest().modes.first().copied().unwrap_or(Mode::World);
            let look = pack.looks().find(|l| l.mode == mode);
            let job = [(slot.clone(), 0, id.clone())];
            render_batch_at(px, std::slice::from_ref(pack), (look, &Default::default()), mode, &job, cancel).into_each().pop().flatten()
        }
        One::Paper(preset) => {
            let paper = serde_json::json!({ "pack": pack.manifest().id.as_str(), "preset": preset, "seed": 5 });
            small_map(pack, 512, ("paper.set", paper), px, cancel)
        }
        One::Border(id) => {
            let border = serde_json::json!({ "pack": pack.manifest().id.as_str(), "id": id });
            let title = serde_json::json!({ "text": tr("Title"), "size": 8, "x": 0, "y": -BORDER_UP, "drawn_as": border });
            small_map(pack, BORDER_HALF, ("finish.title", title), px, cancel)
        }
    }
}

/// Half the side of the map that a border is shown on, round a title of one word as large as one is made, and how far above its middle that hangs.
const BORDER_HALF: u32 = 64;
const BORDER_UP: i32 = 24;

/// A small empty map, `half` units from its middle to its edge, with what the command `with` puts on it from `pack`.
fn small_map(pack: &Arc<Pack>, half: u32, with: (&str, serde_json::Value), px: u32, cancel: &CancelToken) -> Option<Pixels> {
    use fantasymapcraft_engine::{Authority, Caller, Session};
    let registry = fantasymapcraft_tools::registry().ok()?;
    let packs = own_packs().into_iter().chain([Arc::clone(pack)]);
    let mut session = Session::new().with_packs(packs).with_fonts(fantasymapcraft_tools::host_fonts());
    let kind = if pack.manifest().modes.contains(&Mode::World) || with.0 == "paper.set" { "world" } else { "city" };
    let authority = Authority::without_files(Caller::Ui);
    let mut run = |tool: &str, params| registry.invoke(&mut session, tool, params, &authority, cancel, &NoProgress).ok();
    run("map.new", serde_json::json!({ "kind": kind, "half_extent_mu": half, "seed": 3 }))?;
    run(with.0, with.1)?;
    run("render.preview", serde_json::json!({ "max_side": px }))?.image
}

/// Up to `most` drawings of `pack`: of its kinds of symbols, of as many groups as there are, then of its papers and its borders, for which there is room left.
fn some_of(pack: &Pack, most: usize) -> Vec<One> {
    let mode = pack.manifest().modes.first().copied().unwrap_or(Mode::World);
    let mut groups: BTreeMap<super::library::Group, Vec<One>> = BTreeMap::new();
    let mut seen = std::collections::BTreeSet::new();
    for symbol in pack.symbols().filter(|s| s.mode() == mode && pack.instead_of(s.slot().as_str()).is_none()) {
        let slot = symbol.slot().as_str();
        if seen.insert(slot) {
            groups.entry(group_of(slot)).or_default().push(One::Symbol(slot.to_owned(), symbol.id().clone()));
        }
    }
    let papers = pack.papers().map(|p| One::Paper(p.id.as_str().to_owned()));
    // On no Battle map is there a title box.
    let borders = pack.borders().filter(|_| pack.manifest().modes.iter().any(|m| *m != Mode::Battle)).map(|b| One::Border(b.id.as_str().to_owned()));
    let others: Vec<One> = papers.chain(borders).collect();
    let rows = groups.values().map(Vec::len).max().unwrap_or(0);
    let symbols = (0..rows).flat_map(|n| groups.values().filter_map(move |all| all.get(n).cloned())).take(most - others.len().min(most / 3));
    symbols.chain(others).take(most).collect()
}

/// What is with a package's file that is not as it was added.
fn trouble(found: &Found) -> Option<String> {
    Some(match found {
        Found::Here(_) => return None,
        Found::Gone => tr("Its file is gone. Add it again, or remove it from this list.").to_owned(),
        Found::Changed => tr("Its file is not the one that was added. Add it again, or remove it.").to_owned(),
        Found::Refused(why) => message(why),
        Found::NoRoom => tr("It is not used: the packages before it take all the memory there is for them.").to_owned(),
    })
}

/// How a package's drawings came about, by its own word.
fn made(how: Made) -> &'static str {
    match how {
        Made::Hand => tr("How it was drawn: by hand"),
        Made::Code => tr("How it was drawn: by a program its maker wrote"),
        Made::Llm => tr("How it was drawn: by a language model"),
        Made::ImageModel => tr("How it was drawn: by an image model, or traced from its picture"),
        Made::Mixed => tr("How it was drawn: in several ways"),
    }
}

/// How many symbols, papers, looks and title borders `pack` has.
fn counts(pack: &Pack) -> [usize; 4] {
    [pack.symbols().count(), pack.papers().count(), pack.looks().count(), pack.borders().count()]
}

/// What a licence is called to a person: what it allows, where the program knows it.
pub(super) fn licence(id: &str) -> String {
    if id == "CC0-1.0" { tr("free to use for anything (CC0)").to_owned() } else { id.to_owned() }
}

/// Whether a package made by somebody else gives the program's own name for its maker's.
fn takes_our_name(authors: &[String]) -> bool {
    authors.iter().any(|a| a.to_lowercase().replace([' ', '-', '_'], "").contains("fantasymapcraft"))
}

/// "24 symbols, 2 papers, 1 look, 3 title borders".
pub(super) fn has([symbols, papers, looks, borders]: [usize; 4]) -> String {
    let count = |n: usize, one: &'static str, many: &'static str| (n > 0).then(|| message(&Message::plural(one, many, n as u64)));
    let all = [
        count(symbols, "{n} symbol", "{n} symbols"),
        count(papers, "{n} paper", "{n} papers"),
        count(looks, "{n} look", "{n} looks"),
        count(borders, "{n} title border", "{n} title borders"),
    ];
    all.into_iter().flatten().collect::<Vec<_>>().join(", ")
}

fn kind_of(mode: Mode) -> MapKind {
    match mode {
        Mode::World => MapKind::World,
        Mode::City => MapKind::City,
        Mode::Battle => MapKind::Battle,
    }
}

/// "World, City": the kinds of map it is for.
pub(super) fn for_maps(modes: &[Mode]) -> String {
    modes.iter().map(|m| tr(kind_of(*m).english())).collect::<Vec<_>>().join(", ")
}

/// What is in it and for which maps, in a sentence.
fn holds(pack: &Pack) -> String {
    let maps = match pack.manifest().modes[..] {
        [Mode::World] => "{things}, for World maps.",
        [Mode::City] => "{things}, for City maps.",
        [Mode::Battle] => "{things}, for Battle maps.",
        [Mode::World, Mode::City] => "{things}, for World and City maps.",
        [Mode::World, Mode::Battle] => "{things}, for World and Battle maps.",
        [Mode::City, Mode::Battle] => "{things}, for City and Battle maps.",
        _ => "{things}, for every kind of map.",
    };
    trf(maps, &[("things", &has(counts(pack)))])
}

/// Why the program's own package stays shown.
fn why_it_stays(need: Need) -> &'static str {
    match need {
        Need::Look(Mode::World) => tr("Always shown: the program's own look for World maps."),
        Need::Look(Mode::City) => tr("Always shown: the program's own look for City maps."),
        Need::Look(Mode::Battle) => tr("Always shown: the program's own look for Battle maps."),
        Need::Paper => tr("Always shown: the program's own papers."),
    }
}

/// What a map lacks for want of a package, and how much of it shows that.
pub(super) fn lacks_text(lacks: &Lacks) -> String {
    let uses = trf("This map uses the package “{name}”, which is not here.", &[("name", &lacks.name())]);
    std::iter::once(uses).chain(shows_that(lacks.symbols, lacks.names, lacks.border)).collect::<Vec<_>>().join(" ")
}

/// Where a package that a map lacks can be fetched from.
fn offered_text(wanted: &Wanted) -> String {
    match wanted {
        Wanted::Offer(Place::Theirs(address), _) | Wanted::Link { typed: address, .. } => trf("It is offered at {address}.", &[("address", address.text())]),
        Wanted::Offer(Place::Ours, _) => tr("It is in FantasyMapCraft's own list.").to_owned(),
    }
}

/// How much of a map is not as it was made, `symbols` and `names` of it, and whether its title's `border` is not.
fn shows_that(symbols: u64, names: u64, border: bool) -> impl Iterator<Item = String> {
    let symbols = (symbols > 0).then(|| message(&Message::plural("{n} symbol is shown as a box.", "{n} symbols are shown as boxes.", symbols)));
    let names = (names > 0).then(|| message(&Message::plural("{n} name is in plain letters.", "{n} names are in plain letters.", names)));
    let border = border.then(|| tr("Its title box has a border of the program's own.").to_owned());
    symbols.into_iter().chain(names).chain(border)
}

impl Editor {
    /// What the open map lacks for want of packages, above the status line until the person sees to it or lets it be.
    pub(super) fn lacking_note_ui(&mut self, ui: &mut Ui) {
        if self.panels_hidden || self.screen_shown() {
            return;
        }
        let lacking = self.lacking_to_tell();
        let mut offered = if let [one] = &lacking[..] { self.offered_for(one).filter(|_| self.may_download()) } else { None };
        let text = match (&lacking[..], &offered) {
            ([one], Some(wanted)) => [lacks_text(one), offered_text(wanted)].join(" "),
            (all, _) => match all {
                [] => return,
                [one] => [lacks_text(one), tr("Ask whoever gave you the map for its file (.fmpack).").to_owned()].join(" "),
                several => {
                    let uses = trn("This map uses {n} package that is not here.", "This map uses {n} packages that are not here.", several.len() as u64);
                    let (symbols, names) = several.iter().fold((0u64, 0u64), |(s, n), l| (s.saturating_add(l.symbols), n.saturating_add(l.names)));
                    let ask = tr("Ask whoever gave you the map for their files (.fmpack).").to_owned();
                    std::iter::once(uses).chain(shows_that(symbols, names, several.iter().any(|l| l.border))).chain([ask]).collect::<Vec<_>>().join(" ")
                }
            },
        };
        let one = lacking.len() == 1;
        let t = Tokens::get(ui.ctx());
        let frame = egui::Frame::new().fill(t.card).inner_margin(egui::Margin::symmetric(8, 6)).stroke(egui::Stroke::new(1.0, t.card_border));
        let (mut add, mut get) = (false, false);
        egui::Panel::bottom("lacking-note").resizable(false).frame(frame).show(ui, |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(tr("Not now")).on_hover_text(tr("The map stays as it is, and keeps what it names.")).clicked() {
                    self.let_it_lack();
                }
                if one {
                    add = ui.button(tr("Add its file…")).clicked();
                    get = offered.is_some() && ui.button(tr("Download")).clicked();
                } else if ui.button(tr("See which…")).clicked() {
                    self.open_packages();
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let r = ui.add(egui::Label::new(&text).wrap());
                    ui.ctx().accesskit_node_builder(r.id, |n| n.set_live(egui::accesskit::Live::Polite));
                });
            });
        });
        if add {
            self.choose_package(true);
        } else if let Some(wanted) = offered.take_if(|_| get) {
            self.get_what_is_lacking(&ui.ctx().clone(), wanted);
        }
    }

    pub(super) fn packages_width(ui: &Ui) -> f32 {
        (WIDE * ui.text_style_height(&egui::TextStyle::Body)).min(ui.ctx().content_rect().width() - 64.0)
    }

    /// Below a list of symbols, looks, papers or title borders: the way to the packages, and the names of those that this very list is without, as they are not
    /// ticked.
    pub(super) fn way_to_packages(&mut self, ui: &mut Ui, t: &Tokens, without: &[String]) {
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if !without.is_empty() {
                ui.label(RichText::new(trf("Not shown here: {names}.", &[("names", &without.join(", "))])).color(t.text_dim).small());
            }
            self.packages_button(ui);
        });
    }

    pub(super) fn packages_button(&mut self, ui: &mut Ui) {
        if ui.button(tr("Asset packages…")).on_hover_text(tr("More symbols, papers, looks and title borders, and which of them are shown here.")).clicked() {
            self.open_packages();
        }
    }

    /// Every package there is as its card: the program's own first.
    fn package_cards(&self) -> Vec<Card> {
        let packs = own_packs();
        let listed = &self.packages.listed;
        let ours = OURS.iter().filter_map(|id| packs.iter().find(|p| p.manifest().id.as_str() == *id)).map(|p| Card {
            key: p.key(),
            ours: true,
            name: tr_text(&p.manifest().name),
            called: tr_text(&p.manifest().name),
            shown: !listed.hidden.contains(&p.manifest().id),
            pack: Some(Arc::clone(p)),
            trouble: None,
        });
        let theirs = listed.packs.iter().map(|p| Card {
            key: p.key.clone(),
            ours: false,
            name: p.pack().map_or_else(|| crate::i18n::package_name(p.key.id.as_str()), |pack| pack.manifest().name.clone()),
            called: String::new(),
            shown: p.shown,
            pack: p.pack().cloned(),
            trouble: trouble(&p.found),
        });
        let mut all: Vec<Card> = ours.chain(theirs).collect();
        let names: Vec<String> = all.iter().map(|c| c.name.clone()).collect();
        for card in all.iter_mut().filter(|c| !c.ours) {
            card.called = if names.iter().filter(|n| **n == card.name).count() > 1 {
                trf("{name}, version {n}", &[("name", &card.name), ("n", &card.key.version.to_string())])
            } else {
                card.name.clone()
            };
        }
        all
    }

    pub(super) fn packages_window(&mut self, ui: &mut Ui) {
        let t = Tokens::get(ui.ctx());
        let adding = self.packages.adding.is_some();
        let refused = self.packages.adding.as_ref().is_some_and(|a| a.refused.is_some());
        let title = if refused {
            tr("Not added")
        } else if adding {
            tr("Add a package")
        } else {
            tr("Asset packages")
        };
        let told = self.packages.adding.as_ref().map(|adding| self.package_told(adding).all().join("\n"));
        ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
            n.set_role(egui::accesskit::Role::Dialog);
            n.set_label(title);
            n.set_modal();
            // Read out as the dialog opens, before its buttons.
            if let Some(told) = told {
                n.set_description(told);
            }
        });
        ui.heading(title);
        ui.add_space(QUESTION_TITLE_GAP - ui.spacing().item_spacing.y);
        let mut w = std::mem::take(&mut self.packages_window);
        let choose = if adding { self.package_to_add(ui, &t, &mut w) } else { self.packages_there(ui, &t, &mut w).then_some(false) };
        self.packages_window = w;
        if let Some(for_map) = choose {
            self.choose_package(for_map);
        }
    }

    /// The packages there are; whether a file is to be chosen.
    fn packages_there(&mut self, ui: &mut Ui, t: &Tokens, w: &mut Window) -> bool {
        let mut choose = false;
        let cards = self.package_cards();
        let here = trf("Installed ({n})", &[("n", &cards.len().to_string())]);
        let focus = std::mem::take(&mut w.refocus);
        ui.horizontal_wrapped(|ui| {
            ui.scope(|ui| {
                let parts = [(Part::Installed, here.as_str()), (Part::ToDownload, tr("To download"))];
                ui.set_max_width((ui.available_width() * 0.42).max(super::controls_width(ui, &parts.map(|p| p.1))));
                form::strip(ui, t, ("Packages", "packages"), None, &parts, &mut w.part, focus);
            });
            if w.part == Part::Installed || self.may_download() && self.has_offers() {
                ui.add_space(16.0);
                ui.label(tr("Containing"));
                let what = [
                    (What::All, tr("anything")),
                    (What::Symbols, tr("symbols")),
                    (What::Papers, tr("papers")),
                    (What::Looks, tr("looks")),
                    (What::Borders, tr("title borders")),
                ];
                narrowed(ui, "packages-what", tr("Containing"), &what, &mut w.what);
                let maps = [
                    (None, tr("every kind of map")),
                    (Some(MapKind::World), tr("World maps")),
                    (Some(MapKind::City), tr("City maps")),
                    (Some(MapKind::Battle), tr("Battle maps")),
                ];
                // Its word stays with it.
                let wide = super::text_width(ui, tr("for")) + narrowed_width(ui, &maps) + 3.0 * ui.spacing().item_spacing.x;
                if ui.available_size_before_wrap().x < wide {
                    ui.end_row();
                }
                // In line with each other in a row of their own too.
                ui.horizontal(|ui| {
                    ui.label(tr("for"));
                    narrowed(ui, "packages-maps", tr("for"), &maps, &mut w.maps);
                });
            }
        });
        if w.part != Part::ToDownload {
            w.opened = false;
        } else if !std::mem::replace(&mut w.opened, true) {
            self.look_for_downloads(&ui.ctx().clone());
        }
        ui.add_space(6.0);
        // With a line for what was done last.
        let room = (ui.ctx().content_rect().height() - 10.0 * ui.spacing().interact_size.y - w.transfer).max(100.0);
        let top = ui.cursor().top();
        match w.part {
            Part::Installed => {
                let mut area = egui::ScrollArea::vertical().max_height(room).min_scrolled_height(room).auto_shrink([false, true]);
                if std::mem::take(&mut w.entered) && !self.lacking().is_empty() {
                    area = area.vertical_scroll_offset(0.0);
                }
                area.show(ui, |ui| {
                    // Beside the bar it scrolls by, not under it.
                    ui.set_max_width(ui.available_width() - 10.0);
                    for lacks in self.lacking() {
                        let offered = self.offered_for(&lacks);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(lacks_text(&lacks)).strong());
                            if let Some(wanted) = offered {
                                ui.label(offered_text(&wanted));
                                let r = ui.button(tr("Download"));
                                ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(trf("Download {name}", &[("name", &lacks.name())])));
                                if r.clicked() {
                                    w.show_downloads();
                                    self.download(&ui.ctx().clone(), wanted, true);
                                }
                            }
                        });
                    }
                    if self.lacking().iter().any(|l| self.offered_for(l).is_none()) {
                        ui.label(tr("Ask whoever gave you the map for what is missing (.fmpack)."));
                        ui.add_space(6.0);
                    }
                    let about = tr("Ticked packages are offered in Symbols, Paper and Look. Unticking one removes nothing, and your maps look the same.");
                    ui.label(RichText::new(about).color(t.text_dim));
                    let mut any = false;
                    for (ours, heading) in [(true, tr("Came with the program")), (false, tr("Added by you"))] {
                        let fit: Vec<&Card> = cards.iter().filter(|card| card.ours == ours && w.fits(card)).collect();
                        if !fit.is_empty() {
                            any = true;
                            ui.add_space(6.0);
                            ui.label(RichText::new(heading).strong());
                            ui.add_space(2.0);
                        }
                        for card in fit {
                            self.package_card(ui, t, w, card);
                        }
                    }
                    if !any {
                        ui.add_space(6.0);
                        ui.label(RichText::new(tr("No package here has that.")).color(t.text_dim));
                    }
                });
            }
            Part::ToDownload => {
                egui::ScrollArea::vertical().id_salt("to download").max_height(room).min_scrolled_height(room).auto_shrink([false, true]).show(ui, |ui| {
                    ui.set_max_width(ui.available_width() - 10.0);
                    self.downloads_ui(ui, t, w);
                });
            }
        }
        // As high in either part, so nothing moves from one to the other.
        ui.add_space((room - (ui.cursor().top() - top)).max(0.0) + 4.0);
        let above = ui.cursor().top();
        self.transfer_ui(ui, t, w);
        let high = ui.cursor().top() - above;
        if (high - w.transfer).abs() > 0.5 {
            w.transfer = high;
            ui.ctx().request_repaint();
        }
        let (told, bad) = self.packages.told.clone().unwrap_or_default();
        let r = ui.add(egui::Label::new(RichText::new(told).color(if bad { t.danger } else { t.text })).truncate());
        ui.ctx().accesskit_node_builder(r.id, |n| n.set_live(egui::accesskit::Live::Polite));
        ui.add_space(4.0);
        let mut close = ui.input(|i| i.key_pressed(Key::Escape));
        ui.horizontal(|ui| {
            match self.packages.without.clone() {
                None => {
                    choose = ui.button(tr("Add a package…")).on_hover_text(tr("From its file (.fmpack).")).clicked();
                    ui.label(RichText::new(tr("or drop its file here (.fmpack)")).color(t.text_dim));
                }
                Some(why) => drop(ui.label(RichText::new(why).color(t.text_dim))),
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| close |= ui.button(tr("Close")).clicked());
        });
        if close && w.removing.take().is_none() {
            self.prompt = None;
            self.focus.get_or_insert(crate::app::Focus::Canvas);
        }
        choose
    }

    fn package_card(&mut self, ui: &mut Ui, t: &Tokens, w: &mut Window, card: &Card) {
        let acts = ACTS * ui.text_style_height(&egui::TextStyle::Body);
        let arrived = w.to.take_if(|to| *to == card.key).is_some();
        framed(ui, t, |ui| {
            ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                n.set_role(egui::accesskit::Role::Group);
                n.set_label(card.called.as_str());
            });
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width((ui.available_width() - acts - 8.0).max(120.0));
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(&card.name).strong());
                        if let Some(by) = card.pack.as_ref().and_then(|p| by(p)) {
                            ui.label(RichText::new(by).color(t.text_dim));
                        }
                    });
                    let version = trf("version {n}", &[("n", &card.key.version.to_string())]);
                    let line = match &card.pack {
                        Some(p) => [for_maps(&p.manifest().modes), has(counts(p)), licence(&p.manifest().licence), version].join(" · "),
                        None => version,
                    };
                    ui.label(RichText::new(line).color(t.text_dim).small());
                    if let Some(why) = &card.trouble {
                        ui.label(RichText::new(why).color(t.danger));
                    }
                    if let Some(why) = self.offered_no_more(card.key.id.as_str(), card.key.version).filter(|_| !card.ours) {
                        ui.label(trf("FantasyMapCraft's list offers it no more: “{why}”. Your maps are as they were.", &[("why", &why)]));
                    }
                    if let Some(pack) = &card.pack {
                        ui.add_space(2.0);
                        let fit = ((ui.available_width() / (card_side(ui, pack) + APART)) as usize).clamp(1, DRAWINGS);
                        drawings(ui, w, pack, DRAWINGS, fit);
                    }
                });
                ui.vertical(|ui| {
                    if card.ours || card.pack.is_some() {
                        let need = if card.ours { needed_for(&self.packages.listed, card.key.id.as_str()) } else { None };
                        // One that stays is reached and read like the others, and says why when it is pressed.
                        let stays = need.filter(|_| card.shown);
                        let mut on = card.shown;
                        let ink = if stays.is_some() { t.text_dim } else { t.text };
                        let r = ui.add(egui::Checkbox::new(&mut on, RichText::new(tr("Show")).color(ink)));
                        ui.ctx().accesskit_node_builder(r.id, |n| {
                            n.set_label(trf("Show, {name}", &[("name", &card.called)]));
                            if let Some(need) = stays {
                                n.set_description(why_it_stays(need));
                                n.set_toggled(egui::accesskit::Toggled::True);
                                n.set_read_only();
                            }
                        });
                        if arrived {
                            r.request_focus();
                            r.scroll_to_me(Some(egui::Align::Center));
                        }
                        match stays {
                            Some(need) if r.changed() => self.tell_of_packages(why_it_stays(need).to_owned(), false),
                            None if r.changed() => self.show_package(&card.key, card.ours, &card.called, on),
                            _ => {}
                        }
                        if let Some(need) = stays {
                            ui.label(RichText::new(why_it_stays(need)).color(t.text_dim).small());
                        }
                    }
                    if card.ours {
                        return;
                    }
                    let r = ui.add_enabled(w.removing.as_ref() != Some(&card.key), egui::Button::new(tr("Remove…")));
                    ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(trf("Remove… {name}", &[("name", &card.called)])));
                    if r.clicked() {
                        (w.removing, w.asking) = (Some(card.key.clone()), true);
                    }
                });
            });
            if w.removing.as_ref() == Some(&card.key) {
                self.remove_question(ui, t, w, card);
            }
        });
    }

    /// Whether the package of `card` is to go: asked on its card.
    fn remove_question(&mut self, ui: &mut Ui, t: &Tokens, w: &mut Window, card: &Card) {
        ui.separator();
        let asked = ui.scope(|ui| {
            let text = "Remove {name}? No map is changed, but what is of it is not shown until you add its file again.";
            ui.label(trf(text, &[("name", &card.called)]));
            ui.horizontal(|ui| {
                let keep = ui.button(tr("Keep"));
                if w.asking {
                    keep.request_focus();
                }
                if keep.clicked() {
                    w.removing = None;
                }
                if ui.button(RichText::new(tr("Remove")).color(t.danger)).clicked() {
                    w.removing = None;
                    self.ask_packages(Ask::Remove(card.key.clone(), card.called.clone()));
                }
            });
            ui.add_space(6.0);
        });
        if std::mem::take(&mut w.asking) {
            // To the end of its card, and a little below.
            ui.scroll_to_rect(asked.response.rect.expand2(Vec2::new(0.0, 20.0)), None);
        }
    }

    /// What is told of a package before it is taken: what it is and where from, what is asked, and what it says of itself.
    fn package_told(&self, adding: &Adding) -> Told {
        let only = |first: Vec<String>| Told { first, ..Told::default() };
        if let Some(refused) = &adding.refused {
            return only(match refused {
                Refusal::NoPackage => {
                    let text = "“{file}” is not a FantasyMapCraft package, or it is damaged. Ask whoever gave it to you to send it again.";
                    vec![trf(text, &[("file", &adding.file)])]
                }
                Refusal::Why(why) => vec![trf("“{file}” was not added.", &[("file", &adding.file)]), why.clone()],
            });
        }
        let Some(what) = &adding.what else { return only(vec![trf("Reading {file}…", &[("file", &adding.file)])]) };
        let pack = &what.pack;
        let mut first = vec![pack.manifest().name.clone(), holds(pack)];
        first.push(match &adding.from {
            Some(From::Address(address)) => trf("From {address}. Nobody has checked it, or what it says about itself.", &[("address", address)]),
            Some(From::Ours) => tr("From FantasyMapCraft's own list. It was looked at before it was listed there.").to_owned(),
            None => trf("From the file “{file}”. Nobody has checked it, or what it says about itself.", &[("file", &adding.file)]),
        });
        let mut last = Vec::new();
        if let Some(about) = pack.about() {
            last.push(tr("What the file says about itself:").to_owned());
            last.push(trf("Made by: {who}", &[("who", &about.authors.join(", "))]));
            if takes_our_name(&about.authors) {
                last.push(tr("It did not come with the program.").to_owned());
            }
            last.push(made(about.made).to_owned());
            last.extend(about.note.as_ref().map(|note| trf("“{note}”", &[("note", note)])));
            last.push(trf("Licence: {licence}", &[("licence", &licence(&pack.manifest().licence))]));
        }
        if what.here {
            first.push(tr("This very package is here already.").to_owned());
            return Told { first, asked: None, last };
        }
        first.push(tr("You can remove it again. A package holds drawings, papers and looks. It can't run programs.").to_owned());
        first.extend(self.other_versions(what));
        first.extend(self.not_what_is_missing(adding));
        // Whether another version is to do for maps that are made with one that is not here: one the person has, or the open map's.
        let key = pack.key();
        let asked = if what.others.iter().any(|o| o.version != key.version) {
            Some(tr("If a map needs your version and it is missing, may this one be used instead?"))
        } else if self.lacking().iter().any(|l| l.pack == key.id.as_str() && l.version.is_some_and(|v| v != key.version)) {
            Some(tr("May this one be used instead, for this map and others made with that version?"))
        } else {
            None
        };
        Told { first, asked, last }
    }

    /// What there is to know of the other versions of a package that are here, a line each.
    fn other_versions(&self, what: &Considered) -> Vec<String> {
        let (id, new) = (&what.pack.manifest().id, what.pack.manifest().version);
        let mut all = Vec::new();
        for other in &what.others {
            let listed = self.packages.listed.packs.iter().filter(|p| p.key.id == *id && p.key.version == other.version);
            let name = listed.filter_map(|p| p.pack()).map(|p| p.manifest().name.clone()).next().unwrap_or_else(|| what.pack.manifest().name.clone());
            let of = [("name", name), ("a", other.version.to_string()), ("b", new.to_string())];
            let of: Vec<(&str, &str)> = of.iter().map(|(k, v)| (*k, v.as_str())).collect();
            if other.version == new {
                all.push(trf("You already have a package called {name}, version {a}. This file says it is that very version, and has other contents. Each is used only for the maps that were made with it.", &of));
                continue;
            }
            all.push(trf("You already have a package called {name}, version {a}. This file says it is version {b} of it.", &of));
            let added = what.pack.symbols().count().saturating_sub(other.same + other.in_place);
            let left = other.drawings.saturating_sub(other.same + other.in_place);
            let count = [("n", other.same.to_string()), ("m", other.in_place.to_string()), ("k", added.to_string()), ("left", left.to_string())];
            let count: Vec<(&str, &str)> = count.iter().map(|(k, v)| (*k, v.as_str())).collect();
            let text = if left > 0 {
                "What it says of its drawings: {n} as in yours, {m} changed, {k} new, and {left} of yours not named."
            } else {
                "What it says of its drawings: {n} as in yours, {m} changed, {k} new."
            };
            all.push(trf(text, &count));
        }
        all
    }

    /// Where a file was chosen for what the map lacks and is something else: that, and what the map needs.
    fn not_what_is_missing(&self, adding: &Adding) -> Option<String> {
        let what = adding.what.as_ref()?;
        let (key, lacking) = (what.pack.key(), self.lacking());
        if lacking.iter().any(|l| l.is(&key)) {
            return None;
        }
        if let Some(needed) = lacking.iter().find(|l| l.pack == key.id.as_str()) {
            let version = needed.version.map_or_else(String::new, |v| v.to_string());
            let (of, same) = ([("a", version.as_str()), ("b", &key.version.to_string())], needed.version == Some(key.version));
            return Some(if same {
                tr("This map needs another file: one of this name and version, with other contents.").to_owned()
            } else {
                trf("This map needs version {a} of it, and this is version {b}.", &of)
            });
        }
        let needed = lacking.iter().map(|l| format!("“{}”", l.name())).collect::<Vec<_>>().join(", ");
        (adding.for_map && !needed.is_empty()).then(|| trf("This is not what this map needs, which is {names}.", &[("names", &needed)]))
    }

    /// The card of a package before it is taken; whether another file is to be chosen, and that for what the map lacks.
    fn package_to_add(&mut self, ui: &mut Ui, t: &Tokens, w: &mut Window) -> Option<bool> {
        let mut adding = self.packages.adding.take()?;
        let told = self.package_told(&adding);
        let mut cancel = ui.input(|i| i.key_pressed(Key::Escape));
        let asks = told.asked.is_some();
        let ready = adding.refused.is_none() && adding.what.as_ref().is_some_and(|c| !c.here);
        let line = ui.spacing().interact_size.y;
        let room = (ui.ctx().content_rect().height() - 6.0 * line).max(160.0);
        if adding.what.is_none() {
            w.asked = None;
        }
        // Where not all of it is in sight at once its buttons are at its end, so that nobody adds what they have not seen the question of.
        let whole = !ready || w.asked.is_some_and(|high| high + 2.0 * line <= room);
        let high = if whole { room - 2.0 * line } else { room };
        let (mut add, mut another) = (false, false);
        // Once it is known where its buttons are.
        let mut focus = adding.refused.is_some() || adding.what.is_some() && (!ready || w.asked.is_some());
        focus = focus && std::mem::take(&mut w.refocus);
        let mut buttons = |ui: &mut Ui| {
            ui.add_space(QUESTION_TITLE_GAP);
            ui.horizontal(|ui| {
                if ready {
                    add = ui.add(egui::Button::new(RichText::new(tr("Add")).color(t.on_accent).strong()).fill(t.accent)).clicked();
                }
                // The keyboard is not on Add, so that Enter takes nothing in that was not read.
                let first = if adding.refused.is_some() && adding.from.is_none() {
                    let r = ui.button(tr("Choose another file…"));
                    another = r.clicked();
                    Some(r)
                } else {
                    None
                };
                let waits = adding.refused.is_none() && adding.what.is_none();
                let r = ui.button(if ready || waits { tr("Cancel") } else { tr("Close") });
                cancel |= r.clicked();
                if focus && whole {
                    first.unwrap_or(r).request_focus();
                }
            });
        };
        // As high as it needs from the start: a window that grows frame by frame takes its buttons from under the pointer.
        let text = egui::ScrollArea::vertical().max_height(high).min_scrolled_height(high).auto_shrink([false, true]).show(ui, |ui| {
            ui.set_max_width(ui.available_width() - 10.0);
            let top = ui.cursor().top();
            let what = adding.what.as_ref().filter(|_| adding.refused.is_none());
            for (i, line) in told.first.iter().enumerate() {
                if i == 0 {
                    let r = ui.add(egui::Label::new(RichText::new(line).strong()).sense(egui::Sense::focusable_noninteractive()));
                    // Its buttons are far below: it is read from its beginning.
                    if focus && !whole {
                        r.request_focus();
                    }
                } else {
                    ui.label(line);
                }
                // The drawings with what is in it.
                if let Some(what) = what.filter(|_| i == 1) {
                    ui.label(RichText::new(trf("version {n}", &[("n", &what.pack.manifest().version.to_string())])).color(t.text_dim).small());
                    let fit = ((ui.available_width() / (side(ui) + APART)) as usize).clamp(1, 12);
                    drawings(ui, w, &what.pack, SHEET, fit);
                    ui.add_space(4.0);
                }
            }
            if what.is_none() && adding.refused.is_none() {
                ui.spinner();
            }
            if let Some(question) = told.asked {
                ui.add_space(4.0);
                ui.label(RichText::new(question).strong());
                ui.scope(|ui| {
                    ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                        n.set_role(egui::accesskit::Role::RadioGroup);
                        n.set_label(question);
                    });
                    ui.radio_value(&mut adding.instead, true, tr("Yes, use this one instead"));
                    ui.radio_value(&mut adding.instead, false, tr("No, keep them apart"));
                });
                ui.label(RichText::new(tr("Not sure? Choose No.")).color(t.text_dim));
            }
            ui.add_space(4.0);
            for (i, line) in told.last.iter().enumerate() {
                ui.label(if i == 0 { RichText::new(line).strong() } else { RichText::new(line) });
            }
            let high = ui.cursor().top() - top;
            if !whole {
                buttons(ui);
            }
            high
        });
        if whole {
            buttons(ui);
        }
        if ready && w.asked.is_none_or(|before| (before - text.inner).abs() > 0.5) {
            w.asked = Some(text.inner);
            ui.ctx().request_repaint();
        }
        if add && !self.packages.working() {
            let name = adding.what.as_ref().map_or_else(|| adding.file.clone(), |c| c.pack.manifest().name.clone());
            self.ask_packages(Ask::Add { bytes: Arc::clone(&adding.bytes), stands_in: asks && adding.instead, name });
        }
        let for_map = adding.for_map;
        if cancel || another {
            w.refocus = true;
        } else {
            self.packages.adding = Some(adding);
        }
        another.then_some(for_map)
    }
}

/// What is told of a package before it is taken, a line each.
#[derive(Default)]
struct Told {
    /// What it is, where from, and what there is to know before it is added.
    first: Vec<String>,
    /// The question whether it may be used in another version's place.
    asked: Option<&'static str>,
    /// What it says about itself.
    last: Vec<String>,
}

impl Told {
    /// All of it as it is read out.
    fn all(self) -> Vec<String> {
        self.first.into_iter().chain(self.asked.map(str::to_owned)).chain(self.last).collect()
    }
}

/// Who made it, by its own word; nothing for the program's own.
fn by(pack: &Pack) -> Option<String> {
    let about = pack.about()?;
    Some(trf("says it is made by {who}", &[("who", &about.authors.join(", "))]))
}

/// How wide [`narrowed`]'s box is.
fn narrowed_width<T>(ui: &Ui, choices: &[(T, &'static str)]) -> f32 {
    choices.iter().map(|c| super::text_width(ui, c.1)).fold(0.0, f32::max) + 2.0 * ui.spacing().icon_width
}

/// A list of `choices` to narrow the cards by.
fn narrowed<T: Copy + PartialEq>(ui: &mut Ui, id: &str, named: &str, choices: &[(T, &'static str)], now: &mut T) {
    let shown = choices.iter().find(|c| c.0 == *now).map_or("", |c| c.1);
    let wide = narrowed_width(ui, choices);
    let r = egui::ComboBox::from_id_salt(id).selected_text(shown).width(wide).show_ui(ui, |ui| {
        for (choice, name) in choices {
            ui.selectable_value(now, *choice, *name);
        }
    });
    ui.ctx().accesskit_node_builder(r.response.id, |n| n.set_label(named));
}

/// `ui` on a card of its own.
pub(super) fn framed(ui: &mut Ui, t: &Tokens, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new().fill(t.card).stroke(egui::Stroke::new(1.0, t.card_border)).corner_radius(t.r()).inner_margin(10.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
    ui.add_space(4.0);
}

/// How large a drawing is shown: smaller where the window is low, as with large text.
pub(super) fn side(ui: &Ui) -> f32 {
    if ui.ctx().content_rect().height() < 600.0 { DRAWING * 0.65 } else { DRAWING }
}

/// Borders have fine ornament: give their card's drawings more room, within its width.
fn card_side(ui: &Ui, pack: &Pack) -> f32 {
    let factor = if pack.borders().next().is_some() { 2.0 } else { 1.0 };
    (side(ui) * factor).min((ui.available_width() - APART).max(1.0))
}

/// The drawings of `pack`, up to `most` in rows of `row`, once they are in sight.
pub(super) fn drawings(ui: &mut Ui, w: &mut Window, pack: &Arc<Pack>, most: usize, row: usize) {
    let side = card_side(ui, pack);
    let fit = ((ui.available_width() / (side + APART)) as usize).max(1);
    let row = row.max(1).min(fit);
    let there = pack.symbols().count() + pack.papers().count() + pack.borders().count();
    let rows = if most > DRAWINGS { most.min(there).div_ceil(row).max(1) } else { 1 };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(row as f32 * (side + APART), rows as f32 * (side + APART)), egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let ctx = ui.ctx().clone();
    // On the ground of its own look, as Symbols and Look have them: ink is not seen on a dark card.
    let Colour([r, g, b, _]) = ground(pack);
    for (i, picture) in w.pictures(&ctx, pack, most.min(row * rows)).iter().enumerate() {
        let at = rect.min + Vec2::new((i % row) as f32, (i / row) as f32) * (side + APART);
        let whole = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::new(1.0, 1.0));
        let at = egui::Rect::from_min_size(at, Vec2::splat(side));
        ui.painter().rect_filled(at, 3.0, Color32::from_rgb(r, g, b));
        ui.painter().image(picture.id(), at, whole, Color32::WHITE);
    }
}

/// What the drawings of `pack` are shown on.
fn ground(pack: &Arc<Pack>) -> Colour {
    pack.looks()
        .next()
        .map_or(GROUND, |look| fantasymapcraft_derive::ground_colour(std::slice::from_ref(pack), look, &Default::default(), fantasymapcraft_pack::Role::Ground))
}

/// Drawings of `pack` side by side, each a square of `px` pixels on its ground: the little picture of it in a list.
pub fn strip(pack: &Arc<Pack>, px: u32) -> Option<Pixels> {
    let made: Vec<Pixels> = some_of(pack, DRAWINGS).iter().filter_map(|one| draw_one(pack, one, px, &CancelToken::new())).collect();
    let each = px as usize;
    let wide = Some(made.len() * each).filter(|wide| *wide > 0)?;
    let Colour([r, g, b, _]) = ground(pack);
    let mut all = [r, g, b, 0xff].repeat(wide * each);
    for (n, one) in made.iter().enumerate() {
        let (w, h) = (one.width() as usize, one.height() as usize);
        for y in 0..h.min(each) {
            for x in 0..w.min(each) {
                let to = (y * wide + n * each + x) * 4;
                if let (Some(over), Some(under)) = (one.rgba().get((y * w + x) * 4..).and_then(|p| p.first_chunk::<4>()), all.get_mut(to..to + 3)) {
                    // Its colours are multiplied by how much of them there is.
                    for (under, over_one) in under.iter_mut().zip(over) {
                        *under = over_one.saturating_add((u16::from(*under) * (255 - u16::from(over[3])) / 255) as u8);
                    }
                }
            }
        }
    }
    Pixels::new(u32::try_from(wide).ok()?, px, all).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn border_cards_give_their_drawings_more_room_and_fit_a_narrow_card() {
        let plain = Arc::new(fantasymapcraft_testkit::test_pack::file(1).unwrap().1);
        let borders = Arc::new(fantasymapcraft_testkit::test_pack::file(2).unwrap().1);
        let height = |pack: &Arc<Pack>, width: f32| {
            let ctx = egui::Context::default();
            let mut height = 0.0;
            let mut output = ctx.run_ui(Default::default(), |ui| {
                ui.set_width(width);
                let before = ui.cursor().min.y;
                drawings(ui, &mut Window::default(), pack, 1, 1);
                height = ui.cursor().min.y - before;
            });
            output.textures_delta.clear();
            height
        };
        assert!(height(&borders, 300.0) > height(&plain, 300.0));
        assert!(height(&borders, 70.0) < height(&borders, 300.0));
    }
}
