//! The arithmetic of colours. What a palette is held to is tested where our themes are, in packtool's `tests/it/palette.rs`.

use fantasymapcraft_pack::Colour;
use fantasymapcraft_pack_build::palette;

#[test]
fn srgb_bytes_round_trip_through_oklab() {
    let levels: Vec<u8> = (0..=255).step_by(15).chain([1, 2, 254]).collect();
    for &r in &levels {
        for &g in &levels {
            for &b in &levels {
                let c = Colour([r, g, b, 255]);
                let back = palette::from_oklab(palette::oklab(palette::rgb(c))).map(|l| palette::encode(l).round() as i64);
                assert_eq!(back, [r as i64, g as i64, b as i64], "{c}");
            }
        }
    }
    for v in 0..=255u8 {
        assert_eq!(palette::encode(palette::linear(v)).round() as u8, v);
    }
}
