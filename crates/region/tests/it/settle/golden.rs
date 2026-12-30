//! E14: our own code-generated coast and the synthetic legacy sliver from the settle tests.
//! Recorded on Linux x86_64; no external assets or measured product output.

use super::*;

/// The body's golden encoding: polygon/hole/vertex counts and coordinates, little-endian.
/// Also pin ownership, base runs and entries: settling keeps vertices but changes the stack.
fn hash(p: &Painted) -> String {
    let region = p.outline.to_region();
    let mut h = Hasher::new();
    h.update(&(region.polygons().len() as u64).to_le_bytes());
    for polygon in region.polygons() {
        h.update(&(polygon.holes().len() as u64).to_le_bytes());
        for ring in polygon.rings() {
            h.update(&(ring.points().len() as u64).to_le_bytes());
            for p in ring.points() {
                h.update(&p.x.to_le_bytes()).update(&p.y.to_le_bytes());
            }
        }
    }
    h.update(&serde_json::to_vec(p).unwrap());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn the_corpus_hashes_to_the_recorded_edits_and_settles() {
    let mut scene = Scene { entries: Vec::new(), bodies: Vec::new() };
    for i in 0..30 {
        let y = (i * 7) * Q;
        let (e, b) = ribbon_entry(
            id(i as u64 + 1),
            &[(0, y), (70 * Q, y + 8 * Q), (140 * Q, y)],
            if i % 5 == 4 { Mode::Remove } else { Mode::Add },
            123 + i as u64,
            None,
        )
        .unwrap();
        scene.entries.push(e);
        scene.bodies.push(b);
    }
    let (mut painted, mut checkpoints) = scene.painted().unwrap();
    let mut found = vec![("initial coast".to_owned(), hash(&painted))];
    for edit in ["delete", "restyle", "reshape"] {
        for depth in [1, 12, 24] {
            let later = if edit == "delete" {
                Later::Delete(depth)
            } else {
                let EntryContent::Ribbon(mut r) = (*scene.entries[depth]).clone() else { panic!("not a ribbon") };
                if edit == "restyle" {
                    r.seed = Seed(r.seed.0 + 1);
                    r.overrides.size_scale = Some(1.25);
                } else {
                    for k in r.parts.iter_mut().flat_map(|p| &mut p.knots) {
                        k.x += 3 * Q;
                    }
                }
                let recipe = land();
                let b = ribbon_entry_body(&r, &recipe, Mu(0.0), None, &Limits::default(), &BodyBudget::of(&recipe.budget)).unwrap();
                Later::Reshape(depth, Entry::ribbon(r).unwrap(), b)
            };
            let (next, outline) = apply_later(&scene, &Outline::empty(), &painted.outline, &mut checkpoints, &later).unwrap();
            assert_ne!(outline, painted.outline, "{edit} at {depth} must change the outline");
            scene = next;
            painted = Painted { base: None, entries: scene.entries.clone(), outline };
            found.push((format!("{edit} at {depth}"), hash(&painted)));
        }
    }
    for keep in [5, 2] {
        let settled = settle_scene(&scene, &painted, scene.entries.len() - keep, &checkpoints).unwrap();
        assert_eq!(settled.settled, scene.entries.len() - keep);
        assert!(settled.refused.is_empty(), "{:?}", settled.refused);
        found.push((format!("settle all but {keep}"), hash(&settled.painted)));
    }
    // A legacy outline's third square is shifted 24 quanta from its entry. The requested
    // three-entry prefix must be refused, then the two-entry prefix must be settled.
    let square = |x, y, w| poly(&[(x, y), (x + w, y), (x + w, y + w), (x, y + w)]).unwrap();
    let stored = [square(0, 0, 100 * Q), square(60 * Q, 60 * Q, 80 * Q), square(80 * Q + 24, -20 * Q, 50 * Q), square(400 * Q, 0, 50 * Q)];
    let mut bodies = stored.to_vec();
    bodies[2] = square(80 * Q, -20 * Q, 50 * Q);
    let entries = bodies.iter().enumerate().map(|(i, b)| polygon_entry(id(i as u64 + 1), b.clone(), Mode::Add, i as u64).0).collect();
    let sliver = Scene { entries, bodies };
    let mut outline = Outline::empty();
    for (i, b) in stored.iter().enumerate() {
        outline = stack_apply(&outline, b, Mode::Add, id(i as u64 + 1), &Limits::default(), &RegionBudget::default()).unwrap().outline;
    }
    let p = Painted { base: None, entries: sliver.entries.clone(), outline };
    let s = settle_scene(&sliver, &p, 3, &Checkpoints::new(&Outline::empty())).unwrap();
    assert!(s.settled < 3 && s.settled > 0 && !s.refused.is_empty(), "{s:?}");
    found.push(("refused sliver prefix".into(), hash(&s.painted)));
    let recorded = [
        "007315f0af492c853370b523d273f3b226386135c7468e5ad922c911dc3d7301",
        "e617cb06e8d485bdfdc53860fb6a0c67880221f78a4239377fd36957888af495",
        "fbf4545edbc7abe276c238071b7d7d70bcd8980cda19df1b1c4a1e1c794ca734",
        "094782c45fae7e95c080296d71a75a2d6c1b0df8923d60d16a3d59c42685cffe",
        "3dc493691e021e6351c62d4a5d69c93d7063c34b71234cdcb87e4cdeb765401e",
        "94aa6016474bfc8ba2c5f420d6137d66717ea9747ec9cb9e478d0252ab0b2d9d",
        "61b75ff71623209bda34e237bd7c77650c30a937fd1b07577962fd55314adce4",
        "3601ea23830828267bab09625bb286d55e490fe6773130f077c83d4aee634870",
        "d10c0a0c0255b1211b43482ae685e2b78b73d2a031f256e61c0f2b0c1764bb39",
        "b7e538bef44decaefdae812a13fcff6f133d9a143a0f6405b39b05fc6809e7ca",
        "ce2be161c7071d61defcf32a3f3c6894fefdf1037a67c7454cd67cf7bf74615c",
        "498b807793727f2fa54d0fe9cef4da3bbd6fdebce075222370d0619a35a86e43",
        "8424ba5ba74c010766fdb02f4ce8f2234bab041a82bc1d6ac51d93c0cd0c1a32",
    ];
    let hashes: Vec<_> = found.iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(found.len(), recorded.len(), "record every corpus output: {hashes:#?}");
    assert_eq!(hashes.iter().collect::<std::collections::BTreeSet<_>>().len(), hashes.len(), "every corpus hash must be distinct: {hashes:#?}");
    for ((name, got), want) in found.iter().zip(recorded) {
        assert_eq!(
            got, want,
            "{name}; to update deliberately, run cargo test -p fantasymapcraft-region --test it the_corpus_hashes_to_the_recorded_edits_and_settles -- --nocapture and replace recorded with all hashes below. An update needs an algorithm-version or deliberate Painted schema-change reason. All hashes: {hashes:#?}"
        );
    }
}
