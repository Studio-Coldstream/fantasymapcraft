//! Moving a whole stack (R5 CO2b): every coordinate by the same step, exactly, and each owner told
//! how far it has been moved, so its body and its edge's noise stay those it was drawn with.

use fantasymapcraft_geom::GridRect;

use super::*;
use crate::Knot;

impl EntryContent {
    fn moved(&self, by: GridPoint, limits: &Limits) -> Result<EntryContent, BrushModelError> {
        Ok(match self {
            EntryContent::Ribbon(r) => {
                let mut r = r.clone();
                for k in r.parts.iter_mut().flat_map(|p| &mut p.knots) {
                    let to = k.pos().moved(by, limits)?;
                    (k.x, k.y) = (to.x, to.y);
                }
                r.overrides.moved = further(r.overrides.moved, by);
                EntryContent::Ribbon(r)
            }
            EntryContent::Polygon(p) => {
                EntryContent::Polygon(PolygonEntry { body: p.body.clone().moved(by, limits)?, tips: p.tips.as_ref().map(|t| t.moved(by)), ..p.clone() })
            }
        })
    }
}

impl Tips {
    fn moved(&self, by: GridPoint) -> Tips {
        Tips { moved: further(self.moved, by), ..self.clone() }
    }
}

impl BaseRun {
    /// The run moved: what its edge reads, a stroke's offset or its tips'. A run with a smooth edge has
    /// neither, and is the same run.
    pub(super) fn moved(&self, by: GridPoint) -> Result<BaseRun, BrushModelError> {
        let Some(settled) = &self.settled else { return Ok(self.clone()) };
        let mut content = self.to_content();
        match &settled.tips {
            Some(tips) => content.settled = Some(SettledRun { tips: Some(tips.moved(by)), ..settled.clone() }),
            None if settled.draw_scale.is_some() => content.overrides.moved = further(self.overrides.moved, by),
            None => return Ok(self.clone()),
        }
        BaseRun::new(content)
    }
}

fn further(moved: [i64; 2], by: GridPoint) -> [i64; 2] {
    [moved[0].saturating_add(by.x), moved[1].saturating_add(by.y)]
}

impl Painted {
    /// The bounds of everything stored: the outlines, the strokes' knots (not their bodies) and the
    /// fills' bodies.
    pub fn extent(&self) -> Option<GridRect> {
        let entry = |e: &Entry| match e.content() {
            EntryContent::Ribbon(r) => GridRect::bounding(r.knots().map(Knot::pos)),
            EntryContent::Polygon(p) => p.body.bounds(),
        };
        let outlines = [self.outline.bounds(), self.base.as_ref().and_then(|b| b.outline.bounds())];
        outlines.into_iter().chain(self.entries.iter().map(entry)).flatten().reduce(GridRect::union)
    }

    /// The whole stack moved by `by`: what painting it there would have given, with the detail it
    /// has here. Moving it back gives the stack again, bit for bit. Refused when anything of it
    /// would leave `limits`.
    pub fn moved(&self, by: GridPoint, limits: &Limits) -> Result<Painted, BrushModelError> {
        if by == GridPoint::new(0, 0) {
            return Ok(self.clone());
        }
        let base = |b: &Base| {
            Ok::<_, BrushModelError>(Base { outline: b.outline.moved(by, limits)?, runs: b.runs.iter().map(|r| r.moved(by)).collect::<Result<_, _>>()? })
        };
        Ok(Painted {
            base: self.base.as_ref().map(base).transpose()?,
            entries: self.entries.iter().map(|e| Entry::new(e.content().moved(by, limits)?)).collect::<Result<_, _>>()?,
            outline: self.outline.moved(by, limits)?,
        })
    }
}
