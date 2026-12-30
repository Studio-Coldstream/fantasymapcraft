//! Pictures read for the editor's reference picture (R5 RI).
use fantasymapcraft_render::picture::{Most, PictureError, decode};

const MOST: Most = Most { side: 64, pixels: 2048 };

fn png(width: u32, height: u32, colour: png::ColorType, depth: png::BitDepth, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, width, height);
    e.set_color(colour);
    e.set_depth(depth);
    if colour == png::ColorType::Indexed {
        e.set_palette(vec![250, 10, 20, 0, 0, 0]);
        e.set_trns(vec![255, 0]);
    }
    e.write_header().unwrap().write_image_data(data).unwrap();
    out
}

/// A progressive JPEG of 32 × 16 pixels, red on its left half and blue on its right, under noise so
/// its refinement passes have much to say: ours, made with Pillow from seeded random numbers.
const JPEG: &[u8] = include_bytes!("data/progressive.jpg");

/// [`JPEG`] with its frame header declaring another size.
fn declaring(width: u16, height: u16) -> Vec<u8> {
    let mut file = JPEG.to_vec();
    let at = file.windows(2).position(|w| w == [0xFF, 0xC2]).unwrap();
    file[at + 5..at + 7].copy_from_slice(&height.to_be_bytes());
    file[at + 7..at + 9].copy_from_slice(&width.to_be_bytes());
    file
}

/// A sketch may be scanned in any of PNG's kinds: each gives its own colours, see-through where it
/// is. A JPEG's are close to what went in.
#[test]
fn every_kind_of_png_and_a_jpeg_give_their_colours() {
    use png::{BitDepth as D, ColorType as C};
    type Case = (C, D, &'static [u8], [[u8; 4]; 2]);
    let cases: [Case; 6] = [
        (C::Rgb, D::Eight, &[250, 10, 20, 0, 0, 0], [[250, 10, 20, 255], [0, 0, 0, 255]]),
        (C::Rgba, D::Eight, &[250, 10, 20, 90, 0, 0, 0, 0], [[250, 10, 20, 90], [0, 0, 0, 0]]),
        (C::Grayscale, D::Eight, &[250, 10], [[250, 250, 250, 255], [10, 10, 10, 255]]),
        (C::GrayscaleAlpha, D::Eight, &[250, 90, 10, 0], [[250, 250, 250, 90], [10, 10, 10, 0]]),
        (C::Rgb, D::Sixteen, &[250, 250, 10, 10, 20, 20, 0, 0, 0, 0, 0, 0], [[250, 10, 20, 255], [0, 0, 0, 255]]),
        (C::Indexed, D::One, &[0b0100_0000], [[250, 10, 20, 255], [0, 0, 0, 0]]),
    ];
    for (colour, depth, data, pixels) in cases {
        let p = decode(&png(2, 1, colour, depth, data), MOST).unwrap();
        assert_eq!(p.rgba(), pixels.concat(), "{colour:?} {depth:?}");
    }
    let p = decode(JPEG, MOST).unwrap();
    assert_eq!((p.width(), p.height()), (32, 16));
    for (i, p) in p.rgba().as_chunks::<4>().0.iter().enumerate() {
        let (more, less) = if i % 32 < 16 { (p[0], p[2]) } else { (p[2], p[0]) };
        assert!(more > less.saturating_add(90) && p[3] == 255, "{i}: {p:?}");
    }
}

/// A JPEG's metadata costs nothing, however much there is: 190,000 pieces of an Extended XMP that
/// never ends, each of which its reader would sort again with all before it. The pixels are those
/// of the file without it.
#[test]
fn a_jpeg_of_endless_metadata_is_read_like_one_without() {
    let mut piece = vec![0xFF, 0xE1, 0, 77];
    piece.extend_from_slice(b"http://ns.adobe.com/xmp/extension/\0");
    piece.extend_from_slice(&[b'A'; 32]);
    piece.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 0]);
    assert_eq!(piece.len(), 79);
    let file = [&JPEG[..2], &piece.repeat(190_000), &JPEG[2..]].concat();
    assert_eq!(decode(&file, MOST).unwrap(), decode(JPEG, MOST).unwrap());
}

/// A picture past the limit is refused by the size its file declares, with that size; damaged and
/// other files are refused, whatever is wrong with them.
#[test]
fn large_damaged_and_other_files_are_refused() {
    let grey = |w: u32, h: u32| png(w, h, png::ColorType::Grayscale, png::BitDepth::Eight, &vec![9; (w * h) as usize]);
    for file in [grey(65, 1), grey(64, 33), declaring(65, 8), declaring(64, 40)] {
        assert!(matches!(decode(&file, MOST), Err(PictureError::TooLarge { .. })));
    }
    // A PNG whose header declares far more than the file could hold.
    let mut bomb = grey(8, 8);
    bomb[16..24].copy_from_slice(&[0x7F, 0xFF, 0xFF, 0xFF, 0x7F, 0xFF, 0xFF, 0xFF]);
    assert!(decode(&bomb, MOST).is_err());
    assert_eq!(decode(b"GIF89a", MOST).unwrap_err(), PictureError::Unknown);
    for file in [grey(16, 16), JPEG.to_vec()] {
        for n in 0..file.len() {
            assert!(n >= file.len() - 16 || decode(&file[..n], MOST).is_err(), "cut at {n} of {}", file.len());
            for bit in 0..8 {
                let mut bent = file.clone();
                bent[n] ^= 1 << bit;
                if let Ok(p) = decode(&bent, MOST) {
                    assert_eq!(p.rgba().len(), p.width() as usize * p.height() as usize * 4);
                }
            }
        }
    }
}

/// A colour profile of `tags`, its header without a date, a maker or a program.
fn profile(tags: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut table = u32::try_from(tags.len()).unwrap().to_be_bytes().to_vec();
    let mut data = Vec::new();
    for (name, content) in tags {
        table.extend_from_slice(*name);
        table.extend_from_slice(&u32::try_from(132 + 12 * tags.len() + data.len()).unwrap().to_be_bytes());
        table.extend_from_slice(&u32::try_from(content.len()).unwrap().to_be_bytes());
        data.extend_from_slice(content);
    }
    let mut out = [vec![0; 128], table, data].concat();
    let len = u32::try_from(out.len()).unwrap().to_be_bytes();
    out[..4].copy_from_slice(&len);
    out[12..24].copy_from_slice(b"mntrRGB XYZ ");
    out[36..40].copy_from_slice(b"acsp");
    out
}

/// The profile of a PNG, as its reader gives it.
fn profile_of(png: &[u8]) -> Option<Vec<u8>> {
    png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap().info().icc_profile.as_ref().map(|p| p.to_vec())
}

/// A colour profile keeps its colours, each where it was, and loses what it tells of the screen it
/// was made for: names, serial numbers, dates, what lies between its tables. One that cannot be
/// read goes whole. The picture is the same.
#[test]
fn a_colour_profile_keeps_its_colours_and_nothing_else() {
    use fantasymapcraft_render::picture::without_private_data;
    let red = [b"XYZ \0\0\0\0".as_slice(), &[7; 12]].concat();
    let curve = vec![9; 300];
    let mut telling = profile(&[(b"desc", b"private screen"), (b"rXYZ", &red), (b"mmod", b"private serial"), (b"rTRC", &curve), (b"rXYZ", b"private twice")]);
    telling[24..36].copy_from_slice(b"private-date");
    telling[48..56].copy_from_slice(b"private!");
    telling.extend_from_slice(b"private rest");
    let (red_at, curve_at) = (132 + 12 * 5 + 14, 132 + 12 * 5 + 14 + red.len() + 14);
    let colours = |icc: &[u8]| {
        assert_eq!((icc.len(), &icc[128..132]), (telling.len(), [0, 0, 0, 2].as_slice()));
        for (i, (name, at, content)) in [(b"rXYZ", red_at, &red), (b"rTRC", curve_at, &curve)].into_iter().enumerate() {
            let entry = &icc[132 + 12 * i..][..12];
            assert_eq!((&entry[..4], &entry[4..8]), (name.as_slice(), u32::try_from(at).unwrap().to_be_bytes().as_slice()));
            assert_eq!(&icc[at..at + content.len()], content);
        }
        assert!(!icc.windows(7).any(|w| w == b"private"));
    };

    // In two parts, the second first.
    let part = |n: u8, icc: &[u8]| {
        let body = [b"ICC_PROFILE\0".as_slice(), &[n, 2], icc].concat();
        [&[0xff, 0xe2], u16::try_from(body.len() + 2).unwrap().to_be_bytes().as_slice(), &body].concat()
    };
    let jpeg = |icc: &[u8]| [&JPEG[..2], &part(2, &icc[150..]), &part(1, &icc[..150]), &JPEG[2..]].concat();
    let cleaned = without_private_data(&jpeg(&telling)).unwrap();
    let head = 2 + 18;
    let second = telling.len() - 150;
    colours(&[&cleaned[head + second + 18..][..150], &cleaned[head..][..second]].concat());
    assert_eq!(decode(&cleaned, MOST).unwrap(), decode(JPEG, MOST).unwrap());
    assert_eq!(without_private_data(&cleaned).unwrap(), cleaned);

    let png = |icc: &[u8]| {
        let mut out = Vec::new();
        let mut info = png::Info::with_size(1, 1);
        info.icc_profile = Some(icc.to_vec().into());
        png::Encoder::with_info(&mut out, info).unwrap().write_header().unwrap().write_image_data(&[9]).unwrap();
        out
    };
    let cleaned = without_private_data(&png(&telling)).unwrap();
    colours(&profile_of(&cleaned).unwrap());
    assert_eq!(decode(&cleaned, MOST).unwrap(), decode(&png(&telling), MOST).unwrap());
    assert_eq!(without_private_data(&cleaned).unwrap(), cleaned);

    // Its table says more than there is, or a colour lies past its end or on the table.
    let ends = |at: usize, value: u32| {
        let mut icc = telling.clone();
        icc[at..at + 4].copy_from_slice(&value.to_be_bytes());
        icc
    };
    for icc in [ends(128, u32::MAX), ends(148, u32::MAX), ends(152, u32::MAX), ends(148, 130), telling[..100].to_vec(), b"private".to_vec()] {
        assert_eq!(without_private_data(&jpeg(&[icc.as_slice(), &[0; 200]].concat())).unwrap(), JPEG);
        assert_eq!(profile_of(&without_private_data(&png(&icc)).unwrap()), None);
    }
}

/// All metadata fixtures below are made here from our own progressive JPEG and PNG pixels.
#[test]
fn removing_private_data_keeps_orientation_profiles_transparency_and_image_bytes() {
    use fantasymapcraft_render::picture::without_private_data;
    fn exif(little: bool) -> Vec<u8> {
        let mut bytes = if little {
            b"II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0".to_vec()
        } else {
            b"MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0".to_vec()
        };
        bytes.extend_from_slice(b"private-location-author-thumbnail-comment");
        bytes
    }
    let segment = |marker, data: &[u8]| [vec![0xff, marker], u16::try_from(data.len() + 2).unwrap().to_be_bytes().to_vec(), data.to_vec()].concat();
    let icc = segment(0xe2, &[b"ICC_PROFILE\0\x01\x01".as_slice(), &profile(&[(b"rXYZ", b"red")])].concat());
    let canonical = [&b"Exif\0\0"[..], &exif(true)[..26]].concat();
    for little in [true, false] {
        let metadata = [b"Exif\0\0".as_slice(), &exif(little)].concat();
        let comment = segment(0xfe, b"private-location-author-thumbnail-comment");
        let jfif = [b"JFIF\0\x01\x01\0\0\x01\0\x01\x01\x01".as_slice(), &[1, 2, 3]].concat();
        let private = [&JPEG[..2], &segment(0xe1, &metadata), &icc, &comment, &segment(0xe0, &jfif), &JPEG[2..], b"private-trailer"].concat();
        let cleaned = without_private_data(&private).unwrap();
        let bare_jfif = b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0";
        let expected = [&JPEG[..2], &segment(0xe1, &canonical), &icc, &segment(0xe0, bare_jfif), &JPEG[2..]].concat();
        assert_eq!(cleaned, expected, "the scans, colour profile and orientation survive without private data");
        assert_eq!(without_private_data(&cleaned).unwrap(), cleaned);
        assert_eq!(decode(&cleaned, MOST).unwrap(), decode(JPEG, MOST).unwrap());
        let repeated = [&JPEG[..2], &icc.repeat(10_000), &JPEG[2..]].concat();
        assert!(without_private_data(&repeated).unwrap() == JPEG, "repeated invalid profile parts are discarded");
    }
    let mut private = Vec::new();
    let mut info = png::Info::with_size(2, 1);
    info.color_type = png::ColorType::Indexed;
    info.palette = Some(vec![250, 10, 20, 0, 0, 0].into());
    info.trns = Some(vec![255, 0].into());
    info.icc_profile = Some(profile(&[(b"rXYZ", b"red")]).into());
    info.exif_metadata = Some(exif(false).into());
    let mut encoder = png::Encoder::with_info(&mut private, info).unwrap();
    encoder.add_text_chunk("Comment".into(), "private-location-author-thumbnail-comment".into()).unwrap();
    encoder.write_header().unwrap().write_image_data(&[0, 1]).unwrap();
    let cleaned = without_private_data(&private).unwrap();
    assert!(!cleaned.windows(8).any(|w| w == b"private-"));
    let chunks = |bytes: &[u8]| {
        let mut at = 8;
        let mut out = Vec::new();
        while at < bytes.len() {
            let len = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
            if ![b"eXIf", b"tEXt", b"iCCP"].iter().any(|k| *k == &bytes[at + 4..at + 8]) {
                out.push(bytes[at..at + len + 12].to_vec());
            }
            at += len + 12;
        }
        out
    };
    assert_eq!(chunks(&cleaned), chunks(&private), "encoded pixels, palette and transparency stay byte for byte");
    assert_eq!(decode(&cleaned, MOST).unwrap(), decode(&private, MOST).unwrap());
    assert!(cleaned.windows(26).any(|w| w == &exif(true)[..26]));
    assert_eq!(without_private_data(&cleaned).unwrap(), cleaned);
    for end in 0..cleaned.len() {
        assert!(without_private_data(&cleaned[..end]).is_err());
    }
}

/// A baseline JPEG of 32 × 16 pixels, a slope of colours: ours, made with Pillow.
const BASELINE: &[u8] = include_bytes!("data/baseline.jpg");

/// Files their readers take though something of no matter to the pixels is wrong with them: a
/// picture that was laid from one before its private data was taken out still shows.
#[test]
fn a_picture_with_harmless_faults_is_still_read_and_loses_its_private_data() {
    use fantasymapcraft_render::picture::without_private_data;
    let with = |at: usize, more: &[u8]| [&BASELINE[..at], more, &BASELINE[at..]].concat();
    let scan = BASELINE.windows(2).position(|w| w == [0xFF, 0xDA]).unwrap();
    // A film's frame leaves out the Huffman tables every reader of films knows.
    let mut frame = [&BASELINE[..2], b"\xFF\xE0\x00\x0EAVI1\0private"].concat();
    let mut at = 2;
    while at < scan {
        let end = at + 2 + usize::from(u16::from_be_bytes([BASELINE[at + 2], BASELINE[at + 3]]));
        if !matches!(BASELINE[at + 1], 0xC4 | 0xE0) {
            frame.extend_from_slice(&BASELINE[at..end]);
        }
        at = end;
    }
    frame.extend_from_slice(&BASELINE[scan..]);
    let clear = decode(BASELINE, MOST).unwrap();
    for (fault, file) in [
        ("no end marker", BASELINE[..BASELINE.len() - 2].to_vec()),
        ("a stray byte between segments", with(scan, &[0])),
        ("a header cut short", with(2, b"\xFF\xE0\x00\x09JFIF\0\x01\x01")),
        ("segments no reader knows", with(2, b"\xFF\xF5\x00\x09private\xFF\x33\x00\x09private")),
        ("a film's frame", frame),
    ] {
        let cleaned = without_private_data(&file).expect(fault);
        assert_eq!(decode(&cleaned, MOST).expect(fault), clear, "{fault}");
        assert!(!cleaned.windows(7).any(|w| w == b"private"), "{fault}");
    }
    let clear = png(1, 1, png::ColorType::Grayscale, png::BitDepth::Eight, &[9]);
    // A comment whose checksum is wrong, after the header.
    let file = [&clear[..33], b"\0\0\0\x09tEXta\0private\0\0\0\0", &clear[33..]].concat();
    assert!(decode(&file, MOST).is_ok(), "its reader passes over the comment");
    assert_eq!(without_private_data(&file).unwrap(), clear);
}
