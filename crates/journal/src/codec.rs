//! The envelope of the journal's small files, `HEAD` and checkpoints: a magic, a body and a
//! CRC-32C of everything before it, read whole and refused unless every byte checks. The same
//! field codec, without the envelope, encodes the payloads of the books' records and the books'
//! section of a checkpoint, which the record's or the checkpoint's checksum covers.

use fantasymapcraft_base::io::{IoRefusal, Name, Source};

use crate::crc::Crc32c;

/// Builds a file: the magic, the fields in order, and the checksum.
pub(crate) struct Encoder(Vec<u8>);

impl Encoder {
    pub fn new(magic: [u8; 4]) -> Self {
        Self(magic.to_vec())
    }

    /// Fields with no magic and no checksum: a body inside something that has them.
    pub fn plain() -> Self {
        Self(Vec::new())
    }

    /// The fields written so far, with no checksum.
    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }

    /// A field of at most 255 bytes, as its length (one byte) and its bytes; the caller bounds it.
    pub fn short(&mut self, v: &[u8]) {
        self.u8(u8::try_from(v.len()).unwrap_or(u8::MAX));
        self.bytes(v);
    }

    /// A field of at most `u32::MAX` bytes, as its length (four bytes) and its bytes; the caller
    /// bounds it.
    pub fn long(&mut self, v: &[u8]) {
        self.u32(u32::try_from(v.len()).unwrap_or(u32::MAX));
        self.bytes(v);
    }

    pub fn u8(&mut self, v: u8) {
        self.0.push(v);
    }

    pub fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }

    pub fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }

    pub fn bytes(&mut self, v: &[u8]) {
        self.0.extend_from_slice(v);
    }

    /// A [`Name`], as its length (one byte: a name is at most 255 bytes) and its bytes.
    pub fn name(&mut self, name: &Name) {
        let bytes = name.as_str().as_bytes();
        self.u8(u8::try_from(bytes.len()).unwrap_or(u8::MAX));
        self.bytes(bytes);
    }

    pub fn finish(mut self) -> Vec<u8> {
        let mut crc = Crc32c::new();
        crc.update(&self.0);
        self.0.extend_from_slice(&crc.finish().to_le_bytes());
        self.0
    }
}

/// Reads the fields of a file whose magic and checksum [`Decoder::open`] checked. Every read
/// returns `None` past the end, so a short or inconsistent body is refused, never a panic.
pub(crate) struct Decoder<'a>(&'a [u8]);

impl<'a> Decoder<'a> {
    /// The body of `file`, if it starts with `magic` and ends with the checksum of the rest.
    pub fn open(file: &'a [u8], magic: [u8; 4]) -> Option<Self> {
        let (rest, crc) = file.split_last_chunk::<4>()?;
        let mut sum = Crc32c::new();
        sum.update(rest);
        if sum.finish().to_le_bytes() != *crc {
            return None;
        }
        let (head, body) = rest.split_first_chunk::<4>()?;
        (*head == magic).then_some(Self(body))
    }

    /// Reads `body`, which something else checked: a record's or a checkpoint's checksum.
    pub fn body(body: &'a [u8]) -> Self {
        Self(body)
    }

    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }

    pub fn u8(&mut self) -> Option<u8> {
        self.take().map(u8::from_le_bytes)
    }

    pub fn u32(&mut self) -> Option<u32> {
        self.take().map(u32::from_le_bytes)
    }

    pub fn u64(&mut self) -> Option<u64> {
        self.take().map(u64::from_le_bytes)
    }

    pub fn bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        if len > self.0.len() {
            return None;
        }
        let (head, rest) = self.0.split_at(len);
        self.0 = rest;
        Some(head)
    }

    /// A field written by [`Encoder::short`], if it is at most `max` bytes.
    pub fn short(&mut self, max: usize) -> Option<&'a [u8]> {
        let len = usize::from(self.u8()?);
        if len > max {
            return None;
        }
        self.bytes(len)
    }

    /// A field written by [`Encoder::long`], if it is at most `max` bytes.
    pub fn long(&mut self, max: usize) -> Option<&'a [u8]> {
        let len = usize::try_from(self.u32()?).ok().filter(|&n| n <= max)?;
        self.bytes(len)
    }

    /// Every byte not read yet.
    pub fn rest(&mut self) -> &'a [u8] {
        std::mem::take(&mut self.0)
    }

    pub fn name(&mut self) -> Option<Name> {
        let len = usize::from(self.u8()?);
        let bytes = self.bytes(len)?;
        Name::new(std::str::from_utf8(bytes).ok()?).ok()
    }

    /// Whether every byte of the body was read.
    pub fn is_done(&self) -> bool {
        self.0.is_empty()
    }
}

/// Reads until `buf` is full or `source` ends; returns the bytes read.
pub(crate) fn fill(source: &mut dyn Source, buf: &mut [u8]) -> Result<usize, IoRefusal> {
    let mut filled = 0;
    while let Some(rest) = buf.get_mut(filled..).filter(|rest| !rest.is_empty()) {
        let n = source.read(rest)?;
        if n == 0 {
            break;
        }
        filled += n.min(rest.len());
    }
    Ok(filled)
}

/// Reads `source` to its end, or `None` once it is over `limit` bytes: no more than `limit` and
/// one chunk is held, whatever the file's length.
pub(crate) fn read_bounded(source: &mut dyn Source, limit: usize) -> Result<Option<Vec<u8>>, IoRefusal> {
    let mut out = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let n = source.read(&mut chunk)?;
        let Some(read) = chunk.get(..n).filter(|r| !r.is_empty()) else {
            return Ok(Some(out));
        };
        if out.len().saturating_add(read.len()) > limit {
            return Ok(None);
        }
        out.extend_from_slice(read);
    }
}
