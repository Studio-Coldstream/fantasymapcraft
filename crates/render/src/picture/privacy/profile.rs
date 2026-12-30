//! What a colour profile (ICC) tells beside its colours, taken out: names of screens and scanners,
//! serial numbers, dates, makers. What tells the colours stays byte for byte where it was.
use miniz_oxide::deflate::compress_to_vec_zlib;
use miniz_oxide::inflate::decompress_to_vec_zlib_with_limit;

const HEADER: usize = 128;
const ENTRY: usize = 12;
/// The most bytes a packed profile is unpacked to: more than any table of colours takes.
const MOST: usize = 4 << 20;
/// The parts of the header that tell no colour: the program, the date, the system, the device's
/// maker and model, who made it, and the digest over them.
const TELLING: [std::ops::Range<usize>; 5] = [4..8, 24..36, 40..44, 48..56, 80..100];
/// The tags that tell colours.
const COLOURS: [&[u8; 4]; 27] = [
    b"A2B0", b"A2B1", b"A2B2", b"A2B3", b"B2A0", b"B2A1", b"B2A2", b"B2A3", b"B2D0", b"B2D1", b"B2D2", b"B2D3", b"D2B0", b"D2B1", b"D2B2", b"D2B3", b"bTRC",
    b"bXYZ", b"bkpt", b"chad", b"cicp", b"gTRC", b"gXYZ", b"kTRC", b"rTRC", b"rXYZ", b"wtpt",
];
/// The name a profile in a PNG is given in place of its own.
const NAME: &[u8] = b"icc";

/// `icc` with only its colours, as long as it was and each table where it was: every other byte is
/// zero. `false`, with `icc` as it was, when it cannot be read or has none.
pub(super) fn clean(icc: &mut [u8]) -> bool {
    let Some(out) = cleaned(icc) else { return false };
    icc.copy_from_slice(&out);
    true
}

fn cleaned(icc: &[u8]) -> Option<Vec<u8>> {
    let long = |at: usize| icc.get(at..at + 4)?.try_into().ok().map(u32::from_be_bytes).and_then(|n| usize::try_from(n).ok());
    let count = long(HEADER)?;
    let table = icc.get(HEADER + 4..(HEADER + 4).checked_add(count.checked_mul(ENTRY)?)?)?;
    if icc.get(36..40)? != b"acsp" {
        return None;
    }
    let mut out = vec![0; icc.len()];
    out.get_mut(..HEADER)?.copy_from_slice(icc.get(..HEADER)?);
    for part in TELLING {
        out.get_mut(part)?.fill(0);
    }
    let mut kept = 0u32;
    // At most one of each: a table that names one thing many times over takes no longer.
    let mut seen = [false; COLOURS.len()];
    for (i, entry) in table.as_chunks::<ENTRY>().0.iter().enumerate() {
        let Some(which) = COLOURS.iter().position(|c| entry.starts_with(*c)) else { continue };
        if std::mem::replace(seen.get_mut(which)?, true) {
            continue;
        }
        let at = HEADER + 4 + i * ENTRY;
        let from = long(at + 4)?;
        let whole = from..from.checked_add(long(at + 8)?)?;
        if from < HEADER + 4 + table.len() {
            return None;
        }
        out.get_mut(whole.clone())?.copy_from_slice(icc.get(whole)?);
        let to = HEADER + 4 + usize::try_from(kept).ok()? * ENTRY;
        out.get_mut(to..to + ENTRY)?.copy_from_slice(entry);
        kept += 1;
    }
    if kept == 0 {
        return None;
    }
    out.get_mut(HEADER..HEADER + 4)?.copy_from_slice(&kept.to_be_bytes());
    Some(out)
}

/// The data of a PNG's `iCCP` (a name, the way it is packed, of which 0 is the only one, and the
/// profile) with its profile cleaned, under a name that tells nothing; `None` when it cannot be read.
pub(super) fn packed(data: &[u8]) -> Option<Vec<u8>> {
    let end = data.iter().take(80).position(|b| *b == 0)?;
    let [0, 0, stream @ ..] = data.get(end..)? else { return None };
    let icc = decompress_to_vec_zlib_with_limit(stream, MOST).ok()?;
    Some([NAME, &[0, 0], &compress_to_vec_zlib(&cleaned(&icc)?, 6)].concat())
}
