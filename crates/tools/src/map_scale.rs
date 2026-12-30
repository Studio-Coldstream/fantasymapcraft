//! Live map size chain and transactional fill re-spacing (D181, D217).
use fantasymapcraft_doc::{Map, MapSettings, Payload};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: "map.set_content_scale",
        title: "Set map scale",
        summary: "Changes symbols and names live and re-spaces unlocked symbol fills in one undo step. Legacy maps retain their appearance until this setting changes. City and Battle calibration is provisional; Battle has no names style.",
        beginner: "Change the size of symbols and names across the map.",
        area: Area::Map,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<SetScale>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps,
        run,
    },
    ToolSpec {
        id: "map.set_scale",
        title: "Set map and symbol scales",
        summary: "Sets the map scale (symbols and names together) and/or the symbol scale (symbols only; names stay as they are), the first from 0.25 to 64 and the second from 0.25 to 256, live in one undo step, re-spacing unlocked symbol fills. Names take the map scale times the map's name calibration, which this command never changes, so it is not map.set_content_scale: that older command resets both numbers and sets the calibration from its value, moving names too. City and Battle calibration is provisional; Battle has no names style.",
        beginner: "Change the size of symbols, and names with them, across the map.",
        area: Area::Map,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<SetScales>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps,
        run: run_scales,
    },
];

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetScale {
    /// A finite factor from 0.25 to 64.
    pub scale: f64,
}
impl ParamType for SetScale {
    fn check(&self) -> Result<(), ToolError> {
        check_factor("scale", self.scale)
    }
}

/// `map.set_scale`'s parameters: either number may be given, and at least one must be.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetScales {
    /// "Map scale": a finite factor from 0.25 to 64 (1 at a new map).
    #[serde(default)]
    pub map_scale: Option<f64>,
    /// "Symbol scale": a finite factor from 0.25 to 256. A new map has its extent's calibration: 28 on a World map 2048 units across, 20 on
    /// a City map, and 64 on a Battle map, a cell's side in map units. The window shows it as a share of what a new map has.
    #[serde(default)]
    pub symbol_scale: Option<f64>,
}
impl ParamType for SetScales {
    fn check(&self) -> Result<(), ToolError> {
        if self.map_scale.is_none() && self.symbol_scale.is_none() {
            return Err(fantasymapcraft_engine::invalid!("map_scale", "give map_scale, symbol_scale, or both"));
        }
        if let Some(scale) = self.map_scale {
            check_factor("map_scale", scale)?;
        }
        if self.symbol_scale.is_some_and(|s| !(MapSettings::SCALE_MIN..=MapSettings::SYMBOL_SCALE_MAX).contains(&s)) {
            return Err(fantasymapcraft_engine::invalid!("symbol_scale", "must be finite and from 0.25 to 256"));
        }
        Ok(())
    }
}

fn check_factor(field: &'static str, scale: f64) -> Result<(), ToolError> {
    if !(MapSettings::SCALE_MIN..=MapSettings::SCALE_MAX).contains(&scale) {
        return Err(fantasymapcraft_engine::invalid!(field, "must be finite and from 0.25 to 64"));
    }
    Ok(())
}

pub(crate) fn deps(_: &Value, map: Option<&Map>) -> ReadWriteSet {
    let fills = map.map_or(0, |m| m.objects().iter().filter(|o| matches!(o.payload(), Payload::FillArea(_))).count());
    ReadWriteSet {
        reads: Keys::whole_map(),
        writes: Keys::whole_map(),
        ids: u32::try_from(fills.saturating_mul(super::scatter::MAX_PLACED)).unwrap_or(u32::MAX),
    }
}

/// Stages `settings` (already checked to differ), having checked every drawn size fits at the
/// candidate's scales first, and re-spaces the fills in the same step. The values it answers
/// with are the caller's to add.
fn apply(tx: &mut Tx<'_>, settings: MapSettings) -> Result<Outcome, ToolError> {
    let candidate = tx.map()?.with_settings(settings.clone()).map_err(|e| ToolError::from_explain(&e))?;
    let spent = check_sizes(tx, &candidate)?;
    tx.apply(Patch::Settings { settings })?;
    super::scatter::rescale_all(tx, spent)
}

fn scales_json(settings: &MapSettings) -> Value {
    serde_json::json!({
        "map_scale": settings.map_scale(),
        "symbol_scale": settings.symbol_scale(),
        "content_scale": settings.symbol_product(),
    })
}

fn run(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<SetScale>(params)?;
    // The present meaning (D181): symbols ×S and names ×S/24, whatever the two numbers were.
    // That is the anchor at S with both numbers unset (map scale 1, symbol scale falling back
    // to S), so a map already there changes nothing.
    let current = tx.map()?.settings().clone();
    let mut settings = current.clone();
    settings.content_scale = Some(p.scale);
    settings.map_scale = None;
    settings.symbol_scale = None;
    if settings == current {
        let mut outcome = Outcome::value(serde_json::json!({"scale": p.scale, "changed": false}));
        outcome.value["map_scale"] = settings.map_scale().into();
        outcome.value["symbol_scale"] = settings.symbol_scale().into();
        outcome.value["content_scale"] = settings.symbol_product().into();
        return Ok(outcome);
    }
    let mut outcome = apply(tx, settings)?;
    outcome.value["scale"] = p.scale.into();
    outcome.value["changed"] = true.into();
    Ok(outcome)
}

fn run_scales(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<SetScales>(params)?;
    let current = tx.map()?.settings().clone();
    let mut settings = current.clone();
    if let Some(map_scale) = p.map_scale {
        settings.map_scale = Some(map_scale);
    }
    if let Some(symbol_scale) = p.symbol_scale {
        settings.symbol_scale = Some(symbol_scale);
    }
    if settings == current {
        let mut outcome = Outcome::value(scales_json(&settings));
        outcome.value["changed"] = false.into();
        return Ok(outcome);
    }
    let mut outcome = apply(tx, settings.clone())?;
    outcome.value["map_scale"] = settings.map_scale().into();
    outcome.value["symbol_scale"] = settings.symbol_scale().into();
    outcome.value["content_scale"] = settings.symbol_product().into();
    outcome.value["changed"] = true.into();
    Ok(outcome)
}

/// Check the exact candidate chain before staging any patch.
pub(crate) fn check_sizes(tx: &Tx<'_>, candidate: &Map) -> Result<u64, ToolError> {
    // As the map is drawn; a session with no look still checks the packs' symbols.
    let mut resolver = tx.look().map_or_else(|_| Default::default(), |look| fantasymapcraft_derive::Resolver::of(Some(candidate), tx.packs(), look));
    let mut work = fantasymapcraft_derive::Work::new(
        fantasymapcraft_derive::Budget::new(fantasymapcraft_engine::dependents::WORK_ALLOWANCE).map_err(|e| ToolError::from_explain(&e))?,
        tx.cancel(),
        tx.progress(),
    );
    for node in candidate.layers().iter().flat_map(|c| &c.nodes) {
        work.spend(1).map_err(|e| ToolError::from_explain(&e))?;
        let scale = candidate.effective_scale(node.id, false);
        for &id in node.objects() {
            work.spend(1).map_err(|e| ToolError::from_explain(&e))?;
            let object = candidate.object(id).ok_or(fantasymapcraft_engine::invalid!("id", "does not exist"))?;
            let fits = match object.payload() {
                Payload::Instance { choice, xform, placement, .. } if !placement.tombstone => resolver
                    .fits(tx.packs(), super::symbol::mode_of(candidate.kind()), choice, xform, scale, &mut work)
                    .map_err(|e| ToolError::from_explain(&e))?,
                Payload::Label(label) => {
                    let size = super::label::effective_size(tx, label, candidate.effective_scale(node.id, true))?;
                    (fantasymapcraft_derive::text::MIN_SIZE_MU..=fantasymapcraft_derive::text::MAX_SIZE_MU).contains(&size)
                }
                _ => true,
            };
            if !fits {
                return Err(ToolError::Failed(
                    fantasymapcraft_base::Message::new("Object {id} would exceed the drawing size limits at this scale.")
                        .with("id", fantasymapcraft_base::Arg::Literal(id.raw().to_string())),
                ));
            }
        }
    }
    Ok(work.spent())
}
