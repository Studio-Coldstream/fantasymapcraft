//! The rig's files under its output folder (`target/feelrig` by default): settings, recordings,
//! traces and PNGs. Written whole, through a temporary file renamed into place.

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use fantasymapcraft_derive::Pixels;

/// Milliseconds since 1970, for file names.
pub fn stamp() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis())
}

/// `dir/<prefix>-<ms>.<ext>`, with `-2`, `-3` … added when that name is taken.
pub fn named(dir: &Path, prefix: &str, ext: &str) -> PathBuf {
    let ms = stamp();
    let mut path = dir.join(format!("{prefix}-{ms}.{ext}"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{prefix}-{ms}-{n}.{ext}"));
        n += 1;
    }
    path
}

/// At most `max` bytes of `path`.
pub fn read_bounded(path: &Path, max: usize) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{} could not be opened: {e}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(max as u64 + 1).read_to_end(&mut bytes).map_err(|e| format!("{} could not be read: {e}", path.display()))?;
    if bytes.len() > max {
        return Err(format!("{} is larger than {max} bytes", path.display()));
    }
    Ok(bytes)
}

/// `bytes` written to `path` through a temporary file beside it.
pub fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{} could not be made: {e}", dir.display()))?;
    }
    let tmp = path.with_extension("partial");
    let done = std::fs::File::create(&tmp).and_then(|mut f| f.write_all(bytes)).and_then(|()| std::fs::rename(&tmp, path));
    done.map_err(|e| format!("{} could not be written: {e}", path.display()))
}

/// A picture (opaque) as a PNG.
pub fn write_png(path: &Path, picture: &Pixels) -> Result<(), String> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, picture.width(), picture.height());
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut w = encoder.write_header().map_err(|e| format!("the PNG could not be made: {e}"))?;
        w.write_image_data(picture.rgba()).map_err(|e| format!("the PNG could not be made: {e}"))?;
    }
    write(path, &out)
}
