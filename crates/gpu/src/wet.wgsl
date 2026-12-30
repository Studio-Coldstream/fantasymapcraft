// The capsule wet pass (crates/gpu/src/wet.rs). Original code written for FantasyMapCraft.
//
// One instance per segment of the stroke: a quad over the segment's bounding box (grown by one
// pixel, in target pixels), whose fragments evaluate the tapered capsule's pass depth (CONCEPT
// Appendix B.1) in stroke-local f32 coordinates and write the coverage of the stated antialiasing
// rule, one channel per sample. The pipeline blends with Max, so each sample holds the deepest pass
// over all segments whatever the order or batching of the draws.

struct Wet {
    // The stroke-local position of the target's top-left corner, in quanta.
    origin: vec2<f32>,
    // The target's size in pixels.
    size: vec2<f32>,
    // Quanta per pixel.
    scale: f32,
    // The value an inside sample takes: 1 for coverage; the ink's alpha for a lattice look's flat
    // body, whose layers hold opacity.
    ink: f32,
    pad1: f32,
    pad2: f32,
}

@group(0) @binding(0) var<uniform> w: Wet;

// The pass depth of `p` and the centre-line point attaining it, c(s*), in the segment from `a` to `b` with radii `r0` at `a` and `r1` at `b`
// (B.1), in the order `brush::capsule_depth` computes it: the larger end disc for a zero-length
// segment; for |k| >= 1 the deeper end disc (ties to the later end, which gives the same depth);
// otherwise the closed-form maximiser with sqrt((1 - k)(1 + k)). Lengths are written out as
// sqrt(x * x + y * y) rather than `length`, as in the Rust.
fn capsule_pass(a: vec2<f32>, b: vec2<f32>, r0: f32, r1: f32, p: vec2<f32>) -> vec3<f32> {
    let d = b - a;
    let q = p - a;
    let len = sqrt(d.x * d.x + d.y * d.y);
    let from_a = r0 - sqrt(q.x * q.x + q.y * q.y);
    if !(len > 0.0) {
        return vec3<f32>(max(r0, r1) - sqrt(q.x * q.x + q.y * q.y), a);
    }
    let k = (r1 - r0) / len;
    if abs(k) >= 1.0 {
        let qb = p - b;
        let from_b = r1 - sqrt(qb.x * qb.x + qb.y * qb.y);
        if from_b >= from_a {
            return vec3<f32>(from_b, b);
        }
        return vec3<f32>(from_a, a);
    }
    let e = d / len;
    let x = q.x * e.x + q.y * e.y;
    let y = abs(q.x * e.y - q.y * e.x);
    // |k| < 1 in f32, so (1 - k)(1 + k) is at least about 2^-24: never 0, never NaN.
    let s_free = x + k * y / sqrt((1.0 - k) * (1.0 + k));
    let s = clamp(s_free, 0.0, len);
    let dx = x - s;
    return vec3<f32>(r0 + k * s - sqrt(dx * dx + y * y), a + e * s);
}

// The pass depth alone.
fn capsule_depth(a: vec2<f32>, b: vec2<f32>, r0: f32, r1: f32, p: vec2<f32>) -> f32 {
    return capsule_pass(a, b, r0, r1, p).x;
}

// The antialiasing rule (`wet::sample_coverage`): at each of the eight standard multisample
// positions, an inside test (D > 0 is exactly the body), as multisampling resolves; the Max over
// capsules is then the union's inside test at every sample.
const SAMPLES = array<vec2<f32>, 8>(
    vec2<f32>(1.0, -3.0), vec2<f32>(-1.0, 3.0), vec2<f32>(5.0, 1.0), vec2<f32>(-3.0, -5.0),
    vec2<f32>(-5.0, 5.0), vec2<f32>(-7.0, -1.0), vec2<f32>(3.0, 7.0), vec2<f32>(7.0, -7.0),
);
fn ramp(depth_px: f32) -> f32 {
    return select(0.0, 1.0, depth_px > 0.0);
}

struct Segment {
    // The quad: left, top, right, bottom, in target pixels.
    @location(0) rect: vec4<f32>,
    // The two ends, stroke-local, in quanta.
    @location(1) ends: vec4<f32>,
    // The radii at the two ends, in quanta.
    @location(2) radii: vec2<f32>,
}

struct SegmentOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) ends: vec4<f32>,
    @location(1) @interpolate(flat) radii: vec2<f32>,
}

@vertex
fn vs_segment(@builtin(vertex_index) vi: u32, s: Segment) -> SegmentOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
    );
    let at = mix(s.rect.xy, s.rect.zw, corners[vi]);
    var out: SegmentOut;
    out.pos = vec4<f32>(at.x / w.size.x * 2.0 - 1.0, 1.0 - at.y / w.size.y * 2.0, 0.0, 1.0);
    out.ends = s.ends;
    out.radii = s.radii;
    return out;
}

struct Samples {
    // Samples 0-3 and 4-7, one channel each.
    @location(0) low: vec4<f32>,
    @location(1) high: vec4<f32>,
}

@fragment
fn fs_segment(v: SegmentOut) -> Samples {
    // The fragment position is the pixel's centre; each sample made stroke-local.
    var out: array<f32, 8>;
    for (var i = 0; i < 8; i++) {
        let p = w.origin + (v.pos.xy + SAMPLES[i] / 16.0) * w.scale;
        out[i] = ramp(capsule_depth(v.ends.xy, v.ends.zw, v.radii.x, v.radii.y, p) / w.scale) * w.ink;
    }
    return Samples(vec4<f32>(out[0], out[1], out[2], out[3]), vec4<f32>(out[4], out[5], out[6], out[7]));
}

// The depth probe (tests and tools): one point primitive per probe, drawn into pixel (i, 0) of an
// N × 1 `R32Float` target, whose value is the depth itself.

struct Probe {
    @location(0) ends: vec4<f32>,
    @location(1) radii: vec2<f32>,
    @location(2) p: vec2<f32>,
}

struct ProbeOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) ends: vec4<f32>,
    @location(1) @interpolate(flat) radii: vec2<f32>,
    @location(2) @interpolate(flat) p: vec2<f32>,
}

@vertex
fn vs_probe(@builtin(instance_index) i: u32, probe: Probe) -> ProbeOut {
    var out: ProbeOut;
    out.pos = vec4<f32>((f32(i) + 0.5) / w.size.x * 2.0 - 1.0, 0.0, 0.0, 1.0);
    out.ends = probe.ends;
    out.radii = probe.radii;
    out.p = probe.p;
    return out;
}

@fragment
fn fs_probe(v: ProbeOut) -> @location(0) vec4<f32> {
    return vec4<f32>(capsule_depth(v.ends.xy, v.ends.zw, v.radii.x, v.radii.y, v.p), 0.0, 0.0, 0.0);
}
