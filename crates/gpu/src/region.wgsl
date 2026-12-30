// The region's wet edge (crates/gpu/src/region.rs). Original code written for FantasyMapCraft.
// Prepended: noise.wgsl.
//
// Two passes. `fs_eval` displaces every boundary sample of the outline as `brush::region::edge`
// does before validation (H2): the cross-fade of the owners' fields near a junction, the smoothed
// normal (the chord between the points h before and after along the ring), the curvature and
// clearance limits, and the owners' noise; one point per sample, written to texel i of the output.
// Then each of the eight sample positions of a pixel gets two draws: the displaced rings as
// triangle fans into the stencil (incremented by front faces, decremented by back faces: the
// nonzero winding number), and a cover triangle that writes 1 into that sample's channel where the
// winding number is not 0.
//
// Lengths are quanta, local to the region's anchor (`u.anchor` texels hold nothing: positions are
// already local); all arithmetic is f32.

struct Region {
    // x: the output's rows; y: rings; z: pieces in all; w: unused.
    counts: vec4<u32>,
    // The tables' starts: fields, pieces, rings, samples.
    at: vec4<u32>,
    // The clearance grid: its hash table's start, its lists' start, its slots, its most probes.
    grid: vec4<u32>,
    // x: fade (half of l_j); y: the grid's cell side; z: 1 when nothing is displaced (over the work
    // bound); w: unused.
    lengths: vec4<f32>,
    // The view: the target's corner (local quanta), quanta per pixel, the sample's offset in
    // pixels for a fill pass.
    view: vec4<f32>,
    offset: vec4<f32>,
    // The target's size in pixels; the samples' one-hot channel for a cover pass.
    size: vec4<f32>,
    low: vec4<f32>,
    high: vec4<f32>,
    // Land edge v2, a result's factors (region.rs `FactorTable`): the hash table's slots and most
    // probes, flags (1: factors, 2: all zero); the anchor's cell; the cell side and the anchor's
    // place in its cell, in quanta.
    factor: vec4<u32>,
    factor_cell: vec4<i32>,
    factor_at: vec4<f32>,
}

@group(0) @binding(0) var<uniform> u: Region;
@group(0) @binding(1) var data_tex: texture_2d<u32>;
@group(0) @binding(2) var displaced_tex: texture_2d<f32>;
@group(0) @binding(3) var factor_tex: texture_2d<u32>;

fn data(i: u32) -> vec4<u32> {
    return textureLoad(data_tex, vec2<u32>(i % 1024u, i / 1024u), 0);
}

const LAMBDA_AMPS: f32 = 4.0;
const CURVATURE_FRACTION: f32 = 0.5;
const RHO_C_AMPS: f32 = 4.0;
const CLEARANCE_FRACTION: f32 = 0.4;
const ADJACENT_RHO: f32 = 2.0;

// A piece: texel 0 its ends (f32 bits), texel 1 its length (f32 bits), field, ring and kept flag.
struct Piece {
    a: vec2<f32>,
    b: vec2<f32>,
    len: f32,
    field: u32,
    // 1 on a ring the result shown gave back as stored (land edge v2): not displaced.
    kept: u32,
}

fn piece(j: u32) -> Piece {
    let t0 = data(u.at.y + 2u * j);
    let t1 = data(u.at.y + 2u * j + 1u);
    return Piece(bitcast<vec2<f32>>(t0.xy), bitcast<vec2<f32>>(t0.zw), bitcast<f32>(t1.x), t1.y, t1.w);
}

fn piece_at(p: Piece, off: f32) -> vec2<f32> {
    var t = 0.0;
    if p.len > 0.0 {
        t = off / p.len;
    }
    return p.a + (p.b - p.a) * t;
}

// A ring's pieces are [first, first + n); local index k is piece first + k.
struct Ring {
    first: u32,
    n: u32,
    perimeter: f32,
}

fn ring(r: u32) -> Ring {
    let t = data(u.at.z + r);
    return Ring(t.x, t.y, bitcast<f32>(t.z));
}

fn step_from(n: u32, i: u32, forward: bool) -> u32 {
    if n == 0u {
        return 0u;
    }
    if forward {
        return (i + 1u) % n;
    }
    return (i + n - 1u) % n;
}

fn unit(v: vec2<f32>) -> vec3<f32> {
    let len = sqrt(v.x * v.x + v.y * v.y);
    if len > 0.0 {
        return vec3<f32>(v / len, 1.0);
    }
    return vec3<f32>(0.0, 0.0, 0.0);
}

// The point `dist` along the ring from offset `off` of piece `i`.
fn walk(g: Ring, i0: u32, off0: f32, dist0: f32, forward: bool) -> vec2<f32> {
    var i = i0;
    var off = off0;
    var dist = dist0;
    for (var s = 0u; s <= g.n; s++) {
        let p = piece(g.first + i);
        var room = off;
        if forward {
            room = p.len - off;
        }
        if dist <= room {
            return piece_at(p, select(off - dist, off + dist, forward));
        }
        dist -= room;
        i = step_from(g.n, i, forward);
        off = select(piece(g.first + i).len, 0.0, forward);
    }
    return piece_at(piece(g.first + i), off);
}

// The nearest change of field within `reach` along the ring: (distance, field, found).
fn junction(g: Ring, i: u32, off: f32, reach: f32, forward: bool) -> vec3<f32> {
    let own = piece(g.first + i);
    var d = off;
    if forward {
        d = own.len - off;
    }
    var j = i;
    for (var s = 0u; s < g.n; s++) {
        if d >= reach {
            return vec3<f32>(0.0);
        }
        j = step_from(g.n, j, forward);
        let q = piece(g.first + j);
        if q.field != own.field {
            return vec3<f32>(d, f32(q.field), 1.0);
        }
        d += q.len;
    }
    return vec3<f32>(0.0);
}

// How many further pieces start within `dist` along the ring.
fn reached(g: Ring, i: u32, off: f32, dist: f32, forward: bool) -> u32 {
    let own = piece(g.first + i);
    var d = off;
    if forward {
        d = own.len - off;
    }
    var j = i;
    var count = 0u;
    while d < dist && count < g.n {
        j = step_from(g.n, j, forward);
        count += 1u;
        d += piece(g.first + j).len;
    }
    return count;
}

fn distance(p: vec2<f32>, q: Piece) -> f32 {
    let e = q.b - q.a;
    let len2 = e.x * e.x + e.y * e.y;
    var t = 0.0;
    if len2 > 0.0 {
        t = clamp(((p.x - q.a.x) * e.x + (p.y - q.a.y) * e.y) / len2, 0.0, 1.0);
    }
    let d = p - (q.a + e * t);
    return sqrt(d.x * d.x + d.y * d.y);
}

fn cell_hash(x: i32, y: i32) -> u32 {
    var h = (bitcast<u32>(x) * 0x9e3779b1u) ^ (bitcast<u32>(y) * 0x85ebca77u);
    h ^= h >> 15u;
    h *= 0x2c1b3c6du;
    h ^= h >> 12u;
    return h;
}

// The grid cell's list: (first entry + 1, entries); 0 for an empty cell.
fn cell_list(x: i32, y: i32) -> vec2<u32> {
    let mask = u.grid.z - 1u;
    let h = cell_hash(x, y);
    for (var p = 0u; p < u.grid.w; p++) {
        let t = data(u.grid.x + ((h + p) & mask));
        if t.z == 0u && t.w == 0u {
            break;
        }
        if bitcast<i32>(t.x) == x && bitcast<i32>(t.y) == y {
            return t.zw;
        }
    }
    return vec2<u32>(0u);
}

// A corner's factor from the table (1 where the table has none), as brush's `EdgeFactors` keeps it.
fn factor_corner(x: i32, y: i32) -> f32 {
    let mask = u.factor.x - 1u;
    let h = cell_hash(x, y);
    for (var p = 0u; p < u.factor.y; p++) {
        let i = (h + p) & mask;
        let t = textureLoad(factor_tex, vec2<u32>(i % 1024u, i / 1024u), 0);
        if t.z == 0u && t.w == 0u {
            break;
        }
        if bitcast<i32>(t.x) == x && bitcast<i32>(t.y) == y {
            return bitcast<f32>(t.z);
        }
    }
    return 1.0;
}

// The factor at a local position: the corners of its cell blended bilinearly (brush's
// `EdgeFactors::at`); 1 without factors.
fn factor_of(pos: vec2<f32>) -> f32 {
    if (u.factor.z & 1u) == 0u {
        return 1.0;
    }
    if (u.factor.z & 2u) == 2u {
        return 0.0;
    }
    let q = (u.factor_at.yz + pos) / u.factor_at.x;
    let k = floor(q);
    let f = q - k;
    let c = u.factor_cell.xy + vec2<i32>(k);
    let k00 = factor_corner(c.x, c.y);
    let k10 = factor_corner(c.x + 1, c.y);
    let k01 = factor_corner(c.x, c.y + 1);
    let k11 = factor_corner(c.x + 1, c.y + 1);
    let low = k00 + f.x * (k10 - k00);
    let high = k01 + f.x * (k11 - k01);
    return clamp(low + f.y * (high - low), 0.0, 1.0);
}

fn list_entry(i: u32) -> u32 {
    return data(u.grid.y + i / 4u)[i % 4u];
}

// The distance from `pos` to the nearest piece not adjacent to it, at most `rho`: the pieces of the
// grid cells within `rho` (`brush` looks them up by cell the same way; within `rho` the two find the
// same pieces). `rho` is at most the cell side, so at most 3 x 3 cells.
fn clearance(ri: u32, g: Ring, i: u32, off: f32, pos: vec2<f32>, rho: f32) -> f32 {
    let along = ADJACENT_RHO * rho;
    let ahead = reached(g, i, off, along, true);
    let behind = reached(g, i, off, along, false);
    var nearest = rho;
    let side = u.lengths.y;
    let lo = vec2<i32>(floor((pos - vec2<f32>(rho)) / side));
    let hi = vec2<i32>(floor((pos + vec2<f32>(rho)) / side));
    for (var cy = lo.y; cy <= hi.y; cy++) {
        for (var cx = lo.x; cx <= hi.x; cx++) {
            let list = cell_list(cx, cy);
            if list.x == 0u {
                continue;
            }
            for (var e = 0u; e < list.y; e++) {
                let j = list_entry(list.x - 1u + e);
                let q = piece(j);
                let r = data(u.at.y + 2u * j + 1u).z;
                if r == ri {
                    let k = j - g.first;
                    if (k + g.n - i) % g.n <= ahead || (i + g.n - k) % g.n <= behind {
                        continue;
                    }
                }
                nearest = min(nearest, distance(pos, q));
            }
        }
    }
    return nearest;
}

struct Shift {
    displaced: vec2<f32>,
    normal: vec2<f32>,
    raw: f32,
    limit: f32,
}

// The displacement before validation of sample `s` (see the file's head).
fn displace(s: u32) -> Shift {
    let t0 = data(u.at.w + 2u * s);
    let t1 = data(u.at.w + 2u * s + 1u);
    let ri = t0.x;
    let i = t0.y;
    let off = bitcast<f32>(t0.z);
    let pos = bitcast<vec2<f32>>(t1.xy);
    var out = Shift(pos, vec2<f32>(0.0), 0.0, -1.0);
    if u.lengths.z > 0.5 {
        return out;
    }
    let g = ring(ri);
    let own = piece(g.first + i);
    let fade = u.lengths.x;
    let next = junction(g, i, off, fade, true);
    let prev = junction(g, i, off, fade, false);
    var w_next = 0.0;
    var f_next = own.field;
    if next.z > 0.0 {
        w_next = 0.5 * (1.0 - next.x / fade);
        f_next = u32(next.y);
    }
    var w_prev = 0.0;
    var f_prev = own.field;
    if prev.z > 0.0 {
        w_prev = 0.5 * (1.0 - prev.x / fade);
        f_prev = u32(prev.y);
    }
    let weights = array<f32, 3>(1.0 - w_next - w_prev, w_next, w_prev);
    let fields = array<u32, 3>(own.field, f_next, f_prev);
    var d = 0.0;
    var amp = 0.0;
    for (var k = 0u; k < 3u; k++) {
        let field = u.at.x + fields[k] * FIELD_TEXELS;
        let a = field_amp(field);
        if weights[k] > 0.0 && a > 0.0 {
            amp = max(amp, a);
            d += weights[k] * a * field_noise(field, pos);
        }
    }
    if d == 0.0 {
        return out;
    }
    var h = LAMBDA_AMPS * amp / 2.0;
    if g.perimeter < 4.0 * h {
        h = g.perimeter / 4.0;
    }
    let before = walk(g, i, off, h, false);
    let after = walk(g, i, off, h, true);
    let chord = unit(after - before);
    if chord.z == 0.0 {
        return out;
    }
    var limit = 3.0e38;
    let tm = unit(pos - before);
    let tp = unit(after - pos);
    if tm.z > 0.0 && tp.z > 0.0 {
        let dt = tp.xy - tm.xy;
        let turn = sqrt(dt.x * dt.x + dt.y * dt.y);
        if turn > 0.0 {
            limit = CURVATURE_FRACTION * h / turn;
        }
    }
    let rho = RHO_C_AMPS * amp;
    limit = min(limit, CLEARANCE_FRACTION * clearance(ri, g, i, off, pos, rho));
    let limited = clamp(d, -limit, limit);
    let normal = vec2<f32>(-chord.y, chord.x);
    var factor = factor_of(pos);
    if own.kept == 1u {
        factor = 0.0;
    }
    out.displaced = pos + normal * (limited * factor);
    out.normal = normal;
    out.raw = d;
    out.limit = limit;
    return out;
}

struct PointOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) i: u32,
}

@vertex
fn vs_point(@builtin(vertex_index) i: u32) -> PointOut {
    let at = vec2<f32>(f32(i % 256u) + 0.5, f32(i / 256u) + 0.5);
    var out: PointOut;
    out.pos = vec4<f32>(at.x / 256.0 * 2.0 - 1.0, 1.0 - at.y / f32(u.counts.x) * 2.0, 0.0, 1.0);
    out.i = i;
    return out;
}

struct Evaluated {
    // The displaced point and the normal (0 where nothing is displaced).
    @location(0) point: vec4<f32>,
    // raw, limit (-1 where none applies).
    @location(1) parts: vec4<f32>,
}

@fragment
fn fs_eval(v: PointOut) -> Evaluated {
    let s = displace(v.i);
    return Evaluated(vec4<f32>(s.displaced, s.normal), vec4<f32>(s.raw, s.limit, 0.0, 0.0));
}

// The fill. A ring's fan is drawn as instance (first sample, samples): triangle t joins its first
// sample with samples t + 1 and t + 2.

struct Fan {
    @location(0) ring: vec2<u32>,
}

@vertex
fn vs_fan(@builtin(vertex_index) vi: u32, f: Fan) -> @builtin(position) vec4<f32> {
    let t = vi / 3u;
    let c = vi % 3u;
    var s = f.ring.x;
    if c != 0u {
        s = f.ring.x + t + c;
    }
    let local = textureLoad(displaced_tex, vec2<u32>(s % 256u, s / 256u), 0).xy;
    // In pixels, shifted so that the pixel's centre is the sample.
    let px = (local - u.view.xy) / u.view.z - u.offset.xy;
    return vec4<f32>(px.x / u.size.x * 2.0 - 1.0, 1.0 - px.y / u.size.y * 2.0, 0.0, 1.0);
}

@fragment
fn fs_stencil() {}

@vertex
fn vs_cover(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let corners = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    return vec4<f32>(corners[vi], 0.0, 1.0);
}

struct Samples {
    @location(0) low: vec4<f32>,
    @location(1) high: vec4<f32>,
}

@fragment
fn fs_cover() -> Samples {
    return Samples(u.low, u.high);
}
