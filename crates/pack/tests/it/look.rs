//! Looks paint by role: switching between two looks of one theme changes paint and nothing else,
//! and a role the colours look leaves out is painted from the symbols look (05-themes §1.5, §1.6).

use fantasymapcraft_pack::{Geometry, ItemId, Look, Pack, Paint, PaintSource, Palette, PartKind, Role, palette_for};

use crate::{PRINT_PALETTE, basic, edit, files, load, with};

fn look<'a>(pack: &'a Pack, id: &str) -> &'a Look {
    pack.look(&ItemId::new(id).unwrap()).unwrap()
}

/// Every part of every symbol of `pack`, as `look` draws it: its geometry and kind, and the paint
/// its role resolves to (with `symbols` as the fallback palette).
fn drawn<'a>(pack: &'a Pack, colours: &Look, symbols: &Look) -> Vec<(&'a Geometry, PartKind, Option<&'a Paint>)> {
    let (colours, symbols) = (pack.look_palette(colours), pack.look_palette(symbols));
    let mut out = Vec::new();
    for symbol in pack.symbols() {
        for part in symbol.parts() {
            let paint = palette_for(part.role, colours, symbols).and_then(|(p, _)| p.paint(part.role));
            out.push((&part.geometry, part.kind, paint));
        }
    }
    out
}

#[test]
fn two_looks_of_one_theme_differ_only_in_paint() {
    let pack = basic();
    let (colour, print) = (look(&pack, "parchment"), look(&pack, "parchment-print"));
    assert_ne!(colour.palette, print.palette);
    // Mode and paper are the same, and each style's brush and water line are the same. A look's
    // coast table and theme field are its own (the two fixtures differ in both) and are not
    // compared here; what switching looks changes is paint.
    assert_eq!((colour.mode, &colour.paper), (print.mode, &print.paper));
    let brushes = |l: &Look| l.styles.iter().map(|(k, s)| (k.clone(), s.brush.clone(), s.water_line)).collect::<Vec<_>>();
    assert_eq!(brushes(colour), brushes(print));

    let (a, b) = (drawn(&pack, colour, colour), drawn(&pack, print, print));
    assert!(!a.is_empty());
    // The same parts, in the same order, with the same geometry and kind: only paint differs.
    assert_eq!(a.iter().map(|&(g, k, _)| (g, k)).collect::<Vec<_>>(), b.iter().map(|&(g, k, _)| (g, k)).collect::<Vec<_>>());
    assert!(a.iter().chain(&b).all(|(_, _, paint)| paint.is_some()), "every role is painted in both looks");
    assert!(a.iter().zip(&b).any(|(x, y)| x.2 != y.2), "the switch changes paint");

    // Each look's palette prints every role it paints.
    for palette in [colour, print].map(|l| pack.look_palette(l).unwrap()) {
        assert!(palette.roles.keys().all(|&r| palette.print(r).is_some()));
    }
}

/// Colours from one look and symbols from another (05-themes §1.6): a role the colours look's
/// palette paints comes from it; one it leaves out comes from the symbols look's palette, and says
/// so; one neither paints is not guessed.
#[test]
fn a_role_the_colours_look_lacks_falls_back_to_the_symbols_look() {
    let lacking = edit(PRINT_PALETTE, "shade = \"#d6d6d6\"\n", "");
    let lacking = edit(&lacking, "shade = { grey = 214 }\n", "");
    let pack = load(&with(&files(), "palettes/parchment-print.toml", &lacking)).unwrap();
    let palette = |id: &str| pack.palette(&ItemId::new(id).unwrap()).unwrap();
    let (print, colour): (&Palette, &Palette) = (palette("parchment-print"), palette("parchment"));

    let from = |role| palette_for(role, Some(print), Some(colour)).map(|(p, source)| (p.id.as_str(), source));
    assert_eq!(from(Role::Ink), Some(("parchment-print", PaintSource::Colours)));
    assert_eq!(from(Role::Shade), Some(("parchment", PaintSource::Symbols)));
    assert_eq!(palette_for(Role::Forest, Some(print), None).map(|(p, _)| p.id.as_str()), Some("parchment-print"));
    assert!(palette_for(Role::Shade, Some(print), None).is_none());
    assert!(palette_for(Role::Realm2, Some(print), Some(colour)).is_none());

    // The hill's parts drawn with print's colours and the colour look's symbols: every part is
    // painted, the shade from the colour look.
    let drawn = drawn(&pack, look(&pack, "parchment-print"), look(&pack, "parchment"));
    assert!(drawn.iter().all(|(_, _, paint)| paint.is_some()));
}
