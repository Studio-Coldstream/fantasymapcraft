// Canonical noise on the GPU (crates/gpu/src/noise.rs): `brush::noise` in WGSL. Original code
// written for FantasyMapCraft.
//
// WGSL has no 64-bit integers, so a u64 is a vec2<u32> (low, high) and SplitMix64's wrapping
// multiplications are done in 16-bit pieces: the hash of a cell corner is the same 64 bits as
// `brush`'s. The corner's value keeps the hash's top 24 bits (an f32 holds no more), and the fade
// and interpolation run in f32.
//
// A field is a record of `data` texels written by `noise::field_texels`:
//   texel 0:          amplitude (f32 bits), style (2 for Rocky), key low, key high
//   texel 1 + 2k:     octave k's cell side (f32 bits), its share (f32 bits), base cell x (low, high)
//   texel 2 + 2k:     base cell y (low, high), fraction x, fraction y (f32 bits)
// The base cells and fractions are those of the field's anchor (a map position, in quanta), so a
// point is passed as its offset from the anchor: the integer cell is found exactly, whatever the
// distance from the map's origin. The including shader defines `data(i)`.

const FIELD_TEXELS: u32 = 17u;
const OCTAVES: u32 = 8u;

fn u64_shr(a: vec2<u32>, s: u32) -> vec2<u32> {
    // 0 < s < 32.
    return vec2<u32>((a.x >> s) | (a.y << (32u - s)), a.y >> s);
}

// The full 64-bit product of two u32.
fn mul_wide(a: u32, b: u32) -> vec2<u32> {
    let a0 = a & 0xffffu;
    let a1 = a >> 16u;
    let b0 = b & 0xffffu;
    let b1 = b >> 16u;
    let p00 = a0 * b0;
    let p01 = a0 * b1;
    let p10 = a1 * b0;
    let p11 = a1 * b1;
    let mid = (p00 >> 16u) + (p01 & 0xffffu) + (p10 & 0xffffu);
    return vec2<u32>((p00 & 0xffffu) | (mid << 16u), p11 + (p01 >> 16u) + (p10 >> 16u) + (mid >> 16u));
}

// a * b modulo 2^64.
fn u64_mul(a: vec2<u32>, b: vec2<u32>) -> vec2<u32> {
    let w = mul_wide(a.x, b.x);
    return vec2<u32>(w.x, w.y + a.x * b.y + a.y * b.x);
}

// a + d for a signed 32-bit d, modulo 2^64.
fn u64_add_i32(a: vec2<u32>, d: i32) -> vec2<u32> {
    let lo = a.x + bitcast<u32>(d);
    let carry = select(0u, 1u, lo < a.x);
    return vec2<u32>(lo, a.y + select(0u, 0xffffffffu, d < 0) + carry);
}

// The SplitMix64 finaliser.
fn splitmix(z0: vec2<u32>) -> vec2<u32> {
    var z = z0 ^ u64_shr(z0, 30u);
    z = u64_mul(z, vec2<u32>(0x1ce4e5b9u, 0xbf58476du));
    z = z ^ u64_shr(z, 27u);
    z = u64_mul(z, vec2<u32>(0x133111ebu, 0x94d049bbu));
    return z ^ u64_shr(z, 31u);
}

// The hash of cell corner (x, y) of `octave` under `key`.
fn corner_hash(key: vec2<u32>, octave: u32, x: vec2<u32>, y: vec2<u32>) -> vec2<u32> {
    return splitmix(splitmix(splitmix(key ^ vec2<u32>(octave, 0u)) ^ x) ^ y);
}

// The corner's value in [-1, 1): the hash's top 24 bits.
fn corner_value(key: vec2<u32>, octave: u32, x: vec2<u32>, y: vec2<u32>) -> f32 {
    let h = corner_hash(key, octave, x, y);
    return f32(h.y >> 8u) * (1.0 / 8388608.0) - 1.0;
}

fn fade(t: f32) -> f32 {
    return t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
}

fn lerp1(a: f32, b: f32, f: f32) -> f32 {
    return a + f * (b - a);
}

// Value noise of `octave` at the cell (x, y) (64-bit) and the fraction `f` inside it.
fn value_noise(key: vec2<u32>, octave: u32, x: vec2<u32>, y: vec2<u32>, f: vec2<f32>) -> f32 {
    let x1 = u64_add_i32(x, 1);
    let y1 = u64_add_i32(y, 1);
    let fx = fade(f.x);
    let fy = fade(f.y);
    let low = lerp1(corner_value(key, octave, x, y), corner_value(key, octave, x1, y), fx);
    let high = lerp1(corner_value(key, octave, x, y1), corner_value(key, octave, x1, y1), fx);
    return clamp(lerp1(low, high, fy), -1.0, 1.0);
}

// The field's amplitude, in quanta.
fn field_amp(field: u32) -> f32 {
    return bitcast<f32>(data(field).x);
}

// The field's fractal sum at `q` quanta from its anchor, in [-1, 1].
fn field_noise(field: u32, q: vec2<f32>) -> f32 {
    let head = data(field);
    let key = head.zw;
    let rocky = head.y == 2u;
    var sum = 0.0;
    for (var k = 0u; k < OCTAVES; k++) {
        let a = data(field + 1u + 2u * k);
        let share = bitcast<f32>(a.y);
        if !(share > 0.0) {
            continue;
        }
        let b = data(field + 2u + 2u * k);
        let side = bitcast<f32>(a.x);
        let t = bitcast<vec2<f32>>(b.zw) + q / side;
        let fl = floor(t);
        let x = u64_add_i32(a.zw, i32(fl.x));
        let y = u64_add_i32(b.xy, i32(fl.y));
        let v = value_noise(key, k, x, y, t - fl);
        sum += share * select(v, 1.0 - 2.0 * abs(v), rocky);
    }
    return clamp(sum, -1.0, 1.0);
}
