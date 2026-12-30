//! A Battle theme's room presets and its sheet's vignette (R4 B2): data, read from the theme
//! file's `[symbols.presets]` and `[symbols.vignette]` and checked on reading.
//!
//! **Presets** (05-themes §4.3: "warm grey flagstones with seeded joints, … charcoal walls with a
//! light top edge and a soft shadow inside"), each painted in a role of the theme's palette:
//!
//! - [`Joint`], in `joint`: flagstones laid by the grid. Each cell is split into a seeded number
//!   of flags each way, its inner joints a little out of line; the joints on the cell's own
//!   lines stay on them, so an export at whole pixels per cell keeps them on the grid (N-B-11).
//! - [`WallCap`], in `wall_cap`: the wall's light top edge, a band along the wall a share of its
//!   thickness in from the room's face.
//! - [`WallShadow`], in the translucent `shadow` (D125): the soft shadow inside a wall, a few
//!   bands laid over one another so it is darkest at the wall, at its full width where the wall
//!   stands between the room and the light and narrower where the light falls on the wall's face.
//!
//! The pack format has no preset kind yet, so they stay in the theme file (as Market Town's roof
//! preset does) until it has; the sheet's vignette is their first user.
//!
//! **The vignette**: a room drawn on the theme's sheet with these presets, its walls holding
//! openings and its floor a few props, each a slot of the theme at a seed, so the props are seen
//! in use (what `sheet::build_for` draws below the bands).

use serde::{Deserialize, Serialize};

use super::{counts, share, within};

/// The joints between flagstones (see the [module](self) docs). Lengths are cells.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Joint {
    /// How many flags a cell is split into each way, from and to (seeded per cell and way).
    pub flags: [u32; 2],
    /// A joint's width.
    pub width: f64,
    /// How far an inner joint strays from its line, at most, as a share of a flag.
    pub jitter: f64,
}

/// The wall's light top edge (see the [module](self) docs), as shares of the wall's thickness.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WallCap {
    pub width: f64,
    /// How far in from the room's face it starts.
    pub inset: f64,
}

/// The soft shadow inside a wall (see the [module](self) docs).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WallShadow {
    /// Its full width, cells, and how many bands make it.
    pub width: f64,
    pub bands: u32,
    /// Its width along a wall whose room face the light falls on, as a share of the full width.
    pub lit: f64,
}

/// A Battle theme's room presets: `[symbols.presets]`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Presets {
    pub joint: Joint,
    pub wall_cap: WallCap,
    pub shadow: WallShadow,
}

impl Presets {
    /// The first parameter out of range, by name.
    pub(crate) fn check(&self) -> Result<(), String> {
        let checks = [
            (counts(self.joint.flags, 1, 4), "joint.flags"),
            (share(self.joint.width, 0.005, 0.1), "joint.width"),
            (share(self.joint.jitter, 0.0, 0.25), "joint.jitter"),
            (share(self.wall_cap.width, 0.05, 1.0), "wall_cap.width"),
            (share(self.wall_cap.inset, 0.0, 0.95) && self.wall_cap.inset + self.wall_cap.width <= 1.0, "wall_cap.inset"),
            (share(self.shadow.width, 0.02, 1.0), "shadow.width"),
            ((1..=4).contains(&self.shadow.bands), "shadow.bands"),
            (share(self.shadow.lit, 0.0, 1.0), "shadow.lit"),
        ];
        checks.into_iter().find(|(ok, _)| !ok).map_or(Ok(()), |(_, what)| Err(what.to_owned()))
    }
}

/// The sheet's vignette: a room `room` cells inside its walls, the walls `wall` cells thick on
/// the room's edge, and what is placed in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vignette {
    pub room: [u32; 2],
    pub wall: f64,
    pub place: Vec<Placing>,
}

/// One symbol in the vignette: a slot of the theme at a seed, its anchor `at` (cells from the
/// room's inside top-left corner; an opening's on its wall's middle line) and `turn` quarter
/// turns clockwise.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placing {
    pub slot: String,
    pub seed: u64,
    pub at: [f64; 2],
    #[serde(default)]
    pub turn: u8,
}

/// The most symbols a vignette places.
pub const MAX_PLACED: usize = 32;

impl Vignette {
    /// The first thing out of range, in words; `slots` are the theme's.
    pub(crate) fn check(&self, slots: &[&str]) -> Result<(), String> {
        if !self.room.iter().all(|n| (2..=16).contains(n)) {
            return Err("room".into());
        }
        if !share(self.wall, 0.1, 0.6) {
            return Err("wall".into());
        }
        if self.place.is_empty() || self.place.len() > MAX_PLACED {
            return Err(format!("place (1 to {MAX_PLACED} symbols)"));
        }
        let [w, h] = self.room.map(f64::from);
        for p in &self.place {
            if !slots.contains(&p.slot.as_str()) {
                return Err(format!("place: `{}` is not a slot", p.slot));
            }
            if !(within([0.0, p.at[0]], 0.0, w) && within([0.0, p.at[1]], 0.0, h)) || p.turn > 3 {
                return Err(format!("place: `{}` lies outside the room or turns past three quarters", p.slot));
            }
        }
        Ok(())
    }
}
