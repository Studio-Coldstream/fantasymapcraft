// The compositor (crates/gpu/src/compositor.rs). Original code written for FantasyMapCraft.
// Tiles are read texel for texel (`textureLoad`, no filtering), each placed at whole pixels, so a
// target pixel shows exactly one texel of each tile over it. Surfaces are the target's size and
// read at the same pixel.

struct Globals {
    // The target's size in pixels.
    size: vec2<f32>,
    // The opacity masked content keeps beyond the sheet.
    outside: f32,
    pad: f32,
}

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var atlas: texture_2d_array<f32>;
@group(0) @binding(2) var mask: texture_2d<f32>;

struct Placed {
    // Top-left corner in target pixels.
    @location(0) origin: vec2<i32>,
    // The tile's size in pixels.
    @location(1) size: vec2<u32>,
    // Its atlas slot.
    @location(2) layer: u32,
    // Bit 0: the paper mask applies; bits 16 to 31: a static run's opacity in 65535ths (a
    // consequence set's tile: its weight's f32 bits).
    @location(3) masked: u32,
}

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) origin: vec2<i32>,
    @location(1) @interpolate(flat) layer: u32,
    @location(2) @interpolate(flat) masked: u32,
}

@vertex
fn vs(@builtin(vertex_index) vi: u32, p: Placed) -> Out {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
    );
    let at = vec2<f32>(p.origin) + corners[vi] * vec2<f32>(p.size);
    var out: Out;
    out.pos = vec4<f32>(at.x / g.size.x * 2.0 - 1.0, 1.0 - at.y / g.size.y * 2.0, 0.0, 1.0);
    out.origin = p.origin;
    out.layer = p.layer;
    out.masked = p.masked;
    return out;
}

fn texel(v: Out) -> vec4<f32> {
    let px = vec2<i32>(floor(v.pos.xy));
    return textureLoad(atlas, px - v.origin, i32(v.layer), 0);
}

// Content: the tile's premultiplied colour at its run's opacity, times the paper mask's factor
// when masked; the pipeline blends it source-over.
@fragment
fn fs_content(v: Out) -> @location(0) vec4<f32> {
    let t = texel(v) * (f32(v.masked >> 16u) / 65535.0);
    if (v.masked & 1u) == 0u {
        return t;
    }
    let cov = textureLoad(mask, vec2<i32>(floor(v.pos.xy)), 0).r;
    return t * (cov + (1.0 - cov) * g.outside);
}

// The mask: a mask tile's alpha is the sheet's coverage; the pipeline keeps the larger.
@fragment
fn fs_mask(v: Out) -> @location(0) vec4<f32> {
    return vec4<f32>(texel(v).a, 0.0, 0.0, 0.0);
}

// A target run's surface (drawn offscreen, then blitted): its own tiles where its cell starts
// from them, then each wet contribution where its cell takes it.

@group(1) @binding(0) var wet_stable_low: texture_2d<f32>;
@group(1) @binding(1) var wet_stable_high: texture_2d<f32>;
@group(1) @binding(2) var wet_tail_low: texture_2d<f32>;
@group(1) @binding(3) var wet_tail_high: texture_2d<f32>;
// The overlay's area layer: exact area coverage of dried contours or an area fill (area.rs).
@group(1) @binding(4) var wet_area: texture_2d<f32>;

// The run's cells: one texel per cell of its TILE-pixel grid that meets the target, holding the
// first contribution the cell takes (bits 0-30) and whether its own tile is left out (bit 31).
@group(2) @binding(0) var cells: texture_2d<u32>;

struct RunCells {
    // The pixel of texel (0, 0)'s cell's top-left corner.
    origin: vec2<i32>,
    pad: vec2<i32>,
}

@group(2) @binding(1) var<uniform> run_cells: RunCells;

fn cell_value(px: vec2<i32>) -> u32 {
    let c = vec2<i32>(floor((vec2<f32>(px) - vec2<f32>(run_cells.origin)) / 256.0));
    let last = vec2<i32>(textureDimensions(cells)) - vec2<i32>(1);
    return textureLoad(cells, clamp(c, vec2<i32>(0), last), 0).r;
}

// A target run's own tile, where its cell starts from it.
@fragment
fn fs_start(v: Out) -> @location(0) vec4<f32> {
    if (cell_value(vec2<i32>(floor(v.pos.xy))) & 0x80000000u) != 0u {
        discard;
    }
    return texel(v);
}

// A consequence set's tile at its weight (the f32 bits in `masked`); the pipeline adds them.
@fragment
fn fs_weighted(v: Out) -> @location(0) vec4<f32> {
    return texel(v) * bitcast<f32>(v.masked);
}

struct Wet {
    @location(0) colour: vec4<f32>,
    @location(1) index: u32,
}

struct WetOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) colour: vec4<f32>,
    @location(1) @interpolate(flat) index: u32,
}

fn full(vi: u32) -> vec4<f32> {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(-1.0, 1.0),
        vec2<f32>(-1.0, 1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
    );
    return vec4<f32>(corners[vi], 0.0, 1.0);
}

@vertex
fn vs_wet(@builtin(vertex_index) vi: u32, w: Wet) -> WetOut {
    var out: WetOut;
    out.pos = full(vi);
    out.colour = w.colour;
    out.index = w.index;
    return out;
}

// The overlay's coverage (wet.rs `combine`): its eight samples, max(stable, tail) each, and its
// area layer. With no dried tile in the pixel (green and blue 0), the samples' mean, with a fill's
// alpha laid over it. With dried area A (green) holding the samples marked in blue (bits / 255):
// (1 - A) times the wet part's opacity plus A times red (the dried contours over their part),
// each part weighted by its own area. The wet part's opacity is the mean of the unmarked samples;
// when every sample is marked but A < 1, red moved toward the unmarked samples of the neighbour
// on the side alpha names (or all its samples) by at most a sixteenth of the pixel's coverage,
// and red itself when no side is named.

fn wet_samples(px: vec2<i32>) -> array<f32, 8> {
    let low = max(textureLoad(wet_stable_low, px, 0), textureLoad(wet_tail_low, px, 0));
    let high = max(textureLoad(wet_stable_high, px, 0), textureLoad(wet_tail_high, px, 0));
    return array<f32, 8>(low.x, low.y, low.z, low.w, high.x, high.y, high.z, high.w);
}

// The mean of the samples of `s` not in `bits`, and how many there are.
fn wet_part(s: array<f32, 8>, bits: u32) -> vec2<f32> {
    var sum = 0.0;
    var n = 0.0;
    for (var i = 0u; i < 8u; i++) {
        if ((bits >> i) & 1u) == 0u {
            sum += s[i];
            n += 1.0;
        }
    }
    return vec2<f32>(sum, n);
}

fn mean8(s: array<f32, 8>) -> f32 {
    return wet_part(s, 0u).x * 0.125;
}

fn wet_coverage(px: vec2<i32>) -> f32 {
    let area = textureLoad(wet_area, px, 0);
    let s = wet_samples(px);
    if area.g == 0.0 && area.b == 0.0 {
        return clamp(1.0 - (1.0 - mean8(s)) * (1.0 - area.a), 0.0, 1.0);
    }
    let bits = u32(round(area.b * 255.0));
    let own = wet_part(s, bits);
    var wet = 0.0;
    if own.y > 0.0 {
        wet = own.x / own.y;
    } else if area.g < 1.0 {
        // The dried part's value unless a neighbour says otherwise, and then moved from it by at
        // most a sixteenth of the pixel's coverage (SLIVER_CAP in wet.rs).
        wet = area.r;
        let sides = array<vec2<i32>, 8>(
            vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1),
            vec2<i32>(1, 1), vec2<i32>(-1, 1), vec2<i32>(1, -1), vec2<i32>(-1, -1),
        );
        let side = u32(round(area.a * 255.0));
        let size = vec2<i32>(textureDimensions(wet_area));
        if side > 0u && side <= 8u {
            let q = px + sides[side - 1u];
            if all(q >= vec2<i32>(0)) && all(q < size) {
                let qs = wet_samples(q);
                let theirs = wet_part(qs, u32(round(textureLoad(wet_area, q, 0).b * 255.0)));
                let borrowed = select(mean8(qs), theirs.x / max(theirs.y, 1.0), theirs.y > 0.0);
                let k = 0.0625 / (1.0 - area.g);
                wet = area.r + clamp(borrowed - area.r, -k, k);
            }
        }
    }
    return clamp((1.0 - area.g) * wet + area.g * area.r, 0.0, 1.0);
}

// Whether contribution `index` is drawn at `px`: its cell takes it.
fn takes(index: u32, px: vec2<i32>) -> bool {
    return index >= (cell_value(px) & 0x7fffffffu);
}

// An adding contribution: its coverage times its premultiplied colour, blended source-over.
@fragment
fn fs_wet_add(v: WetOut) -> @location(0) vec4<f32> {
    let px = vec2<i32>(floor(v.pos.xy));
    if !takes(v.index, px) {
        discard;
    }
    return v.colour * wet_coverage(px);
}

// An erasing contribution: alpha is its coverage, and the pipeline multiplies what is there by
// 1 - alpha.
@fragment
fn fs_wet_remove(v: WetOut) -> @location(0) vec4<f32> {
    let px = vec2<i32>(floor(v.pos.xy));
    if !takes(v.index, px) {
        discard;
    }
    return vec4<f32>(0.0, 0.0, 0.0, wet_coverage(px));
}

// A run's surface drawn into the target at its run's opacity, times the paper mask's factor when
// masked.

@group(2) @binding(2) var surface: texture_2d<f32>;

struct BlitOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) masked: u32,
    @location(1) @interpolate(flat) opacity: f32,
}

@vertex
fn vs_blit(@builtin(vertex_index) vi: u32, @location(0) masked: u32, @location(1) opacity: f32) -> BlitOut {
    var out: BlitOut;
    out.pos = full(vi);
    out.masked = masked;
    out.opacity = opacity;
    return out;
}

@fragment
fn fs_blit(v: BlitOut) -> @location(0) vec4<f32> {
    let px = vec2<i32>(floor(v.pos.xy));
    let t = textureLoad(surface, px, 0) * v.opacity;
    if v.masked == 0u {
        return t;
    }
    let m = textureLoad(mask, px, 0).r;
    return t * (m + (1.0 - m) * g.outside);
}
