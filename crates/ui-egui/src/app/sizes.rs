//! How large the next symbols and the next name are, chosen before they are placed: on the bar of a spray brush, of Fill with
//! symbols, of a symbol in hand and of the Label tool, and in Properties' settings of each. In percent of their own size, so the
//! map's symbol scale, which is every symbol's, stays as it is. Each brush, the mix, each group of symbols and each text style
//! keeps its own for the next ones. The colour chosen for the next symbols ([`NextColours`]) stays with its brush or group likewise.
//!
//! **A new name's first size.** A style's letters are as large as the map's extent asks (`MapSettings::name_scale`), whatever the
//! symbol scale. On a map whose symbols were made smaller they would stand several times too large beside them, so until a size
//! is chosen a new name is as much smaller, or larger, than its style as the symbols are than those of a new map
//! ([`Editor::first_name_size`]). The start screen shows both ([`super::size_samples`]).
//! Names already there, and names a command adds, are not touched.
//!
//! **Where the symbols are small.** On a map whose symbol scale is a small part of a new one's (an old map, or one made small), four
//! times a symbol's own size is still small. The sizes offered there reach four times as large as on a new map
//! ([`Editor::size_range`]), and what would be as large as on a new one is told beside the size ([`Editor::small_here`]).

use egui::Ui;
use fantasymapcraft_doc::{CoreKind, MapKind, MapSettings};

use super::{Editor, Focus};
use crate::canvas::brush::Brush;
use crate::canvas::erase::What;
use crate::i18n::{tr, trf};
use crate::panels::form;
use crate::panels::library::{Group, group_of};

/// The sizes offered, in percent; of symbols more where those of the map are small ([`Editor::size_range`]).
const RANGE: std::ops::RangeInclusive<f64> = 10.0..=400.0;
/// The most a symbol is placed at, in percent: what the commands take.
const LARGEST: f64 = 100.0 * fantasymapcraft_doc::object::MAX_SCALE as f64 / fantasymapcraft_doc::object::SCALE_ONE as f64;
const STEP: f64 = 5.0;

/// What a size is kept for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Of {
    /// What a spray brush sprays.
    Brush(Brush),
    /// What Fill with symbols fills with.
    Fill,
    /// A symbol in hand, of one group of the Symbols sheet.
    Place(Group),
    /// Names in one text style.
    Name(String),
}

/// The sizes chosen, in percent.
#[derive(Debug, Default)]
pub(crate) struct NextSizes(Vec<(Of, f64)>);

/// A colour with the name it was chosen by.
pub(crate) type Named = (String, fantasymapcraft_derive::pack::Colour);

/// The colours chosen for the next symbols, each kept with the brush, or the group of symbols, it was chosen for.
#[derive(Debug, Default)]
pub(crate) struct NextColours(Vec<(Of, Named)>);

impl Of {
    /// Whose colour it takes: the kinds of one brush of the tray share theirs.
    fn painted_as(&self) -> Of {
        match self {
            Of::Brush(brush) => Of::Brush(brush.entry()),
            other => other.clone(),
        }
    }
}

impl NextSizes {
    /// The one chosen for `of`, or for `or` where that was chosen since.
    fn of(&self, of: &Of, or: Option<&Of>) -> Option<f64> {
        self.0.iter().rfind(|(o, _)| o == of || Some(o) == or).map(|(_, percent)| *percent)
    }

    fn set(&mut self, of: Of, percent: f64) {
        self.0.retain(|(o, _)| *o != of);
        self.0.push((of, percent));
    }
}

/// How large a first name is, in percent of its style's, on a map whose symbols are `share` as large as when it was made: as they are.
pub(crate) fn name_share(share: f64) -> f64 {
    ((share * 100.0 / STEP).round() * STEP).clamp(*RANGE.start(), *RANGE.end())
}

/// The first size of trees, hills and ornaments beside mountains and towns, in percent of their own: on a World map whose
/// symbols are of a size to fit many ([`fantasymapcraft_doc::Map::is_fitted`]) a wood of trees as large as a village is no wood,
/// and a compass is not one sign among many. On a map made before, everything begins at its own size, as what is there did.
const TREES: f64 = 65.0;
const HILLS: f64 = 75.0;
const ORNAMENTS: f64 = 145.0;

impl Editor {
    /// The colour the next of `of` is painted in; the look's when none is chosen for it.
    pub(crate) fn next_colour(&self, of: &Of) -> Option<&Named> {
        let of = of.painted_as();
        self.next_colours.0.iter().find(|(o, _)| *o == of).map(|(_, c)| c)
    }

    pub(crate) fn set_next_colour(&mut self, of: &Of, colour: Option<Named>) {
        let of = of.painted_as();
        self.next_colours.0.retain(|(o, _)| *o != of);
        self.next_colours.0.extend(colour.map(|c| (of, c)));
    }

    /// What the tool in hand makes that has a size to choose.
    pub(crate) fn sized_in_hand(&self) -> Option<Of> {
        if let Some(brush) = self.painting.brush {
            return brush.sprays().then_some(Of::Brush(brush));
        }
        if self.steps.is_fill() {
            return Some(Of::Fill);
        }
        if let Some(slot) = &self.placing {
            return Some(Of::Place(group_of(slot)));
        }
        self.labeling.as_ref()?;
        Some(Of::Name(self.label_style_in_hand()?.0))
    }

    /// The size the next of them is made at, in percent of its own.
    pub(crate) fn next_size(&self, of: &Of) -> f64 {
        // One chosen on a map of small symbols is none where they are not.
        let chosen = self.next_sizes.of(of, self.beside(of).as_ref()).filter(|percent| percent <= self.size_range(of).end());
        chosen.unwrap_or_else(|| match of {
            Of::Name(style) => self.first_note_size(style).unwrap_or_else(|| self.first_name_size()),
            _ => self.first_symbol_size(of),
        })
    }

    /// What else a size chosen for is the next one's of `of` too: names beside streets, for the name of one whose style came with it.
    fn beside(&self, of: &Of) -> Option<Of> {
        let Of::Name(style) = of else { return None };
        self.label_style_in_hand().filter(|(s, _)| s == style).and_then(|_| self.style_beside_street()).map(Of::Name)
    }

    /// The size of a symbol until one is chosen for its kind.
    fn first_symbol_size(&self, of: &Of) -> f64 {
        if !self.session.view().0.is_some_and(|map| map.is_fitted()) {
            return 100.0;
        }
        let of_slots = |slots: &[String]| {
            let kinds: Vec<What> = slots.iter().map(|slot| What::of(slot)).collect();
            match kinds.first() {
                Some(What::Trees) if kinds.iter().all(|k| *k == What::Trees) => TREES,
                Some(What::Hills) if kinds.iter().all(|k| *k == What::Hills) => HILLS,
                Some(What::Of(Group::Ornaments)) if kinds.iter().all(|k| *k == What::Of(Group::Ornaments)) => ORNAMENTS,
                _ => 100.0,
            }
        };
        match of {
            Of::Brush(Brush::Scatter) | Of::Fill => of_slots(&self.steps.fill_slots()),
            Of::Brush(brush) => match brush.entry() {
                Brush::Forests => TREES,
                Brush::Hills => HILLS,
                _ => 100.0,
            },
            Of::Place(_) => self.placing.as_ref().map_or(100.0, |slot| of_slots(std::slice::from_ref(slot))),
            Of::Name(_) => 100.0,
        }
    }

    /// The same as a factor, where it is another than its own.
    pub(crate) fn next_factor(&self, of: &Of) -> Option<f64> {
        let percent = self.next_size(of);
        (percent != 100.0).then_some(percent / 100.0)
    }

    /// N235: only the editor's next Battle note starts at half the map's cell. The style,
    /// stored notes and room numbers retain their sizes. Drawing already scales Battle text
    /// with the grid; include that and the destination layer's scale when choosing the override.
    fn first_note_size(&self, style: &str) -> Option<f64> {
        use fantasymapcraft_pack::{ItemId, LabelClass, Theme};
        let cell = self.cell_mu()?;
        let map = self.session.view().0?;
        let look = self.session.look()?;
        let id = ItemId::new(style).ok()?;
        let packs = fantasymapcraft_derive::map_text_packs(map, self.session.packs(), Some(look));
        let lookup = |theme: &Theme| {
            let resolved = Theme::resolve_id(&[theme], &id)?;
            let note = theme.label_classes.get(&LabelClass::Note).and_then(|n| Theme::resolve_id(&[theme], n));
            (note == Some(resolved)).then(|| theme.texts.get(resolved).map(|s| s.size)).flatten()
        };
        let own = packs.iter().find_map(|p| p.look(&look.id).filter(|l| *l == look).and_then(|l| l.theme.as_ref()).and_then(|id| p.theme(id)));
        let size = own.and_then(lookup).or_else(|| packs.iter().find_map(|p| p.themes().filter(|t| t.modes.contains(&look.mode)).find_map(lookup)))?;
        let layer = map.layer(CoreKind::BattleNotes)?;
        let scale = map.effective_scale(self.worked.within(layer), true);
        Some((50.0 * cell / (size * scale)).round().clamp(*RANGE.start(), *RANGE.end()))
    }

    /// The size of a name until one is chosen: as much smaller than its style's as the map's symbols are than a new map's. Its
    /// style's where the layer of names has a size of its own, which was chosen for them.
    fn first_name_size(&self) -> f64 {
        let Some(map) = self.session.view().0 else { return 100.0 };
        let settings: &MapSettings = map.settings();
        let sized = [CoreKind::WorldNames, CoreKind::CityNames]
            .into_iter()
            .filter_map(|core| map.layer(core))
            .any(|layer| map.effective_scale(self.worked.within(layer), true) != settings.name_scale());
        if sized { 100.0 } else { name_share(settings.symbol_scale() / map.first_symbol_scale()) }
    }

    /// How many times as large as here symbols of their own size are on a new map of this kind and size.
    fn larger_on_a_new_map(&self) -> f64 {
        self.session.view().0.map_or(1.0, |map| map.usual_symbol_scale() / map.settings().symbol_product())
    }

    /// The sizes offered for the next of `of`, in percent.
    fn size_range(&self, of: &Of) -> std::ops::RangeInclusive<f64> {
        let (least, most) = (*RANGE.start(), *RANGE.end());
        let map = self.session.view().0.filter(|_| !matches!(of, Of::Name(_)));
        let share = map.map_or(1.0, |map| {
            // On a very large World map a new one's symbols are held at a scale that is small on its page.
            const PAGE: f64 = 2048.0;
            let pages = if map.kind() == MapKind::World { map.longer_side_mu() / PAGE } else { 1.0 };
            let on_the_page = MapSettings::scale_for_extent(map.kind(), PAGE) * pages;
            self.larger_on_a_new_map().max(on_the_page / map.settings().symbol_product())
        });
        least..=(most * share).round().clamp(most, LARGEST)
    }

    /// Where symbols are at most half as large as on a new map: that, and the size that makes the next as large.
    fn small_here(&self, of: &Of) -> Option<String> {
        let times = self.larger_on_a_new_map();
        if matches!(of, Of::Name(_)) || times < 2.0 {
            return None;
        }
        let usual = (100.0 * times).round();
        let n = format!("{:.0}", usual.min(LARGEST));
        Some(if usual > LARGEST {
            trf("Symbols on this map are small, and at {n} %, the most there is, still smaller than on a new one.", &[("n", &n)])
        } else {
            trf("Symbols on this map are small. {n} % is as large as on a new one.", &[("n", &n)])
        })
    }

    /// The number that sets the size of the tool in hand's next ones: on its bar with its name before it, or (not `barred`) with a
    /// slider in Properties; whether it has the keyboard.
    fn next_size_number(&mut self, ui: &mut Ui, of: Of, barred: bool) -> bool {
        let name = matches!(of, Of::Name(_));
        let had = self.next_size(&of);
        let mut percent = had;
        let range = self.size_range(&of);
        let (least, most) = (*range.start(), *range.end());
        let small = self.small_here(&of);
        let label = if name { tr("Size") } else { tr("Symbol size") };
        let about = tr(if name {
            "How large the next name is, in percent of its style's size."
        } else {
            "How large the next symbols are, in percent of their own size. The map's other symbols stay as they are."
        });
        let about = &small.as_ref().map_or_else(|| about.to_owned(), |small| format!("{about} {small}"));
        let invalid = std::cell::Cell::new(false);
        let r = if barred {
            let number = egui::DragValue::new(&mut percent)
                .range(range.clone())
                // As fine as ever at the small end.
                .speed((had / 100.0).clamp(1.0, most / *RANGE.end()))
                .fixed_decimals(0)
                .suffix(" %")
                .custom_parser(|text| {
                    let text = text.trim();
                    let value = text.strip_suffix('%').unwrap_or(text).trim().parse::<f64>().ok().filter(|v| range.contains(v)).map(f64::round);
                    invalid.set(value.is_none());
                    value
                })
                .update_while_editing(false);
            // As wide as it gets, so nothing after it moves as it changes.
            let widest = crate::panels::text_width(ui, format!("{most:.0} %")) + 2.0 * ui.spacing().button_padding.x;
            ui.label(if name { tr("Size:") } else { label });
            let r = ui.add_sized([widest, ui.spacing().interact_size.y], number).on_hover_text(about);
            ui.ctx().accesskit_node_builder(r.id, |n| {
                n.set_label(label);
                n.set_description(about.as_str());
                n.set_numeric_value_step(STEP);
            });
            r
        } else {
            let t = crate::theme::Tokens::get(ui.ctx());
            let shown = |v: f64| format!("{v:.0} %");
            // Where it goes far, a double takes as much of the slider as a half: the small sizes keep their room.
            let far = most > *RANGE.end();
            let step = (!far).then_some(STEP);
            let amount = form::Amount { name: label, about, range: range.clone(), step, shown: &shown, told: &shown, unit: "%", mixed: false, enabled: true };
            let room = form::Room::of(ui);
            let mut set = form::amount(ui, &t, &amount, room, &mut percent);
            if far {
                percent = percent.round();
            }
            if far && set.steps != 0 {
                let step = STEP.max((percent / 100.0).round() * STEP);
                percent = (percent + f64::from(set.steps) * step).clamp(least, most);
                if percent != had {
                    set.response.mark_changed();
                }
            }
            set.response
        };
        if invalid.get() {
            let (least, most) = (least.to_string(), most.to_string());
            self.warn(trf("{name} is from {least} to {most} %.", &[("name", label), ("least", &least), ("most", &most)]));
        }
        if name && let Some(labeling) = &mut self.labeling {
            labeling.size_controls[usize::from(!barred)] = Some((r.id, r.rect));
        }
        if percent != had {
            self.next_sizes.set(of, percent);
        }
        // Said once it settles: on release, or at each key step.
        if r.drag_stopped() || r.changed() && !r.dragged() {
            let said = if name { "The next name: {n} % of its style's size." } else { "The next symbols: {n} % of their own size." };
            let said = trf(said, &[("n", &format!("{percent:.0}"))]);
            // Not where it is about as large already.
            let small = small.filter(|_| percent < 100.0 * self.larger_on_a_new_map() / 2.0);
            self.say(small.map_or_else(|| said.clone(), |small| format!("{said} {small}")));
        }
        r.has_focus()
    }

    /// The same on the tool's bar, on the next row where this one is full.
    pub(crate) fn next_size_bar(&mut self, ui: &mut Ui) -> bool {
        // Its place among the bar's controls is kept without it, so none after it loses the keyboard as it comes and goes.
        let Some(of) = self.sized_in_hand() else {
            ui.skip_ahead_auto_ids(1);
            return false;
        };
        let need = self.next_size_width(ui, &of);
        crate::panels::wrap_if_needed(ui, need);
        crate::panels::name_gap(ui);
        let focused = ui.horizontal(|ui| self.next_size_number(ui, of, true)).inner;
        if focused {
            self.canvas.region_focus = Some(Focus::ContextBar);
        }
        focused
    }

    /// How wide it is on the bar, with the gap after it.
    pub(crate) fn next_size_width(&self, ui: &Ui, of: &Of) -> f32 {
        let name = if matches!(of, Of::Name(_)) { tr("Size:") } else { tr("Symbol size") };
        crate::panels::text_width(ui, name) + ui.spacing().item_spacing.x + crate::panels::controls_width(ui, &[&format!("{:.0} %", self.size_range(of).end())])
    }

    /// Whether the settings of the tool in hand have a button to where the size of all symbols is set.
    pub(crate) fn leads_to_symbol_scale(&self) -> bool {
        self.sized_in_hand().is_some_and(|of| !matches!(of, Of::Name(_)))
    }

    /// The same as a row of Properties' settings of the tool in hand, where there is one.
    pub(crate) fn next_size_setting(&mut self, ui: &mut Ui, t: &crate::theme::Tokens) {
        let Some(of) = self.sized_in_hand() else { return };
        let label = if matches!(of, Of::Name(_)) { tr("Size") } else { tr("Symbol size") };
        let symbols = !matches!(of, Of::Name(_));
        let focused = form::row(ui, t, label, |ui, _| {
            let small = self.small_here(&of);
            let mut focused = self.next_size_number(ui, of, false);
            if let Some(small) = small {
                // The number and its sign stay on one line; what is read has them as they are typed.
                let r = form::note_under(ui, t, &small.replace(" %", "\u{a0}%"));
                ui.ctx().accesskit_node_builder(r.id, |n| n.set_value(small.as_str()));
            }
            if symbols {
                form::note_under(ui, t, tr("Of this tool's next symbols. For all symbols of the map:"));
                let r = ui.button(tr("Symbol scale…")).on_hover_text(tr("Opens Symbols, where the size of every symbol of the map is set, the new ones too."));
                focused |= r.has_focus();
                if r.clicked() {
                    self.props.lead = Some(super::Lead::SymbolScale);
                    self.open_sheet(super::Sheet::Symbols);
                }
            }
            focused
        });
        if focused {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
    }
}
