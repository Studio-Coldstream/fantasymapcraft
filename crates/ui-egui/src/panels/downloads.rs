//! "To download" in the window of Asset packages (D357, D363): what our own list has, what there is at the addresses the person gave, and the way to give
//! one. What is known and done is [`crate::app::downloads`]'s.
//!
//! What is not from our list says on every card where it is from and that nobody has checked it.

use std::sync::Arc;

use egui::{RichText, Ui, Vec2};
use fantasymapcraft_pack::PackKey;
use fantasymapcraft_pack::list::{Address, Entry, MAX_PREVIEW_SIDE};
use fantasymapcraft_render::picture::{Most, decode};

use super::packages::{ACTS, APART, DRAWINGS, Window, drawings, for_maps, framed, has, side};
use super::update::{megabytes, progress};
use crate::app::{Editor, Listing, LookState, Offer, Place, Wanted};
use crate::i18n::{message, tr, trf, trn};
use crate::theme::Tokens;

/// How many cards of a place are shown at first, and how many more each time.
const CARDS: usize = 40;
/// The files that are no packages of which each is named.
const NAMED: usize = 3;
/// The most little pictures that are kept.
const PREVIEWS: usize = 400;

/// What a package at a place is to the person.
enum Stand {
    New,
    /// They have it.
    Have,
    /// They have an older version of it, or a newer one.
    Newer(u32),
    Older(u32),
    /// They have it, and it is offered no more; why.
    Withdrawn(String),
}

impl Editor {
    pub(super) fn downloads_ui(&mut self, ui: &mut Ui, t: &Tokens, w: &mut Window) {
        if !self.may_download() {
            // Why nothing can be kept is said below.
            if self.packages.without.is_none() {
                ui.label(tr("No packages can be downloaded here."));
            }
            return;
        }
        // Who has a link finds the place for it at once, as long as we have nothing to show.
        let none_of_ours = self.downloads.seen.get(&Place::Ours).and_then(|seen| seen.listing.as_ref()).is_none_or(|l| self.shown_of(l).is_empty());
        if none_of_ours {
            self.link_ui(ui, t, w);
            ui.separator();
        }
        for place in self.places() {
            self.place_ui(ui, t, w, &place);
        }
        if !none_of_ours {
            ui.separator();
            self.link_ui(ui, t, w);
        }
    }

    /// Whether there is anything to narrow down.
    pub(super) fn has_offers(&self) -> bool {
        self.downloads.seen.values().any(|seen| seen.listing.as_ref().is_some_and(|l| !l.offers.is_empty()))
    }

    /// What there is at `place`.
    fn place_ui(&mut self, ui: &mut Ui, t: &Tokens, w: &mut Window, place: &Place) {
        let (state, listing) = self.downloads.seen.get(place).map(|seen| (seen.state.clone(), seen.listing.clone())).unwrap_or_default();
        let title = match place {
            Place::Ours => tr("From FantasyMapCraft").to_owned(),
            Place::Theirs(address @ Address::Here(path)) if path.to_ascii_lowercase().ends_with(".toml") => {
                trf("From a list on this computer: {path}", &[("path", address.text())])
            }
            Place::Theirs(address @ Address::Here(_)) => trf("From a folder: {path}", &[("path", address.text())]),
            Place::Theirs(address) => trf("From a link: {link}", &[("link", address.text())]),
        };
        let title = title.as_str();
        // What becomes of a new one is told where it was given.
        let new = self.is_trying(place);
        let nothing = place == &Place::Ours && !self.has_our_list();
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::Label::new(RichText::new(title).strong()).wrap());
            let named = |ui: &Ui, r: &egui::Response, text: String| ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(text));
            if !nothing {
                let (text, stops) = match state {
                    LookState::Unasked if listing.is_none() => (tr("Look for packages"), false),
                    LookState::Failed(_) => (tr("Try again"), false),
                    LookState::Looking => (tr("Stop"), true),
                    _ => (tr("Look again"), false),
                };
                let r = ui.button(text);
                named(ui, &r, format!("{text}, {title}"));
                if r.clicked() && stops {
                    self.stop_looking(place);
                } else if r.clicked() {
                    self.look_again(&ui.ctx().clone(), place);
                }
            }
            if let Place::Theirs(address) = place
                && !new
            {
                let stays = tr("Files and packages you have added stay.");
                let r = ui.button(tr("Remove from this list")).on_hover_text(stays);
                named(ui, &r, trf("Remove from this list: {address}", &[("address", address.text())]));
                ui.ctx().accesskit_node_builder(r.id, |n| n.set_description(stays));
                if r.clicked() {
                    self.remove_address(address);
                    w.refocus = true;
                }
            }
        });
        let live = |ui: &Ui, r: egui::Response| ui.ctx().accesskit_node_builder(r.id, |n| n.set_live(egui::accesskit::Live::Polite));
        match &state {
            LookState::Unasked if nothing => drop(ui.label(tr("No packages are offered here yet."))),
            LookState::Unasked if listing.is_none() && *place == Place::Ours => {
                let sent = tr("GitHub sees your internet address, as any web page does, and the version of this program. Your maps are not sent.");
                ui.label(RichText::new(sent).color(t.text_dim));
            }
            LookState::Unasked if listing.is_none() => drop(ui.label(RichText::new(tr("Not looked at yet.")).color(t.text_dim))),
            LookState::Looking => {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(ui.text_style_height(&egui::TextStyle::Body)));
                    let r = ui.label(tr("Looking for packages…"));
                    live(ui, r);
                });
            }
            LookState::Failed(why) => {
                let r = ui.add(egui::Label::new(RichText::new(why.told(place)).color(t.danger)).wrap());
                live(ui, r);
                detail(ui, t, title, why.detail());
            }
            _ => {}
        }
        if let Some(listing) = listing {
            if *place == Place::Ours && !self.shown_of(&listing).is_empty() {
                ui.label(RichText::new(tr("Made by others. Each was looked at before it was listed here.")).color(t.text_dim));
            }
            self.listing_ui(ui, t, w, (place, matches!(state, LookState::Here(_))), &listing);
        }
        ui.add_space(8.0);
    }

    fn listing_ui(&mut self, ui: &mut Ui, t: &Tokens, w: &mut Window, (place, now): (&Place, bool), listing: &Listing) {
        let all = self.shown_of(listing);
        let fit: Vec<&(&Offer, Stand)> = all.iter().filter(|(offer, _)| w.fits_one(counts(&offer.entry), &offer.entry.modes)).collect();
        if all.is_empty() && now {
            ui.label(tr("No packages are offered here yet."));
        } else if fit.is_empty() && now {
            ui.label(RichText::new(tr("No package here has that.")).color(t.text_dim));
        }
        let many = *w.many.get(place).unwrap_or(&CARDS);
        for (offer, stand) in fit.iter().take(many) {
            self.offer_ui(ui, t, w, place, offer, stand);
        }
        if fit.len() > many {
            let more = (fit.len() - many).min(CARDS);
            if ui.button(trn("Show {n} more", "Show {n} more", more as u64)).clicked() {
                w.many.insert(place.clone(), many + CARDS);
            }
        }
        let mut said = |text: String| drop(ui.add(egui::Label::new(RichText::new(text).color(t.text_dim)).wrap()));
        for (file, why) in listing.no_packages.iter().take(NAMED) {
            said(trf("“{file}” is left out: {why}", &[("file", file), ("why", &message(why))]));
        }
        let rest = listing.no_packages.len().saturating_sub(NAMED) + listing.left_out;
        if rest > 0 {
            said(trn("{n} is left out, as it cannot be read.", "{n} are left out, as they cannot be read.", rest as u64));
        }
        if listing.more {
            said(tr("There are more here than the program looks at.").to_owned());
        }
    }

    /// Of each package the newest version that is offered, and those the person has that are offered no more.
    fn shown_of<'a>(&self, listing: &'a Listing) -> Vec<(&'a Offer, Stand)> {
        let mut newest = std::collections::BTreeMap::new();
        for entry in listing.offers.iter().map(|o| &o.entry).filter(|e| e.withdrawn.is_none()) {
            let version = newest.entry(&entry.id).or_insert(entry.version);
            *version = entry.version.max(*version);
        }
        let mut have: std::collections::BTreeMap<_, Vec<&PackKey>> = std::collections::BTreeMap::new();
        for added in self.packages.listed.packs.iter().filter(|p| p.pack().is_some()) {
            have.entry(&added.key.id).or_default().push(&added.key);
        }
        let stands = |offer: &Offer| -> Option<Stand> {
            let entry = &offer.entry;
            let have = have.get(&entry.id).map(Vec::as_slice).unwrap_or_default();
            let it = match &offer.pack {
                Some(pack) => have.contains(&&pack.key()),
                None => have.iter().any(|key| key.version == entry.version),
            };
            match (&entry.withdrawn, newest.get(&entry.id)) {
                (Some(why), None) if it => return Some(Stand::Withdrawn(why.clone())),
                (None, Some(version)) if *version == entry.version => {}
                _ => return None,
            }
            if it {
                return Some(Stand::Have);
            }
            Some(match have.iter().map(|key| key.version).max() {
                Some(version) if version < entry.version => Stand::Newer(version),
                Some(version) if version > entry.version => Stand::Older(version),
                _ => Stand::New,
            })
        };
        listing.offers.iter().filter_map(|offer| Some((offer, stands(offer)?))).collect()
    }

    fn offer_ui(&mut self, ui: &mut Ui, t: &Tokens, w: &mut Window, place: &Place, offer: &Offer, stand: &Stand) {
        let entry = &offer.entry;
        let wanted = Wanted::Offer(place.clone(), Arc::clone(entry));
        let acts = ACTS * ui.text_style_height(&egui::TextStyle::Body);
        framed(ui, t, |ui| {
            ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                n.set_role(egui::accesskit::Role::Group);
                n.set_label(entry.name.as_str());
            });
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width((ui.available_width() - acts - 8.0).max(120.0));
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(&entry.name).strong());
                        ui.label(RichText::new(trf("says it is made by {who}", &[("who", &entry.maker)])).color(t.text_dim));
                    });
                    let version = trf("version {n}", &[("n", &entry.version.to_string())]);
                    let size = trf("{size} MB", &[("size", &megabytes(entry.bytes.max(100_000)))]);
                    let line = [for_maps(&entry.modes), has(counts(entry)), super::packages::licence(&entry.licence), version, size].join(" · ");
                    ui.label(RichText::new(line).color(t.text_dim).small());
                    if let Place::Theirs(address) = place {
                        ui.add(egui::Label::new(trf("From {address}. Nobody has checked it.", &[("address", address.text())])).wrap());
                    }
                    match stand {
                        // A stranger may call theirs what they like.
                        Stand::Newer(_) if *place != Place::Ours => {
                            let yours = self.packages.listed.packs.iter().rev().filter(|p| p.key.id == entry.id).find_map(|p| p.pack());
                            let name = yours.map_or(entry.name.as_str(), |p| p.manifest().name.as_str());
                            ui.label(trf("It says it is a newer version of your “{name}”.", &[("name", name)]));
                        }
                        Stand::Newer(version) => drop(ui.label(trf("This is a newer version. You have version {n}.", &[("n", &version.to_string())]))),
                        Stand::Older(version) => drop(ui.label(trf("You have version {n}, which is newer.", &[("n", &version.to_string())]))),
                        Stand::Withdrawn(why) => {
                            drop(ui.label(trf("You have it. It is offered no more: “{why}”. Your maps are as they were.", &[("why", why)])))
                        }
                        Stand::New | Stand::Have => {}
                    }
                    ui.add_space(2.0);
                    if let Some(pack) = &offer.pack {
                        let fit = ((ui.available_width() / (side(ui) + APART)) as usize).min(DRAWINGS);
                        drawings(ui, w, pack, DRAWINGS, fit);
                    } else {
                        preview(ui, w, entry);
                    }
                });
                ui.vertical(|ui| match stand {
                    Stand::Have | Stand::Withdrawn(_) => drop(ui.label(RichText::new(tr("You have it")).color(t.text_dim))),
                    _ if self.downloads.under.as_ref().is_some_and(|under| under.wanted == wanted) => {
                        ui.label(RichText::new(tr("On its way")).color(t.text_dim));
                    }
                    _ => {
                        let here = matches!(place, Place::Theirs(Address::Here(_)));
                        let other = self.downloads.under.as_ref().map(|under| under.wanted.name());
                        let text = if here { tr("Add…") } else { tr("Download") };
                        let mut r = ui.add_enabled(other.is_none(), egui::Button::new(text));
                        let waits = other.map(|name| trf("One at a time: {name} is on its way.", &[("name", &name)]));
                        ui.ctx().accesskit_node_builder(r.id, |n| {
                            n.set_label(format!("{text} {}", entry.name));
                            if let Some(waits) = &waits {
                                n.set_description(waits.as_str());
                            }
                        });
                        if let Some(waits) = waits {
                            r = r.on_disabled_hover_text(waits);
                        }
                        if r.clicked() {
                            w.to_stop = true;
                            self.download(&ui.ctx().clone(), wanted.clone(), false);
                        }
                    }
                });
            });
        });
    }

    /// What is on its way, with Stop, or why what a list has did not come: below all that scrolls, whichever cards are shown.
    pub(super) fn transfer_ui(&mut self, ui: &mut Ui, t: &Tokens, w: &mut Window) {
        let again = if let Some((wanted @ Wanted::Offer(..), why)) = &self.downloads.failed { Some((wanted.clone(), why.clone())) } else { None };
        if let Some(under) = self.downloads.under.clone() {
            let ((done, total), name) = (self.downloads.progress, under.wanted.name());
            framed(ui, t, |ui| {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let r = ui.button(tr("Stop"));
                        ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(trf("Stop {name}", &[("name", &name)])));
                        if std::mem::take(&mut w.to_stop) {
                            r.request_focus();
                        }
                        w.to_failed = r.has_focus();
                        if r.clicked() {
                            self.stop_download();
                        }
                        ui.vertical(|ui| {
                            ui.add(egui::Label::new(RichText::new(&name).strong()).truncate());
                            progress(ui, done, total);
                        });
                    });
                });
            });
        } else if let Some((wanted, why)) = again {
            framed(ui, t, |ui| {
                let stopped = why == crate::app::NotFetched::Stopped;
                ui.label(RichText::new(wanted.name()).strong());
                let r = ui.add(egui::Label::new(RichText::new(why.told(&wanted)).color(if stopped { t.text } else { t.danger })).wrap());
                ui.ctx().accesskit_node_builder(r.id, |n| n.set_live(egui::accesskit::Live::Polite));
                detail(ui, t, &wanted.name(), why.detail());
                ui.horizontal(|ui| {
                    let r = ui.button(tr("Try again"));
                    ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(trf("Try again, {name}", &[("name", &wanted.name())])));
                    if std::mem::take(&mut w.to_failed) {
                        r.request_focus();
                    }
                    if r.clicked() {
                        w.to_stop = true;
                        self.download(&ui.ctx().clone(), wanted, false);
                    }
                    if ui.button(tr("Never mind")).clicked() {
                        self.downloads.failed = None;
                        w.refocus = true;
                    }
                });
            });
        }
    }

    /// The place for a link that somebody sent, or a folder.
    fn link_ui(&mut self, ui: &mut Ui, t: &Tokens, w: &mut Window) {
        ui.label(RichText::new(tr("From a friend or another maker")).strong());
        let ctx = ui.ctx().clone();
        let to_it = std::mem::take(&mut self.downloads.to_field);
        ui.label(tr("Got a link? Paste it here."));
        ui.horizontal_wrapped(|ui| {
            let go = tr("Use this link");
            let wide = (ui.available_width() - super::text_width(ui, go) - 40.0).clamp(160.0, 480.0);
            let field = crate::theme::text_field(&mut self.downloads.typed).hint_text("https://…").char_limit(fantasymapcraft_pack::list::MAX_ADDRESS);
            let r = ui.add(field.desired_width(wide));
            ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(tr("Link")));
            if to_it && self.leads_on().is_none() {
                r.request_focus();
                r.scroll_to_me(None);
            }
            let entered = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let free = self.downloads.under.is_none() && !self.downloads.typed.trim().is_empty();
            let pressed = ui.add_enabled(free, egui::Button::new(go)).clicked();
            if free && (entered || pressed) {
                let text = self.downloads.typed.clone();
                self.use_link(&ctx, &text);
                w.to_stop = self.downloads.under.is_some();
            }
        });
        if let Some((typed, to)) = self.leads_on().map(|(typed, to)| (typed.clone(), to.to_owned())) {
            let asked = trf("This link leads on to {host}. Go there?", &[("host", fantasymapcraft_pack::list::host(&to))]);
            let r = ui.add(egui::Label::new(RichText::new(&asked).strong()).wrap());
            ui.ctx().accesskit_node_builder(r.id, |n| n.set_live(egui::accesskit::Live::Assertive));
            ui.horizontal(|ui| {
                let go = ui.button(tr("Go there"));
                ui.ctx().accesskit_node_builder(go.id, |n| n.set_description(asked.as_str()));
                let stop = ui.button(tr("Stop"));
                ui.ctx().accesskit_node_builder(stop.id, |n| n.set_description(asked.as_str()));
                // Enter alone goes nowhere.
                if to_it {
                    stop.request_focus();
                    stop.scroll_to_me(None);
                }
                if go.clicked() {
                    w.to_stop = true;
                    self.download(&ctx, Wanted::Link { typed, on: Some(to) }, false);
                } else if stop.clicked() {
                    self.downloads.failed = None;
                    self.downloads.to_field = true;
                }
            });
        }
        if let Some((wrong, why)) = self.downloads.wrong.clone() {
            let r = ui.add(egui::Label::new(RichText::new(&wrong).color(t.danger)).wrap());
            ui.ctx().accesskit_node_builder(r.id, |n| n.set_live(egui::accesskit::Live::Assertive));
            if to_it {
                r.scroll_to_me(None);
            }
            detail(ui, t, "the link", why.as_deref());
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("Got a folder of packages on this computer?"));
            if ui.button(tr("Choose a folder…")).clicked() {
                self.choose_package_folder(&ctx);
            }
        });
        ui.add_space(6.0);
    }
}

fn counts(entry: &Entry) -> [usize; 4] {
    [entry.symbols, entry.papers, entry.looks, entry.borders].map(|n| n as usize)
}

/// What failed in the words of a program, in English: for who asks.
fn detail(ui: &mut Ui, t: &Tokens, of: &str, detail: Option<&str>) {
    if let Some(detail) = detail {
        egui::CollapsingHeader::new(tr("Details")).id_salt(("download details", of)).show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(detail).color(t.text_dim).small()).wrap());
        });
    }
}

/// The little picture `entry` has in its list, once it is in sight: squares side by side, each shown as a drawing of its own.
fn preview(ui: &mut Ui, w: &mut Window, entry: &Entry) {
    let Some(bytes) = &entry.preview else { return };
    let known = w.previews.get(&entry.sha256.0).map(|p| p.as_ref().map(|p| p.size_vec2()));
    if known == Some(None) {
        return;
    }
    let each = side(ui) + APART;
    let room = ((ui.available_width() / each) as usize).clamp(1, DRAWINGS);
    let there = known.flatten().map_or(room, |size| ((size.x / size.y.max(1.0)) as usize).max(1));
    let (rect, _) = ui.allocate_exact_size(Vec2::new(room.min(there) as f32 * each, each), egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    if known.is_none() {
        if w.previews.len() >= PREVIEWS {
            w.previews.clear();
        }
        let most = Most { side: MAX_PREVIEW_SIDE, pixels: u64::from(MAX_PREVIEW_SIDE) * 160 };
        let made = decode(bytes, most).ok().map(|p| {
            let size = [p.width() as usize, p.height() as usize];
            ui.ctx().load_texture("a list's picture", egui::ColorImage::from_rgba_premultiplied(size, p.rgba()), egui::TextureOptions::LINEAR)
        });
        w.previews.insert(entry.sha256.0, made);
        ui.ctx().request_repaint();
    } else if let Some(Some(picture)) = w.previews.get(&entry.sha256.0) {
        // A picture that is no row of squares is one square, drawn out.
        let part = 1.0 / there as f32;
        for n in 0..room.min(there) {
            let at = egui::Rect::from_min_size(rect.min + Vec2::new(n as f32 * each, 0.0), Vec2::splat(side(ui)));
            let of = egui::Rect::from_min_max(egui::Pos2::new(n as f32 * part, 0.0), egui::Pos2::new((n + 1) as f32 * part, 1.0));
            ui.painter().image(picture.id(), at, of, egui::Color32::WHITE);
        }
    }
}
