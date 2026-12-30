//! Lossless removal of private picture metadata. Image data is copied, never recompressed.
use std::ops::Range;

use super::PictureError;

mod profile;

/// Keep drawing data, colour information and orientation; discard comments, thumbnails,
/// location and authorship, and what a colour profile tells beside its colours ([`profile`]). Unknown ancillary metadata is discarded too. No pixels are decoded.
///
/// Not a judge of the picture: a JPEG that breaks off in its image is given back as far as it goes,
/// for [`super::decode`] to take or refuse, and what a reader passes over is no reason to refuse.
pub fn without_private_data(bytes: &[u8]) -> Result<Vec<u8>, PictureError> {
    let result = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        png(bytes)
    } else if bytes.starts_with(&[0xff, 0xd8]) {
        jpeg(bytes)
    } else {
        return Err(PictureError::Unknown);
    };
    result.ok_or(PictureError::Damaged)
}

/// Whether [`without_private_data`] would take something out of `bytes`; not for a file it cannot read.
pub fn has_private_data(bytes: &[u8]) -> bool {
    without_private_data(bytes).is_ok_and(|clean| clean != bytes)
}

/// Read only IFD0's inline orientation, following no metadata or thumbnail pointers.
fn orientation(tiff: &[u8]) -> Option<u16> {
    let little = match tiff.get(..4)? {
        b"II\x2a\0" => true,
        b"MM\0\x2a" => false,
        _ => return None,
    };
    let word = |at: usize| -> Option<u16> {
        let b = tiff.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    };
    let long = |at: usize| -> Option<u32> {
        let b = tiff.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    };
    let at = usize::try_from(long(4)?).ok()?;
    let count = usize::from(word(at)?);
    let start = at.checked_add(2)?;
    tiff.get(start..start.checked_add(count.checked_mul(12)?)?)?;
    for i in 0..count {
        let entry = start + i * 12;
        if word(entry)? == 0x112 && word(entry + 2)? == 3 && long(entry + 4)? == 1 {
            return word(entry + 8).filter(|n| (1..=8).contains(n));
        }
    }
    None
}

fn only_orientation(value: u16) -> Vec<u8> {
    let mut tiff = b"II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
    tiff.extend_from_slice(&value.to_le_bytes());
    tiff.extend_from_slice(&[0; 6]);
    tiff
}

fn png_chunk(out: &mut Vec<u8>, kind: &[u8], data: &[u8]) -> Option<()> {
    out.extend_from_slice(&u32::try_from(data.len()).ok()?.to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32fast::hash(out.get(start..)?).to_be_bytes());
    Some(())
}

fn png(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = bytes.get(..8)?.to_vec();
    let mut at = 8usize;
    let mut profiled = false;
    while at < bytes.len() {
        let len = usize::try_from(u32::from_be_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?)).ok()?;
        let kind = bytes.get(at + 4..at + 8)?;
        let end = at.checked_add(12)?.checked_add(len)?;
        let chunk = bytes.get(at..end)?;
        let data = chunk.get(8..8 + len)?;
        let crc = u32::from_be_bytes(chunk.get(8 + len..)?.try_into().ok()?);
        if crc32fast::hash(chunk.get(4..8 + len)?) != crc {
            // A reader passes over such a chunk unless the pixels need it.
            if kind[0] & 32 == 0 {
                return None;
            }
            at = end;
            continue;
        }
        if kind == b"eXIf" {
            if let Some(value) = orientation(data) {
                png_chunk(&mut out, kind, &only_orientation(value))?;
            }
        } else if kind == b"iCCP" {
            // A reader takes the first.
            if !std::mem::replace(&mut profiled, true)
                && let Some(data) = profile::packed(data)
            {
                png_chunk(&mut out, kind, &data)?;
            }
        } else if kind[0] & 32 == 0
            || matches!(kind, b"tRNS" | b"gAMA" | b"cHRM" | b"sRGB" | b"sBIT" | b"bKGD" | b"pHYs" | b"cICP" | b"mDCv" | b"cLLi" | b"acTL" | b"fcTL" | b"fdAT")
        {
            out.extend_from_slice(chunk);
        }
        if kind == b"IEND" {
            return (len == 0).then_some(out);
        }
        at = end;
    }
    None
}

fn jpeg_segment(out: &mut Vec<u8>, marker: u8, data: &[u8]) -> Option<()> {
    let len = u16::try_from(data.len().checked_add(2)?).ok()?;
    out.extend_from_slice(&[0xff, marker]);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(data);
    Some(())
}

/// What stands in a segment before its part of a colour profile: marker, length, name, part and count.
const PART_HEAD: usize = 18;

/// The colour profile that lies in `out` in `parts` (each its number and its whole segment), cleaned
/// where it lies; whether it could be read.
fn clean_parts(out: &mut [u8], parts: &[(u8, Range<usize>)]) -> bool {
    if parts.is_empty() {
        return true;
    }
    let mut parts = parts.to_vec();
    parts.sort_unstable_by_key(|(part, _)| *part);
    let bodies = || parts.iter().map(|(_, whole)| whole.start + PART_HEAD..whole.end);
    let mut icc: Vec<u8> = bodies().flat_map(|body| out.get(body).unwrap_or_default().to_vec()).collect();
    if !profile::clean(&mut icc) {
        return false;
    }
    let mut rest = icc.as_slice();
    for body in bodies() {
        let Some((now, after)) = rest.split_at_checked(body.len()) else { return false };
        let Some(there) = out.get_mut(body) else { return false };
        there.copy_from_slice(now);
        rest = after;
    }
    true
}

fn jpeg(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = vec![0xff, 0xd8];
    let mut at = 2usize;
    let mut parts = None;
    let mut seen = [false; 256];
    let mut profile_parts = Vec::new();
    let mut valid_profile = true;
    let mut scanned = false;
    loop {
        // The next marker, past fill bytes and the stray ones its reader lets pass: one before the
        // first scan, any after it. They are dropped.
        let stray = bytes.get(at..).unwrap_or_default().iter().take_while(|b| **b != 0xff).count();
        if stray > 1 && !scanned {
            return None;
        }
        at += stray;
        while matches!(bytes.get(at), Some(0 | 0xff)) {
            at += 1;
        }
        let marker = match bytes.get(at) {
            Some(marker) => *marker,
            None if scanned => 0xd9, // It breaks off: ended below as its end marker would, without one.
            None => return None,
        };
        let ended = at >= bytes.len();
        at += 1;
        if marker == 0xd9 {
            if !ended {
                out.extend_from_slice(&[0xff, marker]);
            }
            // An incomplete, repeated or unreadable profile is not drawing data. Never hand a
            // decoder unbounded repeated ICC parts to collect or sort (at most 255 unique parts).
            if valid_profile && parts.is_none_or(|count| profile_parts.len() == usize::from(count)) && clean_parts(&mut out, &profile_parts) {
                return Some(out); // Nothing after the image is retained.
            }
            let mut clean = Vec::with_capacity(out.len());
            let mut from = 0;
            for (_, whole) in profile_parts {
                clean.extend_from_slice(out.get(from..whole.start)?);
                from = whole.end;
            }
            clean.extend_from_slice(out.get(from..)?);
            return Some(clean);
        }
        if marker == 0x01 || (0xd0..=0xd7).contains(&marker) {
            continue; // Without a length, and nothing outside a scan.
        }
        let len = usize::from(u16::from_be_bytes(bytes.get(at..at.checked_add(2)?)?.try_into().ok()?));
        let end = at.checked_add(len)?;
        let data = bytes.get(at.checked_add(2)?..end)?;
        match marker {
            0xe0 if data.starts_with(b"JFIF\0") && data.len() >= 14 => {
                // Keep density and colour interpretation, no thumbnail.
                jpeg_segment(&mut out, marker, &[data.get(..12)?, &[0, 0]].concat())?;
            }
            // A film's frame, whose reader then knows the tables it leaves out.
            0xe0 if data.starts_with(b"AVI1\0") => jpeg_segment(&mut out, marker, b"AVI1\0")?,
            0xe1 if data.starts_with(b"Exif\0\0") => {
                if let Some(value) = orientation(data.get(6..)?) {
                    let exif = [b"Exif\0\0".as_slice(), &only_orientation(value)].concat();
                    jpeg_segment(&mut out, marker, &exif)?;
                }
            }
            0xe2 if data.starts_with(b"ICC_PROFILE\0") => {
                let part = data.get(12).copied().unwrap_or(0);
                let count = data.get(13).copied().unwrap_or(0);
                valid_profile &= part > 0 && part <= count && !seen[usize::from(part)] && parts.is_none_or(|n| n == count);
                if valid_profile {
                    parts = Some(count);
                    seen[usize::from(part)] = true;
                    let from = out.len();
                    jpeg_segment(&mut out, marker, data)?;
                    profile_parts.push((part, from..out.len()));
                }
            }
            0xee if data.starts_with(b"Adobe") => jpeg_segment(&mut out, marker, data.get(..12)?)?,
            // Frames, tables and scans; no other segment has a part in the pixels.
            0xc0..=0xcf | 0xda..=0xdd => jpeg_segment(&mut out, marker, data)?,
            _ => (),
        }
        at = end;
        if marker == 0xda {
            // Copy each entropy-coded scan verbatim. FF00 is a stuffed byte; restart
            // markers belong to the scan. Metadata between progressive scans is filtered.
            scanned = true;
            let scan = at;
            while let Some(&byte) = bytes.get(at) {
                if byte != 0xff {
                    at += 1;
                    continue;
                }
                let mut next = at + 1;
                while bytes.get(next) == Some(&0xff) {
                    next += 1;
                }
                if matches!(bytes.get(next), Some(0 | 0xd0..=0xd7)) {
                    at = next + 1;
                } else {
                    break;
                }
            }
            out.extend_from_slice(bytes.get(scan..at)?);
        }
    }
}
