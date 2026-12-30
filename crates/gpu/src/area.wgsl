// Exact-area polygon fills (crates/gpu/src/area.rs). Original code written for FantasyMapCraft.
//
// A fill is up to eight levels of closed rings, each level at its own opacity, and optionally a
// domain: rings bounding the part of the canvas the fill stands for (a lattice stroke's dried
// tiles). Every pixel's coverage by a level (and by the domain) is the signed area its rings'
// edges sweep to their right inside the pixel, summed over the edges that cross the pixel's row
// (listed in the table, level by level, the domain last), then folded by the fill rule: nonzero
// takes min(|sum|, 1), even-odd the distance of |sum| to the nearest even number. Each edge's part
// is closed form: the edge clipped to the row, split where it crosses the pixel's left and right
// sides, and each piece a trapezoid.
//
// Without a domain, the levels are laid over each other by area, 1 - prod(1 - opacity * coverage),
// written to alpha (an independent fill). With one, of area A in the pixel: red is the levels laid
// by area over the domain's part alone, 1 - prod(1 - opacity * min(coverage / A, 1)); green is A;
// blue is the domain's samples (bit i for sample i inside it: winding of the domain's edges to the
// sample's left, nonzero), as bits / 255; alpha, when every sample is in the domain but not all
// of the pixel, the side the rest lies on (a lattice stroke never holds an independent fill, so
// alpha is free). The compositor replaces those samples of the wet layers with the domain's own
// opacity, weighting each part by its area.
//
// The quads are written, not blended: a pixel's value is a function of its position and the
// table alone, so two quads over one pixel write the same value.

struct Area {
    // x: rows in the table, y: levels (without the domain), z: bit 0 for even-odd, bit 1 for a
    // domain (listed after the levels), w: the first edge texel.
    head: vec4<u32>,
    // x, y: the pixel the edges are measured from (the table's first row and column), z, w: the
    // target's size in pixels.
    frame: vec4<f32>,
    opacity: array<vec4<f32>, 2>,
}

@group(0) @binding(0) var<uniform> u: Area;
@group(0) @binding(1) var table_tex: texture_2d<u32>;

fn data(i: u32) -> vec4<u32> {
    return textureLoad(table_tex, vec2<u32>(i % 1024u, i / 1024u), 0);
}

struct Quad {
    // left, top, right, bottom in target pixels.
    @location(0) rect: vec4<f32>,
}

struct QuadOut {
    @builtin(position) pos: vec4<f32>,
}

@vertex
fn vs_quad(@builtin(vertex_index) vi: u32, q: Quad) -> QuadOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
    );
    let at = mix(q.rect.xy, q.rect.zw, corners[vi]);
    var out: QuadOut;
    out.pos = vec4<f32>(at.x / u.frame.z * 2.0 - 1.0, 1.0 - at.y / u.frame.w * 2.0, 0.0, 1.0);
    return out;
}

// The area of a height-`h` strip of the pixel to the right of a straight piece of edge running
// from `a` to `b` (its offsets from the pixel's left side) that does not cross either side.
fn trapezoid(h: f32, a: f32, b: f32) -> f32 {
    return h * (1.0 - 0.5 * (clamp(a, 0.0, 1.0) + clamp(b, 0.0, 1.0)));
}

// The area of the strip of height `h` to the right of a straight edge from offset `u0` (top) to
// `u1` (bottom), split where it crosses the pixel's sides (0 and 1).
fn strip(h: f32, u0: f32, u1: f32) -> f32 {
    var cuts = array<f32, 2>(0.0, 1.0);
    if u1 < u0 {
        cuts = array<f32, 2>(1.0, 0.0);
    }
    let lo = min(u0, u1);
    let hi = max(u0, u1);
    var total = 0.0;
    var t_prev = 0.0;
    var u_prev = u0;
    for (var k = 0u; k < 2u; k++) {
        let c = cuts[k];
        if lo < c && c < hi {
            let t = (c - u0) / (u1 - u0);
            total += trapezoid(h * (t - t_prev), u_prev, c);
            t_prev = t;
            u_prev = c;
        }
    }
    return total + trapezoid(h * (1.0 - t_prev), u_prev, u1);
}

// One edge's signed part in the pixel whose top-left corner is `p` (edge coordinates and `p` both
// measured from the table's first pixel): +1 for an edge running down, -1 up.
fn edge_area(e: vec4<f32>, p: vec2<f32>) -> f32 {
    var a = e.xy - p;
    var b = e.zw - p;
    var dir = 1.0;
    if b.y < a.y {
        let t = a;
        a = b;
        b = t;
        dir = -1.0;
    }
    if b.y <= 0.0 || a.y >= 1.0 || b.y == a.y {
        return 0.0;
    }
    let slope = (b.x - a.x) / (b.y - a.y);
    let y0 = max(a.y, 0.0);
    let y1 = min(b.y, 1.0);
    var x0 = a.x;
    if a.y < 0.0 {
        x0 = a.x - a.y * slope;
    }
    var x1 = b.x;
    if b.y > 1.0 {
        x1 = a.x + (1.0 - a.y) * slope;
    }
    return dir * strip(y1 - y0, x0, x1);
}

fn fold(sum: f32) -> f32 {
    let s = abs(sum);
    if (u.head.z & 1u) == 1u {
        let m = s - 2.0 * floor(0.5 * s);
        return min(m, 2.0 - m);
    }
    return min(s, 1.0);
}

const SAMPLES = array<vec2<f32>, 8>(
    vec2<f32>(1.0, -3.0), vec2<f32>(-1.0, 3.0), vec2<f32>(5.0, 1.0), vec2<f32>(-3.0, -5.0),
    vec2<f32>(-5.0, 5.0), vec2<f32>(-7.0, -1.0), vec2<f32>(3.0, 7.0), vec2<f32>(7.0, -7.0),
);

// The signed area of list `k` of `row` in the pixel at `p`.
fn level_sum(row: u32, k: u32, lists: u32, p: vec2<f32>) -> f32 {
    let list = data(row * lists + k);
    var sum = 0.0;
    for (var i = 0u; i < list.y; i++) {
        sum += edge_area(bitcast<vec4<f32>>(data(u.head.w + list.x + i)), p);
    }
    return sum;
}

// The winding number of list `k`'s edges to the left of point `q` (edges counted where
// y0 <= q.y < y1, crossing at or left of q.x), so a rectangle holds its left and top sides.
fn winding_left(row: u32, k: u32, lists: u32, q: vec2<f32>) -> i32 {
    let list = data(row * lists + k);
    var w = 0;
    for (var i = 0u; i < list.y; i++) {
        let e = bitcast<vec4<f32>>(data(u.head.w + list.x + i));
        let lo = min(e.y, e.w);
        let hi = max(e.y, e.w);
        if lo <= q.y && q.y < hi {
            let x = e.x + (q.y - e.y) * (e.z - e.x) / (e.w - e.y);
            if x <= q.x {
                w += select(-1, 1, e.w > e.y);
            }
        }
    }
    return w;
}

@fragment
fn fs_fill(v: QuadOut) -> @location(0) vec4<f32> {
    let p = floor(v.pos.xy) - u.frame.xy;
    let row = i32(p.y);
    if row < 0 || u32(row) >= u.head.x {
        return vec4<f32>(0.0);
    }
    let r = u32(row);
    let domain = (u.head.z & 2u) == 2u;
    let lists = u.head.y + select(0u, 1u, domain);
    if !domain {
        var clear = 1.0;
        for (var k = 0u; k < u.head.y; k++) {
            clear *= 1.0 - u.opacity[k / 4u][k % 4u] * fold(level_sum(r, k, lists, p));
        }
        return vec4<f32>(0.0, 0.0, 0.0, 1.0 - clear);
    }
    // The domain is nonzero whatever the levels' rule: its rings are disjoint rectangles.
    let a = min(abs(level_sum(r, u.head.y, lists, p)), 1.0);
    var bits = 0u;
    for (var s = 0u; s < 8u; s++) {
        if winding_left(r, u.head.y, lists, p + vec2<f32>(0.5) + SAMPLES[s] / 16.0) != 0 {
            bits |= 1u << s;
        }
    }
    var clear = 1.0;
    if a > 0.0 {
        for (var k = 0u; k < u.head.y; k++) {
            clear *= 1.0 - u.opacity[k / 4u][k % 4u] * min(fold(level_sum(r, k, lists, p)) / a, 1.0);
        }
    }
    // Where every sample is dried but some of the pixel is not, which side the rest lies on: the
    // first probe a 256th of a pixel inside an edge or corner that is outside the domain (1 to 8:
    // right, left, down, up, then the corners), so the compositor can take the wet part from the
    // neighbour there. 0 for none.
    var side = 0u;
    if bits == 255u && a < 1.0 {
        let e = 1.0 / 256.0;
        let probes = array<vec2<f32>, 8>(
            vec2<f32>(1.0 - e, 0.5), vec2<f32>(e, 0.5), vec2<f32>(0.5, 1.0 - e), vec2<f32>(0.5, e),
            vec2<f32>(1.0 - e, 1.0 - e), vec2<f32>(e, 1.0 - e), vec2<f32>(1.0 - e, e), vec2<f32>(e, e),
        );
        for (var k = 0u; k < 8u; k++) {
            if winding_left(r, u.head.y, lists, p + probes[k]) == 0 {
                side = k + 1u;
                break;
            }
        }
    }
    return vec4<f32>(1.0 - clear, a, f32(bits) / 255.0, f32(side) / 255.0);
}
