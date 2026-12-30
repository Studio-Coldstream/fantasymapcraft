//! Writes the app's icon (the logo, D238) to the standard output, as the packages need it; the packaging scripts run it.
//!
//! `app-icons png SIZE`: the icon `SIZE` pixels square. `app-icons svg`: the drawing itself. `app-icons ico`: a Windows icon with every
//! size Windows asks for.

use std::error::Error;
use std::io::Write;

use fantasymapcraft_ui_egui::icons::{LOGO, LOGO_SMALL, logo};

/// The plain drawing is for sizes up to this one.
const SMALL: u32 = 64;

fn drawn(size: u32) -> Result<egui::IconData, Box<dyn Error>> {
    Ok(logo(if size <= SMALL { LOGO_SMALL } else { LOGO }, size).ok_or("the logo could not be drawn")?)
}

fn png(size: u32) -> Result<Vec<u8>, Box<dyn Error>> {
    let icon = drawn(size)?;
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, icon.width, icon.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&icon.rgba)?;
    Ok(out)
}

/// A picture in an `.ico` that is not a PNG: a BMP without its file header, its colours bottom up as blue, green, red and alpha, then a
/// mask of one bit a pixel, which the alpha makes idle.
fn bmp(size: u32) -> Result<Vec<u8>, Box<dyn Error>> {
    let icon = drawn(size)?;
    let mut out = Vec::new();
    // Its height counts the mask's rows too.
    for word in [40, size, size * 2] {
        out.extend(word.to_le_bytes());
    }
    out.extend([1, 0, 32, 0]);
    out.extend([0; 24]);
    for row in icon.rgba.chunks_exact(size as usize * 4).rev() {
        out.extend(row.as_chunks::<4>().0.iter().flat_map(|&[r, g, b, a]| [b, g, r, a]));
    }
    out.resize(out.len() + (size.div_ceil(32) * 4 * size) as usize, 0);
    Ok(out)
}

fn ico() -> Result<Vec<u8>, Box<dyn Error>> {
    // Every Windows reads a PNG of 256 pixels in an icon, not all of it one of a smaller size.
    let sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256];
    let pictures = sizes.iter().map(|&s| if s == 256 { png(s) } else { bmp(s) }).collect::<Result<Vec<_>, _>>()?;
    let mut out = vec![0, 0, 1, 0];
    out.extend(u16::try_from(sizes.len())?.to_le_bytes());
    let mut at = 6 + 16 * sizes.len();
    for (&size, picture) in sizes.iter().zip(&pictures) {
        // 256 is written as 0.
        let side = u8::try_from(size).unwrap_or(0);
        out.extend([side, side, 0, 0, 1, 0, 32, 0]);
        out.extend(u32::try_from(picture.len())?.to_le_bytes());
        out.extend(u32::try_from(at)?.to_le_bytes());
        at += picture.len();
    }
    out.extend(pictures.concat());
    Ok(out)
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let bytes = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["png", size] => png(size.parse()?)?,
        ["svg"] => LOGO.to_vec(),
        ["ico"] => ico()?,
        _ => return Err("usage: app-icons png SIZE | svg | ico".into()),
    };
    Ok(std::io::stdout().write_all(&bytes)?)
}
