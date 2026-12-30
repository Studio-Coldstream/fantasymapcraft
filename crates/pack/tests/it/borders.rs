//! Original test art drawn here for D364, CC0-1.0; no external source.
use fantasymapcraft_pack::{ItemId, Pack, PackError, PackLimits, read_border};

pub const BORDER: &str = r#"
id = "woven"
name = "Woven"
cut = 128
corner = { size = [512, 512], parts = [{ role = "ink", fill = [{ outer = [[0, 0], [0, 512], [128, 512], [128, 128], [512, 128], [512, 0]] }] }] }
top = { size = [1024, 128], parts = [{ role = "ink", fill = [{ outer = [[0, 0], [0, 128], [1024, 128], [1024, 0]] }] }] }
side = { size = [128, 1024], parts = [{ role = "ink", line = { points = [[64, 0], [64, 1024]] } }] }
"#;

fn pack(border: &str) -> Result<Pack, PackError> {
    let mut files: Vec<_> = crate::outside::FILES.iter().map(|(p, t)| (*p, t.as_bytes())).collect();
    files.push(("borders/woven.toml", border.as_bytes()));
    Pack::load(&files, &PackLimits::default())
}

#[test]
fn a_border_reads_with_symbol_geometry_and_only_title_paints() {
    let loaded = pack(BORDER).unwrap();
    let border = loaded.border(&ItemId::new("woven").unwrap()).unwrap();
    let again = read_border(toml::to_string(border).unwrap().as_bytes(), &PackLimits::default()).unwrap();
    assert_eq!(*border, again);
    assert!(border.points() > 0);
    assert!(pack(&BORDER.replacen("\"ink\"", "\"unknown\"", 1)).is_err());
    // An outline written from another of its points, or the other way round, is the same drawing.
    let turned = BORDER.replacen("[[0, 0], [0, 128], [1024, 128], [1024, 0]]", "[[1024, 128], [1024, 0], [0, 0], [0, 128]]", 1);
    let back = BORDER.replacen("[[0, 0], [0, 128], [1024, 128], [1024, 0]]", "[[1024, 0], [1024, 128], [0, 128], [0, 0]]", 1);
    for other in [turned, back] {
        assert_eq!(pack(&other).unwrap().border(&border.id), Some(border));
    }
    let renamed = BORDER.replace("id = \"woven\"", "id = \"another\"");
    assert!(matches!(pack(&renamed), Err(PackError::NameMismatch { .. })));
}

#[test]
fn hostile_borders_are_refused() {
    for (from, to) in [
        ("[512, 512]", "[0, 512]"),
        ("[512, 512]", "[8193, 512]"),
        ("[1024, 128]", "[255, 128]"),
        ("[128, 1024]", "[128, 255]"),
        ("cut = 128", "cut = 513"),
        ("[0, 512]", "[-1, 512]"),
        ("[[64, 0], [64, 1024]]", "[[64, 0], [64, 0]]"),
        ("role = \"ink\"", "role = \"paper\""),
        ("name = \"Woven\"", "name = \"\""),
        ("role = \"ink\", line", "role = \"ink\", fill = [{ outer = [[0, 0], [0, 9], [9, 9]] }], line"),
    ] {
        assert!(pack(&BORDER.replacen(from, to, 1)).is_err(), "{from} -> {to}");
    }
    // Which part of which piece is wrong is told, for the maker has nothing else to go by.
    let outside = pack(&BORDER.replacen("[1024, 128], [1024, 0]", "[1024, 129], [1024, 0]", 1)).unwrap_err();
    assert!(outside.to_string().contains("Part 1 of the border's piece of 1024 by 128 has a point outside"), "{outside}");
    // More points than a border may have, spread over two pieces of which each alone is allowed.
    let teeth = |n: usize| (0..n).map(|i| format!("[{}, {}]", i % 1000, i % 7)).collect::<Vec<_>>().join(", ");
    let with = |a: usize, b: usize| {
        BORDER.to_owned()
            + &format!("bottom = {{ size = [1024, 128], parts = [{{ role = \"ink\", line = {{ points = [{}] }} }}] }}\n", teeth(a))
            + &format!("middle = {{ size = [1024, 128], parts = [{{ role = \"ink\", line = {{ points = [{}] }} }}] }}\n", teeth(b))
    };
    assert!(pack(&with(2000, 2000)).is_ok());
    assert!(pack(&with(2100, 2100)).is_err() && pack(&with(4097, 2)).is_err());
    let parts = |n: usize| BORDER.replacen("parts = [", &format!("parts = [{}", "{ role = \"ink\", line = { points = [[0, 0], [9, 9]] } }, ".repeat(n)), 1);
    assert!(pack(&parts(31)).is_ok() && pack(&parts(32)).is_err());
    let limits = PackLimits { max_toml_bytes: 64, ..PackLimits::default() };
    assert!(matches!(read_border(BORDER.as_bytes(), &limits), Err(PackError::FileTooLarge { .. })));
    let limits = PackLimits { max_points: 1, ..PackLimits::default() };
    let mut files: Vec<_> = crate::outside::FILES.iter().map(|(p, t)| (*p, t.as_bytes())).collect();
    files.push(("borders/woven.toml", BORDER.as_bytes()));
    assert!(matches!(Pack::load(&files, &limits), Err(PackError::PackTooLarge { .. })));
}

#[test]
fn a_border_requires_format_three() {
    let mut files = crate::files();
    files.retain(|(p, _)| *p != "ledger.toml");
    files.push(("borders/woven.toml", BORDER.as_bytes()));
    assert!(matches!(Pack::load(&files, &PackLimits::default()), Err(PackError::NeedsFormat { feature: "borders", .. })));
}
