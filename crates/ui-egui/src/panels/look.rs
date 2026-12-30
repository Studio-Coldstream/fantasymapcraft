//! The Look sheet (R4 K3): the looks the open map can be drawn in, each with a few of its own
//! drawings on its own ground, the map's own marked. Choosing one runs `look.apply`: one command,
//! one undo step. What is then said names what the look did not change: symbols picked by hand and
//! objects' own colours; the command itself names the kinds of symbol drawn from another pack.
//!
//! The pictures are drawn once for the loaded looks on a background [`Worker`], never in a frame.

use std::sync::Arc;

use egui::{Context, RichText, TextureHandle, TextureOptions, Ui};
use fantasymapcraft_derive::{CancelToken, Pixels, ground_colour};
use fantasymapcraft_doc::LookOverrides;
use fantasymapcraft_engine::Loaded;
use fantasymapcraft_pack::{Look, Pack, Role};
use fantasymapcraft_tools::look::{Offered, offered_among};
use serde_json::{Value, json};

use super::library::{self, THUMB_PX, collect_slots};
use crate::app::Editor;
use crate::i18n::{tr, tr_text, trf};
use crate::jobs::Worker;
use crate::theme::Tokens;

/// What a look's pictures show: the first kinds of these that it draws, in this order.
const SHOWN: [&str; 9] =
    ["terrain.mountain", "settlement.city", "tree.conifer", "town.house", "town.church", "town.tree", "prop.table", "prop.crate", "prop.boulder"];
/// How many pictures a look has.
const PICTURES: usize = 3;
/// How large each is drawn, in points.
const SIZE: f32 = 48.0;

/// A look's pictures as the worker gives them; one that could not be drawn is left out.
type Drawn = Vec<Vec<Pixels>>;

/// A look of a pack, by the pack's content.
type Of = ([u8; 32], Look);

/// The Look sheet's pictures, for the looks they were drawn for.
#[derive(Default)]
pub(crate) struct LookPictures {
    looks: Vec<Of>,
    worker: Option<Worker<Drawn>>,
    pictures: Vec<Vec<TextureHandle>>,
    /// Why there are none.
    failed: Option<String>,
}

impl LookPictures {
    /// Starts drawing the pictures of `looks` when those held are of others, and takes what is done.
    fn follow(&mut self, ctx: &Context, packs: &[Arc<Pack>], looks: &[Offered<'_>]) {
        let shown = self.looks.iter().map(|(pack, look)| (*pack, look));
        if !shown.eq(looks.iter().map(|o| (o.pack.content_hash(), o.look))) {
            self.looks = looks.iter().map(|o| (o.pack.content_hash(), o.look.clone())).collect();
            self.pictures.clear();
            self.failed = None;
            let (packs, looks) = (packs.to_vec(), self.looks.clone());
            let draw = move |cancel: &CancelToken| looks.iter().map(|of| pictures(&packs, of, cancel)).collect();
            match Worker::start_waking("look pictures", ctx.clone(), draw) {
                Ok(worker) => self.worker = Some(worker),
                Err(why) => self.failed = Some(why),
            }
        }
        let Some(done) = self.worker.as_ref().and_then(Worker::poll) else { return };
        self.worker = None;
        let side = usize::try_from(THUMB_PX).unwrap_or(1);
        let load = |p: Pixels| ctx.load_texture("look picture", egui::ColorImage::from_rgba_premultiplied([side, side], p.rgba()), TextureOptions::LINEAR);
        let done = done.unwrap_or_else(|why| {
            self.failed = Some(why);
            Vec::new()
        });
        self.pictures = done.into_iter().map(|look| look.into_iter().map(load).collect()).collect();
    }

    /// The bytes its textures hold, for the session's cache ledger.
    pub(crate) fn bytes(&self) -> u64 {
        let of = |t: &TextureHandle| t.size().iter().fold(4u64, |n, side| n.saturating_mul(*side as u64));
        self.pictures.iter().flatten().map(of).fold(0, u64::saturating_add)
    }
}

/// The pictures of `look`: its drawings of the first kinds of [`SHOWN`] that its own pack has.
fn pictures(packs: &[Arc<Pack>], (pack, look): &Of, cancel: &CancelToken) -> Vec<Pixels> {
    // Its pack first, before another version with an equal look.
    let mut packs = packs.to_vec();
    packs.sort_by_key(|p| p.content_hash() != *pack);
    let packs = &packs;
    let slots = collect_slots(packs, look.mode, Some(look));
    let own = |e: &&library::SlotEntry| e.pack(packs).is_some_and(|p| p.look(&look.id) == Some(look));
    // Those everybody has, else what there is.
    let known = SHOWN.iter().filter_map(|s| slots.iter().filter(own).find(|e| e.slot == *s));
    let others = slots.iter().filter(own).filter(|e| !SHOWN.contains(&e.slot.as_str()));
    let jobs: Vec<_> = known.chain(others).take(PICTURES).map(library::SlotEntry::job).collect();
    library::render_batch(packs, Some(look), &LookOverrides::default(), look.mode, &jobs, cancel).into_pixels()
}

impl Editor {
    pub(super) fn look_sheet(&mut self, ui: &mut Ui) {
        let t = Tokens::get(ui.ctx());
        self.sheet_header(ui, tr("Look"));
        let (packs, not_offered) = (self.session.packs().to_vec(), self.session.not_offered().clone());
        let Some(map) = self.session.view().0 else { return };
        let looks = offered_among(map, Loaded { packs: &packs, not_offered: &not_offered }, self.session.look());
        let kind = map.kind();
        // The map names a look nobody can draw: what is marked below is then only the stand-in.
        let missing = map.look().uniform_look().filter(|_| fantasymapcraft_derive::map_look(map, &packs).is_none()).map(|l| l.id.as_str().to_owned());

        ui.label(tr("The same map, drawn another way: its colours, its symbols, its lines and how names are set."));
        if let Some(id) = &missing {
            ui.add_space(6.0);
            ui.label(RichText::new(trf("This map's own look, {id}, is not here, so it is shown in another.", &[("id", id)])).color(t.danger));
        }
        ui.add_space(8.0);
        self.look_pictures.follow(ui.ctx(), &packs, &looks);
        if let Some(why) = &self.look_pictures.failed {
            ui.label(RichText::new(trf("The looks' pictures could not be drawn: {why}", &[("why", why)])).color(t.danger));
        }
        if looks.is_empty() {
            let r = ui.add(egui::Label::new(tr("No look is loaded for this kind of map yet.")).sense(egui::Sense::focusable_noninteractive()));
            return self.sheet_first(ui, &r);
        }
        let mut chosen = None;
        // The sheet opens on the map's own look; the up and down arrows move along the list, and
        // Space or Enter chooses.
        let first = looks.iter().position(|o| o.current && missing.is_none()).unwrap_or(0);
        let step = ui.input(|i| match (i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::ArrowDown)) {
            (true, false) => Some(-1isize),
            (false, true) => Some(1),
            _ => None,
        });
        let (mut rows, mut to) = (Vec::new(), None);
        for (i, offer) in looks.iter().enumerate() {
            let name = tr_text(&offer.look.name);
            let on = offer.current && missing.is_none();
            let ground = ground_colour(&packs, offer.look, &LookOverrides::default(), Role::Ground).0;
            let mut content = egui::Atoms::default();
            for picture in self.look_pictures.pictures.get(i).into_iter().flatten() {
                let fill = egui::Color32::from_rgb(ground[0], ground[1], ground[2]);
                content.push_right(egui::Image::new(picture).fit_to_exact_size(egui::Vec2::splat(SIZE)).bg_fill(fill));
            }
            content.push_right(RichText::new(&name));
            let wide = egui::vec2(ui.available_width(), SIZE + 8.0);
            let r = ui.add(egui::Button::selectable(on, content).min_size(wide));
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, &name));
            if i == first {
                self.sheet_first(ui, &r);
            }
            if r.has_focus() {
                ui.memory_mut(|m| m.set_focus_lock_filter(r.id, egui::EventFilter { vertical_arrows: true, ..Default::default() }));
                to = step.and_then(|by| i.checked_add_signed(by));
            }
            rows.push(r.id);
            if r.clicked() && !on {
                chosen = Some((offer.pack.manifest().id.as_str().to_owned(), offer.look.id.as_str().to_owned(), name));
            }
        }
        if let Some(id) = to.and_then(|i| rows.get(i)) {
            ui.memory_mut(|m| m.request_focus(*id));
        }
        ui.add_space(8.0);
        let stays = tr("The paper, symbols you picked by hand and the colours you gave things stay. Undo takes the look back.");
        ui.label(RichText::new(stays).color(t.text_dim).small());
        self.way_to_packages(ui, &t, &self.looks_not_shown(kind));
        if let Some((pack, look, name)) = chosen
            && let Some(done) = self.edit("look.apply", json!({ "pack": pack, "look": look }))
        {
            self.say_edit(applied(&name, &done));
        }
    }
}

/// What `look.apply`'s answer `done` says of the look called `name`. The kinds it has no drawing
/// for are the command's own notice, said with it.
fn applied(name: &str, done: &Value) -> String {
    let count = |key: &str| done[key].as_u64().filter(|n| *n > 0);
    let mut said = vec![trf("The map is drawn in “{look}”.", &[("look", name)])];
    if let Some(n) = count("pinned") {
        said.push(super::message(&fantasymapcraft_base::Message::plural("{n} symbol picked by hand stays.", "{n} symbols picked by hand stay.", n)));
    }
    if let Some(n) = count("own_colours") {
        said.push(super::message(&fantasymapcraft_base::Message::plural("{n} object keeps its own colours.", "{n} objects keep their own colours.", n)));
    }
    said.join(" ")
}
