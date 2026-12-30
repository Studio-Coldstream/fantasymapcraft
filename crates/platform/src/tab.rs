//! The files of a page in a browser, which has no file system of the user's: what was opened is given to the page whole, and
//! what is saved or exported is handed to the browser whole ([`Deliver`]), which puts it where it puts downloads.
//!
//! [`TabFiles`] is an [`Authority`] over names, not paths. The last map saved and the last one chosen stay in the page under
//! their names, so one can be told from another; anything else goes when it has been handed over, or when the next file is
//! opened. Nothing here outlives the page. It is the same on every target, so its tests run on this one.

use std::collections::BTreeMap;
use std::sync::{Arc, PoisonError, RwLock, RwLockWriteGuard};

use fantasymapcraft_base::io::{
    Access, Authority, AuthorityKind, DirCap, Entry, EntryKind, FileId, IoRefusal, Name, PathRequest, RefusalKind, ReplaceTarget, Sink, Source, TempName,
};

/// Hands a finished file to the browser. `Ok` when it took the file: where it lands, and whether the person keeps it, is
/// the browser's affair.
pub type Deliver = Arc<dyn Fn(&Name, &[u8]) -> Result<(), IoRefusal> + Send + Sync>;

type Bytes = Arc<RwLock<Vec<u8>>>;

#[derive(Default)]
struct Held {
    files: BTreeMap<Name, (u128, Bytes)>,
    made: u128,
    /// The last map the person chose: it may wait to be opened while the open one is saved.
    chosen: Option<Name>,
}

impl Held {
    fn add(&mut self, name: Name, bytes: Bytes) {
        self.made += 1;
        self.files.insert(name, (self.made, bytes));
    }
}

/// The page's files (see the [module](self) docs).
#[derive(Clone)]
pub struct TabFiles {
    held: Arc<RwLock<Held>>,
    deliver: Deliver,
    /// The ending of a map's name.
    map: &'static str,
}

impl TabFiles {
    /// No files yet. Those whose names end in `map`, such as ".fmap", stay once saved.
    pub fn new(map: &'static str, deliver: Deliver) -> TabFiles {
        TabFiles { held: Arc::default(), deliver, map }
    }

    /// Takes in a file the person chose: the name to open it by. Characters no file name can have here become dashes. Another
    /// file with the name of one that is here gets a number, as a browser's downloads do: the one here may be the open map.
    pub fn opened(&self, name: &str, bytes: Vec<u8>) -> Result<String, IoRefusal> {
        let plain: String = name.chars().map(|c| if c.is_control() || r#"/\:<>"|?*"#.contains(c) { '-' } else { c }).collect();
        let plain = plain.trim_end_matches(['.', ' ']);
        let mut name = Name::new(plain)?;
        name.ensure_unreserved()?;
        let mut held = self.lock();
        held.files.retain(|n, _| self.stays(n));
        let mut number = 1;
        while let Some((_, here)) = held.files.get(&name) {
            if *here.read().unwrap_or_else(PoisonError::into_inner) == bytes {
                held.chosen = Some(name.clone());
                return Ok(name.as_str().to_owned());
            }
            number += 1;
            let (stem, ending) = plain.rfind('.').map_or((plain, ""), |dot| plain.split_at(dot));
            name = Name::new(&format!("{stem} ({number}){ending}"))?;
        }
        held.chosen = Some(name.clone());
        held.add(name.clone(), Arc::new(RwLock::new(bytes)));
        Ok(name.as_str().to_owned())
    }

    /// Lets go of every map but those called `names`.
    pub fn keep_maps(&self, names: &[Option<&str>]) {
        self.lock().files.retain(|n, _| !self.stays(n) || names.contains(&Some(n.as_str())));
    }

    fn stays(&self, name: &Name) -> bool {
        name.as_str().to_ascii_lowercase().ends_with(self.map)
    }

    fn lock(&self) -> RwLockWriteGuard<'_, Held> {
        self.held.write().unwrap_or_else(PoisonError::into_inner)
    }

    fn get(&self, name: &Name) -> Result<(u128, Bytes), IoRefusal> {
        self.lock().files.get(name).cloned().ok_or_else(|| IoRefusal::new(RefusalKind::NotFound, format!("{name}: no such file in this page")))
    }

    fn create(&self, name: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
        let mut held = self.lock();
        if held.files.contains_key(name) {
            return Err(IoRefusal::new(RefusalKind::AlreadyExists, format!("create {name}: it exists")));
        }
        let bytes = Bytes::default();
        held.add(name.clone(), Arc::clone(&bytes));
        Ok(Box::new(Writer(bytes)))
    }
}

impl Authority for TabFiles {
    fn describe(&self) -> AuthorityKind {
        AuthorityKind::User
    }

    fn open_read(&self, req: &PathRequest) -> Result<Box<dyn Source>, IoRefusal> {
        DirCap::open_read(self, &Name::new(req.as_str())?)
    }

    fn replace_target(&self, req: &PathRequest) -> Result<ReplaceTarget, IoRefusal> {
        Ok(ReplaceTarget { dir: Box::new(self.clone()), name: Name::new(req.as_str())? })
    }

    fn identify(&self, req: &PathRequest) -> Result<FileId, IoRefusal> {
        self.get(&Name::new(req.as_str())?).map(|(number, _)| FileId::new(0, number))
    }
}

impl DirCap for TabFiles {
    fn list(&self) -> Result<Vec<Entry>, IoRefusal> {
        Ok(self.lock().files.keys().map(|name| Entry { name: name.clone(), kind: EntryKind::File }).collect())
    }

    fn open_read(&self, name: &Name) -> Result<Box<dyn Source>, IoRefusal> {
        Ok(Box::new(Reader { bytes: self.get(name)?.1, at: 0 }))
    }

    fn create_new(&self, name: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
        name.ensure_unreserved()?;
        self.create(name)
    }

    fn create_temporary(&self, temp: &TempName) -> Result<Box<dyn Sink>, IoRefusal> {
        self.create(temp.as_name())
    }

    fn admit(&self, _: &TempName, _: &Name) -> Access {
        Access::AsBefore
    }

    fn open_append(&self, name: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
        name.ensure_unreserved()?;
        Ok(Box::new(Writer(self.get(name)?.1)))
    }

    /// Hands the file over first: one the browser does not take replaces nothing.
    fn replace(&self, temp: &Name, name: &Name) -> Result<(), IoRefusal> {
        name.ensure_unreserved()?;
        let (number, bytes) = self.get(temp)?;
        (self.deliver)(name, &bytes.read().unwrap_or_else(PoisonError::into_inner))?;
        let mut held = self.lock();
        held.files.remove(temp);
        held.files.remove(name);
        if self.stays(name) {
            // The one saved is the open map, in the place of the one that was.
            let chosen = held.chosen.clone();
            held.files.retain(|n, _| !self.stays(n) || Some(n) == chosen.as_ref());
            held.files.insert(name.clone(), (number, bytes));
        }
        Ok(())
    }

    /// The page's files are its own: nobody else puts one there between the look and the rename.
    fn publish_new(&self, temp: &Name, name: &Name) -> Result<bool, IoRefusal> {
        name.ensure_unreserved()?;
        if self.lock().files.contains_key(name) {
            return Err(IoRefusal::new(RefusalKind::AlreadyExists, format!("rename {temp} to {name}: it exists")));
        }
        self.replace(temp, name).map(|()| true)
    }

    fn remove(&self, name: &Name) -> Result<(), IoRefusal> {
        self.get(name)?;
        self.lock().files.remove(name);
        Ok(())
    }

    /// What the browser took is its own to keep; nothing here is promised beyond the page (see the [module](self) docs).
    fn sync(&self) -> Result<(), IoRefusal> {
        Ok(())
    }
}

struct Writer(Bytes);

impl Sink for Writer {
    fn write_all(&mut self, bytes: &[u8]) -> Result<(), IoRefusal> {
        let mut held = self.0.write().unwrap_or_else(PoisonError::into_inner);
        held.try_reserve(bytes.len()).map_err(|_| IoRefusal::new(RefusalKind::StorageFull, "the page has no memory left for this file"))?;
        held.extend_from_slice(bytes);
        Ok(())
    }

    fn sync_data(&mut self) -> Result<(), IoRefusal> {
        Ok(())
    }

    fn sync_all(&mut self) -> Result<(), IoRefusal> {
        Ok(())
    }
}

struct Reader {
    bytes: Bytes,
    at: usize,
}

impl Source for Reader {
    fn file_len(&self) -> Result<u64, IoRefusal> {
        Ok(self.bytes.read().unwrap_or_else(PoisonError::into_inner).len() as u64)
    }

    fn read(&mut self, buf: &mut [u8]) -> Result<usize, IoRefusal> {
        let bytes = self.bytes.read().unwrap_or_else(PoisonError::into_inner);
        let rest = bytes.get(self.at..).unwrap_or_default();
        let n = rest.len().min(buf.len());
        if let (Some(to), Some(from)) = (buf.get_mut(..n), rest.get(..n)) {
            to.copy_from_slice(from);
        }
        self.at += n;
        Ok(n)
    }
}
