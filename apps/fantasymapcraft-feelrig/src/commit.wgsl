// The feel rig's raster dab brush (K11): the finished stroke composited onto the canvas. Colours are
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

@vertex
fn vs_full(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let x = f32((vi << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(vi & 2u) * 2.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

@group(0) @binding(0) var<uniform> commit_u: ShowUniforms;
@group(0) @binding(1) var commit_stroke: texture_2d<f32>;

// The finished stroke onto the canvas: drawn over the stroke's rectangle (a scissor), source-over.
@fragment
fn fs_commit(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let cov = textureLoad(commit_stroke, vec2<i32>(pos.xy), 0).r * commit_u.opacity;
    return commit_u.ink * cov;
}
