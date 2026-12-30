//! Integration tests of `fantasymapcraft-render` (one binary, AGENTS.md rule 30): what the CPU
//! reference covers and in what order, bands and tiles agreeing, cancellation, PNG export
//! against the raster, the SVG writer's form and stability, and hostile display lists.
//!
//! No golden images: every check is a relation (inside, outside, equal to another rendering),
//! so none depends on bytes we chose.

mod coast;
mod export;
mod glb;
mod golden;
mod ground;
mod hairline;
mod hostile;
mod instances;
mod junctions;
mod labels;
mod paper;
mod pdf;
mod picture;
mod raster;
mod rolled;
mod svg;
mod tiles;

use std::sync::Arc;

use fantasymapcraft_base::Limits;
use fantasymapcraft_base::io::{IoRefusal, RefusalKind, Sink};
use fantasymapcraft_derive::{
    Backend, CancelToken, ClipRef, Defs, DisplayList, Item, Lod, NoProgress, Opacity, Output, Paint, PathStyle, Pixels, Target, ViewId,
};
use fantasymapcraft_doc::CoreKind;
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};
use fantasymapcraft_pack::Colour;
use fantasymapcraft_render::CpuBackend;

/// Quanta per pixel in the tests' usual mapping.
pub const Q: i64 = 16;
pub const PAPER: Colour = Colour([0xf0, 0xe6, 0xd2, 0xff]);
pub const LAND: Colour = Colour([0x3c, 0x8c, 0x3c, 0xff]);
pub const WATER: Colour = Colour([0x28, 0x50, 0xb4, 0xff]);

/// The rectangle `[x0, x1] × [y0, y1]` in quanta, as a region.
pub fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Arc<MultiPolygon> {
    let ring = Ring::new([(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| GridPoint::new(x, y)), &Limits::default()).unwrap();
    Arc::new(MultiPolygon::new([Polygon::new(ring.with_winding(fantasymapcraft_geom::Winding::CounterClockwise), [])]))
}

/// The rectangle of pixels `[x0, x1] × [y0, y1]` in the usual mapping.
pub fn px_rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Arc<MultiPolygon> {
    rect(x0 * Q, y0 * Q, x1 * Q, y1 * Q)
}

pub fn fill(geom: Arc<MultiPolygon>, c: Colour) -> Item {
    Item::Path { geom, style: PathStyle::Fill, paint: Paint::Solid(c) }
}

pub fn group(layer: CoreKind, opacity: f64, clip: Option<ClipRef>, items: Vec<Item>) -> Item {
    Item::Group { layer, object: None, consequence: false, opacity: Opacity::new(opacity).unwrap(), clip, items }
}

pub fn list(items: Vec<Item>, defs: Defs) -> DisplayList {
    DisplayList::new(items, defs, ViewId(1), Lod::FULL).unwrap()
}

/// The area of a `w × h` pixel raster in the usual mapping.
pub fn area(w: u32, h: u32) -> GridRect {
    GridRect::new(GridPoint::new(0, 0), GridPoint::new(i64::from(w) * Q, i64::from(h) * Q))
}

pub fn raster(dl: &DisplayList, w: u32, h: u32) -> Pixels {
    render_in(dl, area(w, h), w, h)
}

pub fn render_in(dl: &DisplayList, area: GridRect, w: u32, h: u32) -> Pixels {
    match CpuBackend.render(dl, Target::raster(area, w, h).unwrap(), &CancelToken::new(), &NoProgress).unwrap() {
        Output::Pixels(p) => p,
        other => panic!("not pixels: {other:?}"),
    }
}

/// The premultiplied RGBA of pixel `(x, y)`.
pub fn at(p: &Pixels, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * p.width() + x) * 4) as usize;
    p.rgba()[i..i + 4].try_into().unwrap()
}

/// A sink that keeps what it is given.
#[derive(Default)]
pub struct VecSink(pub Vec<u8>);

impl Sink for VecSink {
    fn write_all(&mut self, bytes: &[u8]) -> Result<(), IoRefusal> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
    fn sync_data(&mut self) -> Result<(), IoRefusal> {
        Ok(())
    }
    fn sync_all(&mut self) -> Result<(), IoRefusal> {
        Ok(())
    }
}

/// A sink that refuses every write once `room` bytes are taken.
pub struct FullSink {
    pub room: usize,
}

impl Sink for FullSink {
    fn write_all(&mut self, bytes: &[u8]) -> Result<(), IoRefusal> {
        if bytes.len() > self.room {
            return Err(IoRefusal::new(RefusalKind::StorageFull, "the disk is full"));
        }
        self.room -= bytes.len();
        Ok(())
    }
    fn sync_data(&mut self) -> Result<(), IoRefusal> {
        Ok(())
    }
    fn sync_all(&mut self) -> Result<(), IoRefusal> {
        Ok(())
    }
}

/// A sink that refuses its write call number `fail_at` (from 0) and counts the calls it gets.
pub struct FailAt {
    pub fail_at: usize,
    pub calls: usize,
}

impl Sink for FailAt {
    fn write_all(&mut self, _: &[u8]) -> Result<(), IoRefusal> {
        let call = self.calls;
        self.calls += 1;
        if call == self.fail_at { Err(IoRefusal::new(RefusalKind::Io, "the device went away")) } else { Ok(()) }
    }
    fn sync_data(&mut self) -> Result<(), IoRefusal> {
        Ok(())
    }
    fn sync_all(&mut self) -> Result<(), IoRefusal> {
        Ok(())
    }
}

/// A sink that refuses the write holding byte `at` of the stream (counting from 0), and every
/// write after it.
pub struct FailAtByte {
    pub at: usize,
    pub taken: usize,
}

impl Sink for FailAtByte {
    fn write_all(&mut self, bytes: &[u8]) -> Result<(), IoRefusal> {
        if self.taken + bytes.len() > self.at {
            return Err(IoRefusal::new(RefusalKind::StorageFull, "the disk is full"));
        }
        self.taken += bytes.len();
        Ok(())
    }
    fn sync_data(&mut self) -> Result<(), IoRefusal> {
        Ok(())
    }
    fn sync_all(&mut self) -> Result<(), IoRefusal> {
        Ok(())
    }
}

/// Progress that cancels the token when the work reports itself complete.
pub struct CancelAtEnd<'a>(pub &'a CancelToken);

impl fantasymapcraft_derive::Progress for CancelAtEnd<'_> {
    fn report(&self, done: u64, total: u64) {
        if done == total {
            self.0.cancel();
        }
    }
}
