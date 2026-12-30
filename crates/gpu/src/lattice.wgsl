// Lattice looks on the GPU (crates/gpu/src/lattice.rs). Original code written for FantasyMapCraft.
//
// The sample store's pages are mirrored into an r32float texture array, one page of 64 x 64 lattice
// points per layer, found through a page table: an open-addressed hash of page keys (linear
// probing), each entry holding the page's stable layer and its scratch layer (each + 1, 0 for
// none). A point in no page reads EMPTY (-1.25), as in `brush`.
//
// One instance per page drawn: a quad over the pixels whose lattice cell has a corner in the page.
// Each of the eight samples of a pixel finds its cell, reads the cell's four corners through the
// table (textureLoad, never the sampler: the reconstruction is bilinear by hand), and is inside a
// level as `brush::contour` contours it: the straight segments between the crossings on the cell's
// edges (crossing t measured from the corner with the smaller lattice index), with saddle cells
// joined or separated by the bilinear decider. The sample's opacity is 1 - prod(1 - opacity) over
// the levels it is inside, each level's opacity its tone times the ink's alpha (`u.tones`): the
// levels' paths laid over each other, lowest first, as the dry ink is drawn.
//
// Two modes keep the stable and tail layers exact under `max`: the stable layer reads stable pages
// and writes 0 for a cell with a corner in a scratch page; the tail layer reads scratch pages over
// stable ones and writes 0 for a cell with no corner in a scratch page. The quads are written, not
// blended: a sample's value is a function of its position and the tables alone.

const EMPTY: f32 = -1.25;
const LEVELS: u32 = 8u;

struct Lattice {
    // x: table slots (a power of two), y: most probes, z: mode (0 stable, 1 tail), w: levels.
    head: vec4<u32>,
    // x: lattice cells per pixel, y: 1 for strict levels, z, w: the target's size in pixels.
    view: vec4<f32>,
    thresholds: array<vec4<f32>, 2>,
    // Each level's opacity: its tone times the ink's alpha.
    tones: array<vec4<f32>, 2>,
}

@group(0) @binding(0) var<uniform> u: Lattice;
@group(0) @binding(1) var pages: texture_2d_array<f32>;
@group(0) @binding(2) var table_tex: texture_2d<u32>;
@group(0) @binding(3) var probe_tex: texture_2d<u32>;

fn table(i: u32) -> vec4<u32> {
    return textureLoad(table_tex, vec2<u32>(i % 1024u, i / 1024u), 0);
}

fn page_hash(k: vec2<i32>) -> u32 {
    var h = (bitcast<u32>(k.x) * 0x9e3779b1u) ^ (bitcast<u32>(k.y) * 0x85ebca77u);
    h ^= h >> 15u;
    h *= 0x2c1b3c6du;
    h ^= h >> 12u;
    return h;
}

// The page's (stable layer + 1, scratch layer + 1); 0 for none.
fn find(k: vec2<i32>) -> vec2<u32> {
    let mask = u.head.x - 1u;
    let h = page_hash(k);
    for (var p = 0u; p < u.head.y; p++) {
        let t = table((h + p) & mask);
        if t.z == 0u && t.w == 0u {
            break;
        }
        if bitcast<i32>(t.x) == k.x && bitcast<i32>(t.y) == k.y {
            return t.zw;
        }
    }
    return vec2<u32>(0u);
}

fn sane(v: f32) -> f32 {
    // Not a number, or infinite: no ink, as `brush::contour` reads it.
    if v != v || abs(v) > 3.0e38 {
        return EMPTY;
    }
    return v;
}

// The value of texel `t` of the page with `layers`, the scratch page's when `shown` and there is one.
fn value(layers: vec2<u32>, t: vec2<i32>, shown: bool) -> f32 {
    var layer = layers.x;
    if shown && layers.y > 0u {
        layer = layers.y;
    }
    if layer == 0u {
        return EMPTY;
    }
    return sane(textureLoad(pages, t, i32(layer - 1u), 0).r);
}

fn is_in(v: f32, c: f32, strict: bool) -> bool {
    return select(v >= c, v > c, strict);
}

fn cross_t(va: f32, vb: f32, c: f32) -> f32 {
    return clamp((c - va) / (vb - va), 0.0, 1.0);
}

fn cross2(a: vec2<f32>, b: vec2<f32>) -> f32 {
    return a.x * b.y - a.y * b.x;
}

// Whether `f` (in [0, 1]^2 of the cell) is inside level `c` of the cell with corner values `tl`,
// `tr`, `bl`, `br`, as marching squares with the saddle decider bounds it.
fn cell_inside(tl: f32, tr: f32, bl: f32, br: f32, c: f32, strict: bool, f: vec2<f32>) -> bool {
    let itl = is_in(tl, c, strict);
    let itr = is_in(tr, c, strict);
    let ibl = is_in(bl, c, strict);
    let ibr = is_in(br, c, strict);
    let n = u32(itl) + u32(itr) + u32(ibl) + u32(ibr);
    if n == 0u {
        return false;
    }
    if n == 4u {
        return true;
    }
    let pt = vec2<f32>(cross_t(tl, tr, c), 0.0);
    let pb = vec2<f32>(cross_t(bl, br, c), 1.0);
    let pl = vec2<f32>(0.0, cross_t(tl, bl, c));
    let pr = vec2<f32>(1.0, cross_t(tr, br, c));
    // Positive on the side of the corner each segment cuts off.
    let s_tl = cross2(pl - pt, f - pt) > 0.0;
    let s_tr = cross2(pt - pr, f - pr) > 0.0;
    let s_bl = cross2(pb - pl, f - pl) > 0.0;
    let s_br = cross2(pr - pb, f - pb) > 0.0;
    if n == 1u {
        return (itl && s_tl) || (itr && s_tr) || (ibl && s_bl) || (ibr && s_br);
    }
    if n == 3u {
        return !((!itl && s_tl) || (!itr && s_tr) || (!ibl && s_bl) || (!ibr && s_br));
    }
    // Two: a half or a saddle.
    let above = cross2(pl - pr, f - pr);
    let left = cross2(pb - pt, f - pt);
    if itl && itr {
        return above > 0.0;
    }
    if ibl && ibr {
        return above < 0.0;
    }
    if itl && ibl {
        return left > 0.0;
    }
    if itr && ibr {
        return left < 0.0;
    }
    // The decider: the sign of the bilinear function at the saddle point, without a division.
    let a = tl - c;
    let b = tr - c;
    let cc = bl - c;
    let d = br - c;
    var s = b * cc - a * d;
    if itl {
        s = a * d - b * cc;
    }
    let joins = select(s >= 0.0, s > 0.0, strict);
    if itl {
        if joins {
            return !s_tr && !s_bl;
        }
        return s_tl || s_br;
    }
    if joins {
        return !s_tl && !s_br;
    }
    return s_tr || s_bl;
}

const SAMPLES = array<vec2<f32>, 8>(
    vec2<f32>(1.0, -3.0), vec2<f32>(-1.0, 3.0), vec2<f32>(5.0, 1.0), vec2<f32>(-3.0, -5.0),
    vec2<f32>(-5.0, 5.0), vec2<f32>(-7.0, -1.0), vec2<f32>(3.0, 7.0), vec2<f32>(7.0, -7.0),
);

struct Quad {
    // left, top, right, bottom in target pixels.
    @location(0) rect: vec4<f32>,
    // The page every quad of the draw measures from (the one under the target's corner).
    @location(1) key: vec2<i32>,
    // The target's top-left corner in lattice cells from that page's first point.
    @location(2) cells: vec2<f32>,
}

struct QuadOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) key: vec2<i32>,
    @location(1) @interpolate(flat) cells: vec2<f32>,
}

@vertex
fn vs_quad(@builtin(vertex_index) vi: u32, q: Quad) -> QuadOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
    );
    let at = mix(q.rect.xy, q.rect.zw, corners[vi]);
    var out: QuadOut;
    out.pos = vec4<f32>(at.x / u.view.z * 2.0 - 1.0, 1.0 - at.y / u.view.w * 2.0, 0.0, 1.0);
    out.key = q.key;
    out.cells = q.cells;
    return out;
}

// The coverage of one sample at `l` lattice cells from the first point of page `key`.
fn coverage(key: vec2<i32>, l: vec2<f32>) -> f32 {
    let fl = floor(l);
    let i = vec2<i32>(fl);
    let f = l - fl;
    let tail = u.head.z == 1u;
    var vals = array<f32, 4>(EMPTY, EMPTY, EMPTY, EMPTY);
    let offsets = array<vec2<i32>, 4>(vec2<i32>(0, 0), vec2<i32>(1, 0), vec2<i32>(0, 1), vec2<i32>(1, 1));
    var scratch = false;
    for (var k = 0u; k < 4u; k++) {
        let c = i + offsets[k];
        let layers = find(key + (c >> vec2<u32>(6u)));
        scratch = scratch || layers.y > 0u;
        vals[k] = value(layers, c & vec2<i32>(63), tail);
    }
    if scratch != tail {
        return 0.0;
    }
    let strict = u.view.y > 0.5;
    var clear = 1.0;
    for (var k = 0u; k < u.head.w; k++) {
        let c = u.thresholds[k / 4u][k % 4u];
        if cell_inside(vals[0], vals[1], vals[2], vals[3], c, strict, f) {
            clear *= 1.0 - u.tones[k / 4u][k % 4u];
        }
    }
    return 1.0 - clear;
}

struct Samples {
    @location(0) low: vec4<f32>,
    @location(1) high: vec4<f32>,
}

@fragment
fn fs_quad(v: QuadOut) -> Samples {
    var out: array<f32, 8>;
    for (var s = 0u; s < 8u; s++) {
        let l = v.cells + (v.pos.xy + SAMPLES[s] / 16.0) * u.view.x;
        out[s] = coverage(v.key, l);
    }
    return Samples(vec4<f32>(out[0], out[1], out[2], out[3]), vec4<f32>(out[4], out[5], out[6], out[7]));
}

// The table probe (tests and tools): one point per probe, the value a reader sees at a lattice
// point. A probe is (key x, key y, texel index, 1 for the shown value).

struct PointOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) i: u32,
}

@vertex
fn vs_point(@builtin(vertex_index) i: u32) -> PointOut {
    let at = vec2<f32>(f32(i % 256u) + 0.5, f32(i / 256u) + 0.5);
    var out: PointOut;
    out.pos = vec4<f32>(at.x / 256.0 * 2.0 - 1.0, 1.0 - at.y / u.view.w * 2.0, 0.0, 1.0);
    out.i = i;
    return out;
}

@fragment
fn fs_probe(v: PointOut) -> @location(0) vec4<f32> {
    let p = textureLoad(probe_tex, vec2<u32>(v.i % 1024u, v.i / 1024u), 0);
    let key = vec2<i32>(bitcast<i32>(p.x), bitcast<i32>(p.y));
    let t = vec2<i32>(i32(p.z % 64u), i32(p.z / 64u));
    return vec4<f32>(value(find(key), t, p.w == 1u), 0.0, 0.0, 0.0);
}
