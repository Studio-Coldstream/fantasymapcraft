//! What the editor keeps about maps beside their files: ids for new ones, the recent list, and how a path is written.

use fantasymapcraft_base::io::{IoRefusal, Name, OwnedDir, RefusalKind};

/// 16 bytes that differ between sessions and processes, for new maps' ids (§2.4): from the
/// standard library's randomly keyed hasher (seeded from the system's randomness once per thread
/// and stepped per use), mixed with the time and the process id. Unique, not secret.
#[cfg(not(target_arch = "wasm32"))]
pub fn session_nonce() -> [u8; 16] {
    use std::hash::{BuildHasher, Hasher};
    let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let mut out = [0u8; 16];
    for (i, half) in out.chunks_mut(8).enumerate() {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(time);
        h.write_u32(std::process::id());
        h.write_usize(i);
        half.copy_from_slice(&h.finish().to_le_bytes());
    }
    out
}

/// 16 bytes that differ between sessions, for new maps' ids: the browser's randomness, and the time where it gives none.
#[cfg(target_arch = "wasm32")]
pub fn session_nonce() -> [u8; 16] {
    let time = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let mut out = time.to_le_bytes();
    if let Some(crypto) = web_sys::window().and_then(|w| w.crypto().ok()) {
        // One that gives none leaves the time.
        let _ = crypto.get_random_values_with_u8_array(&mut out);
    }
    out
}

/// The desktop's small recent-list file. Contents belong to the editor; all file access and
/// atomic publication belong here. A failed write before rename leaves the earlier list intact.
pub struct RecentMaps(OwnedDir);

impl RecentMaps {
    pub fn new(dir: OwnedDir) -> Self {
        Self(dir)
    }

    /// Reads at most one MiB, refusing damaged or unexpectedly large storage.
    pub fn read(&self) -> Result<Vec<u8>, IoRefusal> {
        let mut source = self.0.dir().open_read(&Name::new("recent.json")?)?;
        let mut out = Vec::new();
        let mut chunk = [0; 4096];
        loop {
            let n = source.read(&mut chunk)?;
            if n == 0 {
                return Ok(out);
            }
            if out.len().saturating_add(n) > 1024 * 1024 {
                return Err(IoRefusal::new(RefusalKind::Io, "recent map list is too large"));
            }
            let bytes = chunk.get(..n).ok_or_else(|| IoRefusal::new(RefusalKind::Io, "invalid recent-list read"))?;
            out.extend_from_slice(bytes);
        }
    }

    pub fn write(&self, bytes: &[u8]) -> Result<(), IoRefusal> {
        fantasymapcraft_base::io::write_durable(self.0.dir(), &Name::new("recent.json")?, bytes).map(drop)
    }
}

/// The absolute canonical path of an existing local map, without reading its contents.
#[cfg(any(unix, windows))]
pub fn canonical_map_path(path: &str) -> Result<String, IoRefusal> {
    let path = std::path::Path::new(path);
    let resolved = std::fs::canonicalize(path).map_err(|e| crate::fs::refusal("locate map", path, &e))?;
    resolved.to_str().map(str::to_owned).ok_or_else(|| IoRefusal::new(RefusalKind::InvalidName, "map path is not Unicode"))
}

/// A page's files have names, not paths: as given.
#[cfg(not(any(unix, windows)))]
pub fn canonical_map_path(path: &str) -> Result<String, IoRefusal> {
    Ok(path.to_owned())
}

/// A local map path for display only; canonical storage keeps its original spelling.
pub fn display_map_path(path: &str) -> String {
    if let Some(unc) = path.strip_prefix(r"\\?\UNC\") { format!(r"\\{unc}") } else { path.strip_prefix(r"\\?\").unwrap_or(path).to_owned() }
}

#[cfg(test)]
mod display_tests {
    use super::display_map_path;

    #[test]
    fn verbatim_paths_display_like_their_ordinary_forms() {
        for (verbatim, ordinary) in [(r"\\?\C:\maps\a.fmap", r"C:\maps\a.fmap"), (r"\\?\UNC\server\maps\a.fmap", r"\\server\maps\a.fmap")] {
            assert_ne!(display_map_path(verbatim), verbatim);
            assert_eq!(display_map_path(verbatim), display_map_path(ordinary));
        }
    }
}
