// The feel rig's raster dab brush (K11): round dabs max-blended into a stroke layer. Colours are
// premultiplied sRGB-encoded values, blended as they are (as `gpu` and `render` do).

struct DabUniforms {
    size: vec2<f32>,
    pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> dab_u: DabUniforms;

struct DabOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) center: vec2<f32>,
    // radius, ramp, alpha
    @location(1) shape: vec3<f32>,
};

// One instance per dab: centre and radius in texels, the edge ramp's width, the opacity.
@vertex
fn vs_dab(@builtin(vertex_index) vi: u32, @location(0) dab: vec4<f32>, @location(1) alpha: f32) -> DabOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(-1.0, 1.0),
        vec2<f32>(-1.0, 1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
    );
    let reach = dab.z + dab.w + 1.0;
    let p = dab.xy + corners[vi] * reach;
    var out: DabOut;
    out.pos = vec4<f32>(p.x / dab_u.size.x * 2.0 - 1.0, 1.0 - p.y / dab_u.size.y * 2.0, 0.0, 1.0);
    out.center = dab.xy;
    out.shape = vec3<f32>(dab.z, dab.w, alpha);
    return out;
}

@fragment
fn fs_dab(in: DabOut) -> @location(0) vec4<f32> {
    let d = distance(in.pos.xy, in.center);
    let cov = clamp((in.shape.x - d) / in.shape.y + 0.5, 0.0, 1.0) * in.shape.z;
    return vec4<f32>(cov, 0.0, 0.0, cov);
}
