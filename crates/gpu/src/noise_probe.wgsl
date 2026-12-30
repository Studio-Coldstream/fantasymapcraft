// The noise probe (crates/gpu/src/noise.rs): one point per probe, drawn into texel i of an
// R32Float target (256 to a row), whose value is the probe's field at its offset from the field's
// anchor. Original code written for FantasyMapCraft. Prepended: noise.wgsl.

struct Probe {
    // x: the target's rows.
    v: vec4<u32>,
}

@group(0) @binding(0) var<uniform> u: Probe;
@group(0) @binding(1) var data_tex: texture_2d<u32>;

fn data(i: u32) -> vec4<u32> {
    return textureLoad(data_tex, vec2<u32>(i % 1024u, i / 1024u), 0);
}

// A probe is a field record and one texel with its offset (f32 bits).
const PROBE_TEXELS: u32 = 18u;

struct PointOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) i: u32,
}

@vertex
fn vs_point(@builtin(vertex_index) i: u32) -> PointOut {
    let at = vec2<f32>(f32(i % 256u) + 0.5, f32(i / 256u) + 0.5);
    var out: PointOut;
    out.pos = vec4<f32>(at.x / 256.0 * 2.0 - 1.0, 1.0 - at.y / f32(u.v.x) * 2.0, 0.0, 1.0);
    out.i = i;
    return out;
}

@fragment
fn fs_noise(v: PointOut) -> @location(0) vec4<f32> {
    let base = v.i * PROBE_TEXELS;
    let q = bitcast<vec2<f32>>(data(base + FIELD_TEXELS).xy);
    return vec4<f32>(field_noise(base, q), 0.0, 0.0, 0.0);
}
