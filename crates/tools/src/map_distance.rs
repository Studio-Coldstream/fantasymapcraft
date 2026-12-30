//! Real-world distance per map unit (R5 EX3): stored on `MapSettings` for scale bars.
//!
//! Changing this setting changes nothing drawn yet (scale bar drawing is separate) and does not
//! re-space fills: it writes only `Key::Settings` via `Patch::Settings` and reserves no ids.

use fantasymapcraft_base::QUANTA_PER_MU;
use fantasymapcraft_doc::{Map, MapDistance, MapSettings};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

pub const SPECS: &[ToolSpec] = &[ToolSpec {
    id: "map.set_distance",
    title: "Set map distance scale",
    summary: "Sets what one map unit measures in real-world distance (used by scale bars), given a unit name and either `per_mu` (1e-6 to 1e6) or `across` (the distance across the map's width), or clears it with `clear: true` alone. One undo step; changes nothing drawn yet.",
    beginner: "Set what distances on the map measure, such as miles or kilometres.",
    area: Area::Map,
    modes: ModeSet::ALL,
    effects: Effects::EDITS,
    params: Params::of::<SetDistance>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps,
    run,
}];

/// `map.set_distance`'s parameters: give `unit` with exactly one of `per_mu` or `across`, or
/// `clear: true` alone to remove the setting.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetDistance {
    /// The real-world unit name ("miles", "km", "leagues", "days on foot"): 1 to 24 characters
    /// after trimming.
    #[serde(default)]
    #[schemars(transform = fantasymapcraft_engine::tools::describe_name)]
    pub unit: Option<String>,
    /// How many of `unit` one map unit measures: finite, from 1e-6 to 1e6. Give this or `across`.
    #[serde(default)]
    pub per_mu: Option<f64>,
    /// How many of `unit` the map's whole width measures (divided by the map extent's width to
    /// give `per_mu`, which must lie in 1e-6 to 1e6). Give this or `per_mu`.
    #[serde(default)]
    pub across: Option<f64>,
    /// When `true` alone, removes the map's distance setting.
    #[serde(default)]
    pub clear: Option<bool>,
}

impl ParamType for SetDistance {
    fn check(&self) -> Result<(), ToolError> {
        match (self.clear, &self.unit, self.per_mu, self.across) {
            (Some(true), None, None, None) => Ok(()),
            (Some(_), _, _, _) => Err(fantasymapcraft_engine::invalid!(
                "clear",
                "must be given alone as `clear: true`; otherwise give `unit` with exactly one of `per_mu` or `across`."
            )),
            (None, Some(unit), Some(per_mu), None) => {
                check_unit(unit)?;
                check_per_mu("per_mu", per_mu)
            }
            (None, Some(unit), None, Some(across)) => {
                check_unit(unit)?;
                if !across.is_finite() || across <= 0.0 {
                    return Err(fantasymapcraft_engine::invalid!("across", "must be a finite positive number"));
                }
                Ok(())
            }
            (None, Some(_), Some(_), Some(_)) => Err(fantasymapcraft_engine::invalid!(
                "per_mu",
                "cannot be given with `across`: give `unit` with exactly one of `per_mu` or `across`, or `clear: true` alone."
            )),
            _ => Err(fantasymapcraft_engine::invalid!("unit", "must be given with exactly one of `per_mu` or `across`, or give `clear: true` alone.")),
        }
    }
}

fn check_unit(unit: &str) -> Result<(), ToolError> {
    fantasymapcraft_engine::tools::check_name("unit", unit, true, MapDistance::MAX_UNIT_BYTES)?;
    if unit.trim().chars().count() > MapDistance::MAX_UNIT_CHARS {
        return Err(fantasymapcraft_engine::invalid!("unit", "must be 1 to 24 characters after trimming"));
    }
    Ok(())
}

fn check_per_mu(field: &'static str, per_mu: f64) -> Result<(), ToolError> {
    if !per_mu.is_finite() || !(MapSettings::DISTANCE_PER_MU_MIN..=MapSettings::DISTANCE_PER_MU_MAX).contains(&per_mu) {
        return Err(fantasymapcraft_engine::invalid!(field, "must give a finite distance per map unit from 1e-6 to 1e6"));
    }
    Ok(())
}

fn extent_width_mu(map: &Map) -> f64 {
    let extent = map.meta().extent;
    (i128::from(extent.max().x) - i128::from(extent.min().x)) as f64 / QUANTA_PER_MU as f64
}

fn deps(_: &Value, _: Option<&Map>) -> ReadWriteSet {
    ReadWriteSet::edits(Keys::of([Key::Settings]), 0)
}

fn run(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<SetDistance>(params)?;
    let map = tx.map()?;
    let width_mu = extent_width_mu(map);
    let across_of = |per_mu: f64| per_mu * width_mu;
    let current = map.settings().clone();
    let mut settings = current.clone();
    if p.clear == Some(true) {
        settings.distance = None;
        let changed = settings != current;
        if changed {
            tx.apply(Patch::Settings { settings })?;
        }
        return Ok(Outcome::value(serde_json::json!({
            "unit": Value::Null,
            "per_mu": Value::Null,
            "across": Value::Null,
            "changed": changed,
        })));
    }
    let unit = p
        .unit
        .as_deref()
        .map(str::trim)
        .ok_or(fantasymapcraft_engine::invalid!("unit", "must be given with exactly one of `per_mu` or `across`, or give `clear: true` alone."))?
        .to_owned();
    let per_mu = match (p.per_mu, p.across) {
        (Some(per_mu), None) => per_mu,
        // The width this command gave back is the setting the map has: dividing it again could
        // miss it by a rounding, and change the map.
        (None, Some(across)) if current.distance.as_ref().is_some_and(|d| across_of(d.per_mu) == across) => {
            current.distance.as_ref().map_or(across / width_mu, |d| d.per_mu)
        }
        (None, Some(across)) => {
            let per_mu = across / width_mu;
            check_per_mu("across", per_mu)?;
            per_mu
        }
        _ => {
            return Err(fantasymapcraft_engine::invalid!("per_mu", "must be given with `unit` (or give `across` instead, or `clear: true` alone)."));
        }
    };
    let distance = MapDistance { unit, per_mu };
    distance.validate().map_err(|e| ToolError::from_explain(&e))?;
    let unit_out = distance.unit.clone();
    let per_mu_out = distance.per_mu;
    let across_out = across_of(per_mu_out);
    settings.distance = Some(std::sync::Arc::new(distance));
    let changed = settings != current;
    if changed {
        tx.apply(Patch::Settings { settings })?;
    }
    Ok(Outcome::value(serde_json::json!({
        "unit": unit_out,
        "per_mu": per_mu_out,
        "across": across_out,
        "changed": changed,
    })))
}
