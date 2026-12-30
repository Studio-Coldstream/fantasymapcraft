// The feel rig's raster dab brush (K11): the canvas shown in the view, the stroke over it. Colours are
// premultiplied sRGB-encoded values, blended as they are (as `gpu` and `render` do).

struct ShowUniforms {
    // The texel under the target's top-left corner, and texels per target pixel.
    origin: vec2<f32>,
    texels_per_px: f32,
    opacity: f32,
    canvas: vec2<f32>,
    pad: vec2<f32>,
    paper: vec4<f32>,
    // Premultiplied.
    ink: vec4<f32>,
};

@group(0) @binding(0) var<uniform> show_u: ShowUniforms;
@group(0) @binding(1) var canvas_tex: texture_2d<f32>;
@group(0) @binding(2) var stable_tex: texture_2d<f32>;
@group(0) @binding(3) var tail_tex: texture_2d<f32>;
@group(0) @binding(4) var samp: sampler;

@vertex
fn vs_full(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let x = f32((vi << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(vi & 2u) * 2.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

@fragment
fn fs_show(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let t = show_u.origin + pos.xy * show_u.texels_per_px;
    var out = show_u.paper;
    if all(t >= vec2<f32>(0.0)) && all(t <= show_u.canvas) {
        let uv = t / show_u.canvas;
        let c = textureSampleLevel(canvas_tex, samp, uv, 0.0);
        out = c + out * (1.0 - c.a);
        let cov = max(textureSampleLevel(stable_tex, samp, uv, 0.0).r, textureSampleLevel(tail_tex, samp, uv, 0.0).r) * show_u.opacity;
        let s = show_u.ink * cov;
        out = s + out * (1.0 - s.a);
    }
    return out;
}
