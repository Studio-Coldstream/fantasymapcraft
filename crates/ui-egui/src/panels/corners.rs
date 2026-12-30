//! What stands at a frame's corners, chosen in the Scale bar and frame sheet by one row of pictures (D332): none, then each corner
//! ornament the Symbols panel shows for this map, by the same drawing and name. The packs' drawings are drawn once on the map's
//! ground on a background [`Worker`], as the Look sheet's are.
//!
//! One picture stands for all the leaves, which are much alike: a frame given them has the drawing shown (`corner_seed`), and one that
//! names another keeps it and has them marked. The stepped ones differ as kinds do ([`one_by_one`]), so each of those whose lines go with
//! the frame's has a picture of its own, the first by the name Symbols has for them, the others by that and a number; a frame of another
//! style is given its own by `finish.frame`. A kind no pack this map draws from has is not shown, but where the map names one of it.
//!
//! The row is one group of radio buttons: Tab goes from one to the next as everywhere on the sheet, and so do the arrow keys; Space or
//! Enter chooses. The chosen one has a tick.

use std::sync::Arc;

use egui::{Context, RichText, TextureHandle, TextureOptions, Ui};
use fantasymapcraft_derive::{CancelToken, ground_colour};
use fantasymapcraft_doc::{FrameCorners, FrameStyle, LookOverrides, Map, PackRef};
use fantasymapcraft_pack::{ItemId, Look, Pack, Role};
use fantasymapcraft_tools::finish::CornerKind;
use fantasymapcraft_tools::symbol_list::{corner_drawings, corner_shown};
use serde_json::{Value, json};

use super::library::{CacheKey, RenderedBatch, mode_of, render_batch_at, slot_label};
use crate::i18n::{tr, trf};
use crate::jobs::Worker;
use crate::theme::Tokens;

/// Whether each drawing of `kind` is a choice of its own.
fn one_by_one(kind: CornerKind) -> bool {
    kind == CornerKind::Stepped
}

/// How many pictures stand side by side.
const ACROSS: usize = 4;

/// How large a picture is at least and at most, in points: between them, [`ACROSS`] fill the sheet's width.
const SIZE: std::ops::RangeInclusive<f32> = 52.0..=96.0;

/// How many pixels a whole drawing is drawn on, a side.
const DRAWN_PX: u32 = 192;

/// How far a picture lies inside its button, in points.
const MARGIN: f32 = 4.0;

/// The tick of the chosen picture, in the upper right corner of its button `rect`, where its drawing is not.
fn tick(ui: &Ui, rect: egui::Rect, t: &Tokens) {
    let r = 9.0;
    let c = rect.right_top() + egui::vec2(-r - 1.0, r + 1.0);
    ui.painter().circle(c, r, t.accent, egui::Stroke::new(1.5, t.on_accent));
    let line = [(-0.5, 0.05), (-0.12, 0.42), (0.5, -0.35)].map(|(x, y)| c + r * egui::vec2(x, y));
    ui.painter().add(egui::Shape::line(line.to_vec(), egui::Stroke::new(2.0, t.on_accent)));
}

/// The picture of no ornament in `rect`: a frame's line alone, on the map's ground.
fn plain(ui: &Ui, rect: egui::Rect, ground: Option<[u8; 4]>, t: &Tokens) {
    let paper = ground.map_or(t.card, |[r, g, b, _]| egui::Color32::from_rgb(r, g, b));
    // The darker or the lighter of the panel's two, whichever is seen on it.
    let light = |c: egui::Color32| 2 * u32::from(c.r()) + 5 * u32::from(c.g()) + u32::from(c.b());
    let ink = if light(paper).abs_diff(light(t.text)) > light(paper).abs_diff(light(t.card)) { t.text } else { t.card };
    ui.painter().rect_filled(rect, 0.0, paper);
    let at = |x: f32, y: f32| rect.min + rect.size() * egui::vec2(x, y);
    // As the packs' drawings are: the lower left corner.
    ui.painter().add(egui::Shape::line(vec![at(0.06, 0.11), at(0.06, 0.94), at(0.89, 0.94)], egui::Stroke::new(1.5, ink)));
}

/// What the row offers.
enum Choice {
    /// No ornament.
    None,
    /// What the map names and is not among the drawings there are, by its slot's name.
    Named(String),
    /// A drawing there is, by its place among them, of a kind.
    Of(CornerKind, usize),
}

/// A drawing of a slot of corners that is shown, which of the slot's it is, from 0, and the seed that picks it.
struct Drawing {
    slot: &'static str,
    item: ItemId,
    nth: usize,
    seed: u64,
}

/// The slots of the kinds' drawings, each once.
fn slots() -> Vec<&'static str> {
    let mut all: Vec<&'static str> = CornerKind::ALL.into_iter().flat_map(|kind| FrameStyle::ALL.map(|style| kind.slot(style))).collect();
    all.dedup();
    all
}

/// The drawings there are for a frame's corners, and their pictures, for the packs, the look and the colours they are of.
#[derive(Default)]
pub(crate) struct CornerPictures {
    key: Option<(CacheKey, Vec<PackRef>)>,
    /// Those of each slot there are drawings of, for frames of every style.
    drawings: Vec<Drawing>,
    worker: Option<Worker<RenderedBatch>>,
    /// Each drawing's, as far as it could be drawn.
    pictures: Vec<Option<TextureHandle>>,
}

impl CornerPictures {
    /// Follows what `map` in `look` draws from, and takes the pictures once they are drawn.
    fn follow(&mut self, ctx: &Context, map: &Map, packs: &[Arc<Pack>], look: Option<&Look>) {
        let mode = mode_of(map.kind());
        let changes: &LookOverrides = &map.look().overrides;
        let key = (CacheKey::of(mode, packs, look, changes), map.packs().to_vec());
        if self.key.as_ref() != Some(&key) {
            *self = CornerPictures { key: Some(key), ..CornerPictures::default() };
            let mut jobs = Vec::new();
            for slot in slots() {
                let Some((pack, drawings)) = corner_drawings(map, packs, look, slot) else { continue };
                // The first, as the Symbols panel shows it, or each.
                let shown = if CornerKind::of(slot).is_some_and(one_by_one) { drawings.len() } else { 1 };
                for (nth, (item, seed)) in drawings.into_iter().enumerate().take(shown) {
                    jobs.push((item.as_str().to_owned(), pack, item.clone()));
                    self.drawings.push(Drawing { slot, item, nth, seed });
                }
            }
            if !jobs.is_empty() {
                let (packs, look, changes) = (packs.to_vec(), look.cloned(), changes.clone());
                let draw = move |cancel: &CancelToken| render_batch_at(DRAWN_PX, &packs, (look.as_ref(), &changes), mode, &jobs, cancel);
                // Without them the drawings are told by their numbers.
                self.worker = Worker::start_waking("corner pictures", ctx.clone(), draw).ok();
            }
        }
        let Some(done) = self.worker.as_ref().and_then(Worker::poll) else { return };
        self.worker = None;
        let load = |p: fantasymapcraft_derive::Pixels| {
            let size = [p.width(), p.height()].map(|n| usize::try_from(n).unwrap_or(1));
            ctx.load_texture("corner picture", egui::ColorImage::from_rgba_premultiplied(size, p.rgba()), TextureOptions::LINEAR)
        };
        self.pictures = done.map(|batch| batch.into_each().into_iter().map(|p| p.map(load)).collect()).unwrap_or_default();
    }

    /// The bytes its pictures hold, for the session's cache ledger.
    pub(crate) fn bytes(&self) -> u64 {
        let of = |t: &TextureHandle| t.size().iter().fold(4u64, |n, side| n.saturating_mul(*side as u64));
        self.pictures.iter().flatten().map(of).fold(0, u64::saturating_add)
    }

    /// The choice, with the frame's style and its corners as they are, `now`; what `finish.frame` is asked and what is said of it
    /// once one is made.
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        t: &Tokens,
        (map, packs, look): (&Map, &[Arc<Pack>], Option<&Look>),
        (style, now): (Option<FrameStyle>, Option<&FrameCorners>),
    ) -> Option<(Value, String)> {
        self.follow(ui.ctx(), map, packs, look);
        // A frame this version does not know has two lines, as far as it can tell.
        let style = style.unwrap_or(FrameStyle::Double);
        let has = now.and_then(|c| CornerKind::of(c.slot.as_str()));
        let there = |slot: &str| self.drawings.iter().any(|d| d.slot == slot);
        // Each kind by the drawings of its slot: the frame's own slot, though its lines do not go with it, for what is on the map.
        let kinds = CornerKind::ALL.into_iter().flat_map(|kind| {
            let own = now.map(|c| c.slot.as_str()).filter(|slot| has == Some(kind) && there(slot));
            let slot = own.unwrap_or(kind.slot(style));
            self.drawings.iter().enumerate().filter(move |(_, d)| d.slot == slot).map(move |(at, _)| Choice::Of(kind, at))
        });
        // What the map names and no pack here has, or no kind of ours is: marked for what it is, not by another in its place.
        let named = now.map(|c| c.slot.as_str()).filter(|slot| has.is_none() || !there(slot)).map(slot_label);
        let choices: Vec<Choice> = std::iter::once(Choice::None).chain(named.clone().map(Choice::Named)).chain(kinds).collect();
        let shown = now.filter(|_| has.is_some_and(one_by_one)).and_then(|c| corner_shown(map, packs, look, c));
        let ground = look.map(|l| ground_colour(packs, l, &map.look().overrides, Role::Ground).0);
        let step = ui.input(|i| [(egui::Key::ArrowLeft, -1isize), (egui::Key::ArrowRight, 1)].into_iter().find(|(k, _)| i.key_pressed(*k)).map(|(_, by)| by));
        let (mut chosen, mut ids, mut to) = (None, Vec::with_capacity(choices.len()), None);
        ui.add_space(4.0);
        ui.label(tr("Corners"));
        ui.vertical(|ui| {
            ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                n.set_role(egui::accesskit::Role::RadioGroup);
                n.set_label(tr("Corners"));
            });
            ui.spacing_mut().button_padding = egui::Vec2::splat(MARGIN);
            let gap = ui.spacing().item_spacing.x;
            let size = ((ui.available_width() + gap) / ACROSS as f32 - gap - 2.0 * MARGIN).floor().clamp(*SIZE.start(), *SIZE.end());
            let side = size + 2.0 * MARGIN;
            let mut rows = choices.iter().enumerate().peekable();
            while rows.peek().is_some() {
                ui.horizontal_top(|ui| {
                    for (i, choice) in rows.by_ref().take(ACROSS) {
                        let drawing = match choice {
                            Choice::Of(kind, at) => self.drawings.get(*at).map(|d| (*kind, d, self.pictures.get(*at).and_then(Option::as_ref))),
                            Choice::None | Choice::Named(_) => None,
                        };
                        let marked = |kind: CornerKind, d: &Drawing| has == Some(kind) && (!one_by_one(kind) || shown.as_ref() == Some(&d.item));
                        let on = match (&drawing, choice) {
                            (Some((kind, d, _)), _) => named.is_none() && marked(*kind, d),
                            (None, Choice::Named(_)) => true,
                            (None, _) => now.is_none(),
                        };
                        let name = match &drawing {
                            None if let Choice::Named(name) = choice => trf("{ornament}: not in any package here", &[("ornament", name)]),
                            None => tr("None at the corners").to_owned(),
                            Some((_, d, _)) if d.nth == 0 => slot_label(d.slot),
                            Some((_, d, _)) => trf("{ornament}, no. {n}", &[("ornament", &slot_label(d.slot)), ("n", &(d.nth + 1).to_string())]),
                        };
                        let mut content = egui::Atoms::default();
                        match drawing.as_ref().and_then(|(_, _, picture)| *picture) {
                            Some(picture) => {
                                let image = egui::Image::new(picture).fit_to_exact_size(egui::Vec2::splat(size));
                                content.push_right(match ground {
                                    Some([r, g, b, _]) => image.bg_fill(egui::Color32::from_rgb(r, g, b)),
                                    None => image,
                                });
                            }
                            None => content.push_right(RichText::new("")),
                        }
                        let r = ui.allocate_ui_with_layout(egui::vec2(side, 0.0), egui::Layout::top_down(egui::Align::Center), |ui| {
                            let r = ui.add(egui::Button::selectable(on, content).min_size(egui::Vec2::splat(side)));
                            // Its name below it, as in the Symbols panel; None is told by its word alone.
                            let shown = if matches!(choice, Choice::None) { tr("None") } else { name.as_str() };
                            let mut words = egui::text::LayoutJob::simple(shown.to_owned(), egui::TextStyle::Small.resolve(ui.style()), t.text, side);
                            words.halign = egui::Align::Center;
                            let words = ui.fonts_mut(|f| f.layout_job(words));
                            let (place, _) = ui.allocate_exact_size(egui::vec2(side, words.size().y), egui::Sense::hover());
                            ui.painter().galley(place.center_top(), words, t.text);
                            r
                        });
                        let r = r.inner;
                        if matches!(choice, Choice::None) {
                            plain(ui, r.rect.shrink(MARGIN), ground, t);
                        }
                        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, &name));
                        if r.has_focus() {
                            ui.memory_mut(|m| m.set_focus_lock_filter(r.id, egui::EventFilter { horizontal_arrows: true, ..Default::default() }));
                            to = step.and_then(|by| i.checked_add_signed(by));
                        }
                        ids.push(r.id);
                        if on {
                            tick(ui, r.rect, t);
                        }
                        if r.clicked() && !on {
                            chosen = Some(match drawing {
                                None => (json!({ "corners": "none" }), tr("The frame's corners are plain.").to_owned()),
                                Some((kind, d, _)) => (
                                    json!({ "corners": "ornament", "corner_kind": kind.id(), "corner_seed": d.seed }),
                                    trf("At the frame's corners: {ornament}.", &[("ornament", &name)]),
                                ),
                            });
                        }
                    }
                });
            }
        });
        if let Some(id) = to.and_then(|i| ids.get(i)) {
            ui.memory_mut(|m| m.request_focus(*id));
        }
        if self.drawings.is_empty() {
            ui.label(RichText::new(tr("No package here has a corner ornament for this kind of map.")).color(t.text_dim).small());
        }
        chosen
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::accesskit::{Role, Toggled};
    use egui_kittest::kittest::{NodeT as _, Queryable as _};
    use fantasymapcraft_doc::{MapKind, RefId};
    use fantasymapcraft_pack::PackLimits;

    /// A World pack of nothing but corners of a frame: `n` drawings in each slot.
    fn pack(slots: &[(&str, usize)]) -> Arc<Pack> {
        let manifest = "format = 1\nid = \"test-corners\"\nversion = 1\nname = \"Corners\"\nlicence = \"CC0-1.0\"\nmodes = [\"world\"]\n";
        let mut files: Vec<(String, String)> = vec![("pack.toml".to_owned(), manifest.to_owned())];
        for (k, (slot, n)) in slots.iter().enumerate() {
            for i in 0..*n {
                let text = format!(
                    "id = \"angle-{k}.{i}\"\nmode = \"world\"\nslot = \"{slot}\"\nweight = 1\nview = \"oblique\"\nsize = [8192, 8192]\nanchor = [1024, 7168]\ndefault_size = 2048\n\n\
                     [footprint]\nouter = [[1024, 6656], [1024, 7680], [7168, 7680], [7168, 6656]]\n\n\
                     [[parts]]\nrole = \"ink\"\nkind = \"ink\"\n\n[[parts.fill]]\nouter = [[1024, 1024], [1024, 7168], [7168, 7168]]\n"
                );
                files.push((format!("symbols/angle-{k}.{i}.toml"), text));
            }
        }
        let files: Vec<(&str, &[u8])> = files.iter().map(|(path, text)| (path.as_str(), text.as_bytes())).collect();
        Arc::new(Pack::load(&files, &PackLimits::default()).unwrap())
    }

    fn world() -> Map {
        let mut session = fantasymapcraft_engine::Session::new().with_look(fantasymapcraft_engine::looks::development(MapKind::World).unwrap());
        let tools = fantasymapcraft_tools::registry().unwrap();
        let who = fantasymapcraft_engine::Authority::without_files(fantasymapcraft_engine::Caller::Mcp);
        tools.invoke(&mut session, "map.new", json!({ "kind": "world" }), &who, &CancelToken::new(), &fantasymapcraft_derive::NoProgress).unwrap();
        session.map().unwrap().clone()
    }

    /// What a frame of `style` with the corners `slot` (its drawing of `seed`) is offered, by name, which of them is marked, and what is
    /// asked when `pick` is clicked.
    fn offered(packs: &[Arc<Pack>], style: FrameStyle, corners: Option<(&str, u64)>, pick: Option<&str>) -> (Vec<String>, Vec<String>, Option<Value>) {
        let corners = corners.map(|(s, seed)| FrameCorners { slot: RefId::new(s).unwrap(), variant_seed: fantasymapcraft_base::Seed(seed), size: None });
        let map = world();
        let show = |ui: &mut Ui, (pictures, asked): &mut (CornerPictures, Option<Value>)| {
            let t = Tokens::get(ui.ctx());
            if let Some((params, _)) = pictures.show(ui, &t, (&map, packs, None), (Some(style), corners.as_ref())) {
                *asked = Some(params);
            }
        };
        let mut h = egui_kittest::Harness::new_ui_state(show, (CornerPictures::default(), None));
        h.run_steps(2);
        if let Some(name) = pick {
            h.get_by_role_and_label(Role::RadioButton, name).click();
            h.run_steps(2);
        }
        let named = |on: bool| {
            let there = h.query_all_by_role(Role::RadioButton).filter(|n| !on || n.accesskit_node().toggled() == Some(Toggled::True));
            there.filter_map(|n| n.accesskit_node().label()).collect::<Vec<_>>()
        };
        let asked = h.state().1.clone();
        (named(false), named(true), asked)
    }

    /// The leaves by one picture, whichever of them the map names, and each stepped corner that goes with the frame's lines by its own, by
    /// the names the Symbols panel gives them; the one the map has is marked. What no pack has is not offered.
    #[test]
    fn one_row_offers_each_corner_ornament_once_and_marks_the_maps() {
        let (one, two, leaves) = ("ornament.corner.stepped", "ornament.corner.stepped.double", "ornament.corner");
        let packs = [pack(&[(leaves, 4), (one, 2), (two, 2)])];
        let map = world();
        let seed = |slot: &str, nth: usize| corner_drawings(&map, &packs, None, slot).unwrap().1[nth].1;
        let none = "None at the corners".to_owned();
        let second = |slot: &str| format!("{}, no. 2", slot_label(slot));
        for (style, has, stepped, on) in [
            (FrameStyle::Plain, None, one, 0),
            (FrameStyle::Plain, Some((leaves, 0)), one, 1),
            (FrameStyle::Double, Some((leaves, 3)), two, 1),
            (FrameStyle::Plain, Some((one, seed(one, 0))), one, 2),
            (FrameStyle::Plain, Some((one, seed(one, 1))), one, 3),
            (FrameStyle::Checked, Some((two, seed(two, 1))), two, 3),
            // Whose lines do not go with the frame's: the map's own, not one that would change nothing.
            (FrameStyle::Double, Some((one, seed(one, 0))), one, 2),
        ] {
            let all = [none.clone(), slot_label(leaves), slot_label(stepped), second(stepped)];
            let (there, marked, _) = offered(&packs, style, has, None);
            assert!(there == all && marked == [all[on].clone()], "{style:?} {has:?}: {there:?} {marked:?}");
        }
        for (slot, name, id) in [(leaves, slot_label(leaves), "leaves"), (two, slot_label(two), "stepped"), (two, second(two), "stepped")] {
            let asked = offered(&packs, FrameStyle::Double, None, Some(&name)).2.unwrap();
            assert!(asked["corners"] == "ornament" && asked["corner_kind"] == id, "{asked}");
            let has = asked["corner_seed"].as_u64().unwrap();
            let (_, marked, again) = offered(&packs, FrameStyle::Double, Some((slot, has)), Some(&name));
            assert!(marked == [name] && again.is_none(), "the drawing chosen is the one given, and asks nothing again: {marked:?}");
        }
        assert_eq!(offered(&packs, FrameStyle::Double, Some((two, 0)), Some(&none)).2, Some(json!({ "corners": "none" })));
        // What the map names and no pack has is marked as missing, and what there is can be chosen in its place.
        let only = [pack(&[(leaves, 4), (two, 2)])];
        for (style, has, name) in [(FrameStyle::Double, one, slot_label(one)), (FrameStyle::Plain, "ornament.corner.knot", slot_label("ornament.corner.knot"))]
        {
            let pick = if style == FrameStyle::Double { slot_label(two) } else { slot_label(leaves) };
            let (there, marked, asked) = offered(&only, style, Some((has, 0)), Some(&pick));
            assert!(marked == [format!("{name}: not in any package here")] && there.contains(&marked[0]), "{there:?} {marked:?}");
            assert!(asked.is_some_and(|a| a["corners"] == "ornament" && a["corner_seed"].is_u64()), "{pick} can be chosen");
        }
        let without = [pack(&[(leaves, 4)])];
        assert_eq!(offered(&without, FrameStyle::Plain, None, None).0, [none, slot_label(leaves)]);
    }
}
