//! Metadata from storytold/craft-fonts 26a7923 manifests; unmodified OFL face identities.
//! Hosts supply the face bytes.
use fantasymapcraft_pack::{FontRef, ItemId};

pub(crate) fn references() -> Result<Vec<FontRef>, fantasymapcraft_derive::DeriveError> {
    Ok(vec![
        FontRef {
            family: "Source Serif 4 Regular".to_owned(),
            version: ItemId::new("sha256.e5a4ee6a3d87bb9024796be390c6771e")?,
            sha256: [
                229, 164, 238, 106, 61, 135, 187, 144, 36, 121, 107, 227, 144, 198, 119, 30, 42, 14, 177, 136, 61, 174, 37, 239, 250, 245, 124, 160, 22, 104,
                226, 75,
            ],
        },
        FontRef {
            family: "Noto Sans Hebrew Regular".to_owned(),
            version: ItemId::new("sha256.671951828bd5c95db818e5bb12dcea2d")?,
            sha256: [
                103, 25, 81, 130, 139, 213, 201, 93, 184, 24, 229, 187, 18, 220, 234, 45, 12, 13, 218, 0, 49, 24, 136, 82, 43, 224, 97, 238, 104, 53, 18, 94,
            ],
        },
        FontRef {
            family: "Noto Sans Arabic Regular".to_owned(),
            version: ItemId::new("sha256.63111b5b2e074dd48cc67692e0a2726d")?,
            sha256: [
                99, 17, 27, 91, 46, 7, 77, 212, 140, 198, 118, 146, 224, 162, 114, 109, 134, 238, 148, 193, 195, 127, 232, 89, 130, 87, 183, 180, 232, 126,
                134, 158,
            ],
        },
        FontRef {
            family: "Noto Sans Devanagari Regular".to_owned(),
            version: ItemId::new("sha256.573e525d9f4923d34645fe752475419f")?,
            sha256: [
                87, 62, 82, 93, 159, 73, 35, 211, 70, 69, 254, 117, 36, 117, 65, 159, 69, 248, 222, 197, 168, 228, 63, 62, 131, 197, 197, 244, 61, 31, 47, 249,
            ],
        },
    ])
}

#[cfg(test)]
mod tests {
    #[test]
    fn build_face_identities_match_the_label_styles() {
        let references = super::references().unwrap();
        let expected = fantasymapcraft_platform::LABEL_FONT_HASHES;
        assert_eq!(references.len(), expected.len());
        for (family, style, hash) in expected {
            let face = references.iter().find(|r| r.family == format!("{family} {style}")).unwrap();
            assert_eq!(fantasymapcraft_pack::Sha256(face.sha256).to_string(), *hash);
            assert_eq!(face.version.as_str(), format!("sha256.{}", &hash[..32]));
        }
    }
}
