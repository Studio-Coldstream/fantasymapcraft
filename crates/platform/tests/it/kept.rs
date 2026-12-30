//! What a page hands over to be kept ([`fantasymapcraft_platform::kept`]); a map's recovery from it is tested in `engine`.

use std::sync::{Arc, RwLock};

use fantasymapcraft_base::io::Name;
use fantasymapcraft_platform::kept::{Change, PageFolders};

/// A file moved onto itself is still there, and what is written to it afterwards is kept.
#[test]
fn a_file_moved_onto_itself_goes_on() {
    let kept: Arc<RwLock<Vec<u8>>> = Arc::default();
    let to = kept.clone();
    let folders = PageFolders::new(
        Vec::new(),
        Arc::new(move |changes| {
            for change in changes {
                let mut kept = to.write().unwrap();
                match change {
                    Change::Piece { bytes, .. } => kept.extend_from_slice(bytes),
                    Change::Whole { bytes, .. } => *kept = bytes.to_vec(),
                    Change::Gone { .. } => kept.clear(),
                }
            }
        }),
    );
    let (folder, name) = (folders.folder(&Name::new("a-map").unwrap()), Name::new("a").unwrap());
    let mut file = folder.dir().create_new(&name).unwrap();
    file.write_all(b"one").unwrap();
    file.sync_all().unwrap();
    folder.dir().replace(&name, &name).unwrap();
    file.write_all(b" two").unwrap();
    file.sync_all().unwrap();
    assert_eq!(*kept.read().unwrap(), b"one two");
}
