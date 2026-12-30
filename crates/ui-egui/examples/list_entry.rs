//! Writes what a list of packages to download says of a package (docs/pack-format.md §11), with its little picture, to the standard output.
//!
//! `list_entry [FILE] < PACKAGE`: PACKAGE is its `.fmpack` file, FILE where the list says it lies: beside the list, or a whole `https` address. Without it,
//! `files/` and the package's own name.

use std::error::Error;
use std::io::Read;

use fantasymapcraft_pack::Sha256;
use fantasymapcraft_pack::list::{Entry, MAX_PACKAGE_BYTES, MAX_PREVIEW_BYTES, PackageFile};
use fantasymapcraft_ui_egui::panels::packages::strip;

fn main() -> Result<(), Box<dyn Error>> {
    let mut bytes = Vec::new();
    std::io::stdin().take(MAX_PACKAGE_BYTES + 1).read_to_end(&mut bytes)?;
    let pack = fantasymapcraft_tools::shelf::read(&bytes, &[], &mut || true).map_err(|e| e.to_string())?;
    let is = pack.manifest();
    let file = std::env::args().nth(1).unwrap_or_else(|| format!("files/{}-{}.fmpack", is.id, is.version));
    let file = PackageFile::read(&file).ok_or_else(|| format!("{file} is no place a list can name"))?;
    let mut entry = Entry::of(&pack, file, bytes.len() as u64, Sha256::of(&bytes)).ok_or("a package of the program's own is in no list")?;
    let pack = pack.into();
    // As large as there is room for.
    entry.preview = [64, 56, 48, 40, 32].into_iter().find_map(|px| {
        let picture = strip(&pack, px)?;
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, picture.width(), picture.height());
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::High);
        let rgb: Vec<u8> = picture.rgba().as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
        encoder.write_header().and_then(|mut to| to.write_image_data(&rgb)).ok()?;
        (png.len() <= MAX_PREVIEW_BYTES).then_some(png)
    });
    if entry.preview.is_none() {
        eprintln!("without a picture: none could be made that is small enough");
    }
    print!("{}", entry.to_toml());
    Ok(())
}
