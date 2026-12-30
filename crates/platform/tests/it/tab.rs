//! The files of a page in a browser.

use std::sync::Arc;

use fantasymapcraft_base::io::{Authority, IoRefusal, Name, PathRequest, RefusalKind};
use fantasymapcraft_platform::tab::TabFiles;

/// What the browser was given, and whether it takes more.
type Downloads = Arc<std::sync::RwLock<(Vec<(String, Vec<u8>)>, bool)>>;

fn page() -> (TabFiles, Downloads) {
    let downloads = Downloads::default();
    downloads.write().unwrap().1 = true;
    let to = Arc::clone(&downloads);
    let deliver = move |name: &Name, bytes: &[u8]| {
        let mut to = to.write().unwrap();
        if !to.1 {
            return Err(IoRefusal::new(RefusalKind::Io, "the browser said no"));
        }
        to.0.push((name.as_str().to_owned(), bytes.to_vec()));
        Ok(())
    };
    (TabFiles::new(".fmap", Arc::new(deliver)), downloads)
}

fn at(name: &str) -> PathRequest {
    PathRequest::new(name).unwrap()
}

fn read(files: &TabFiles, name: &str) -> Result<Vec<u8>, IoRefusal> {
    let mut out = Vec::new();
    files.open_read(&at(name))?.read_to_end(&mut out)?;
    Ok(out)
}

#[test]
fn a_saved_file_goes_to_the_browser_whole_and_only_a_map_stays() {
    let (files, downloads) = page();
    for (name, bytes) in [("a.fmap", b"one".as_slice()), ("a.png", b"picture"), ("a.fmap", b"two")] {
        files.replace_target(&at(name)).unwrap().write_durable(bytes).unwrap();
    }
    let given = downloads.read().unwrap().0.clone();
    assert_eq!(given, [("a.fmap".to_owned(), b"one".to_vec()), ("a.png".to_owned(), b"picture".to_vec()), ("a.fmap".to_owned(), b"two".to_vec())]);
    assert_eq!(read(&files, "a.fmap").unwrap(), b"two");
    assert_eq!(read(&files, "a.png").unwrap_err().kind(), RefusalKind::NotFound);
}

#[test]
fn a_file_the_browser_does_not_take_leaves_the_one_before() {
    let (files, downloads) = page();
    let target = files.replace_target(&at("a.fmap")).unwrap();
    target.write_durable(b"one").unwrap();
    downloads.write().unwrap().1 = false;
    assert_eq!(target.write_durable(b"two").unwrap_err().detail(), "the browser said no");
    assert_eq!(read(&files, "a.fmap").unwrap(), b"one");
    assert_eq!(target.dir.list().unwrap().len(), 1, "nothing half made stays");
}

#[test]
fn maps_that_are_gone_from_the_editor_are_let_go() {
    let (files, _) = page();
    let save = |name: &str| files.replace_target(&at(name)).unwrap().write_durable(name.as_bytes()).unwrap();
    save("a.fmap");
    files.opened("b.fmap", b"b".to_vec()).unwrap();
    // The open map is saved under another name, with b still to be opened.
    save("c.fmap");
    assert!(read(&files, "a.fmap").is_err() && read(&files, "b.fmap").is_ok() && read(&files, "c.fmap").is_ok());
    files.keep_maps(&[Some("b.fmap"), None]);
    assert!(read(&files, "c.fmap").is_err() && read(&files, "b.fmap").is_ok());
}

#[test]
fn a_chosen_file_opens_by_the_name_it_is_given() {
    let (files, _) = page();
    let map = files.opened("what: a map?.fmap", b"map".to_vec()).unwrap();
    let first = files.opened("sketch.png", b"first".to_vec()).unwrap();
    assert_eq!(read(&files, &first).unwrap(), b"first");
    files.opened("other.png", b"other".to_vec()).unwrap();
    assert_eq!(files.opened("what: a map?.fmap", b"map".to_vec()).unwrap(), map, "the same file again");
    let another = files.opened("what: a map?.fmap", b"another map".to_vec()).unwrap();
    assert!(another != map && another.ends_with(".fmap"), "{another}");
    assert_eq!(read(&files, &another).unwrap(), b"another map");
    assert_eq!(read(&files, &map).unwrap(), b"map");
    assert!(read(&files, &first).is_err(), "a picture is let go for the next");
    assert!(files.opened("..", Vec::new()).is_err());
}
