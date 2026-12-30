//! `platform` integration tests: the native directory capability on the real file system.

#[cfg(any(unix, windows))]
mod fonts;
mod kept;
mod tab;
mod fs {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use fantasymapcraft_base::io::{
        Access, DirCap, Doubt, Entry, EntryKind, FileId, FileStamp, Found, IoRefusal, Name, RefusalKind, ReplaceTarget, Sink, Source, TEMP_SUFFIX, TempName,
        remove_looked_at, write_durable, write_durable_over,
    };
    use fantasymapcraft_platform::fs::NativeDir;

    /// A fresh, empty folder under Cargo's temporary folder for integration tests, removed on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(test: &str) -> Self {
            let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("platform-{test}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn name(s: &str) -> Name {
        Name::new(s).unwrap()
    }

    fn read(dir: &dyn DirCap, n: &Name) -> Vec<u8> {
        let mut out = Vec::new();
        dir.open_read(n).unwrap().read_to_end(&mut out).unwrap();
        out
    }

    /// On the real file system a new name is taken only while it is free and two files swap names in one step where the system
    /// has it, through the user's folder and through an automation root; a write over a file nobody looked at leaves it.
    #[test]
    fn a_file_others_may_write_is_replaced_only_as_it_was_looked_at() {
        let tmp = TempDir::new("over");
        let root = std::slice::from_ref(&tmp.0);
        let confined = fantasymapcraft_platform::authority::ConfinedAuthority::new(root, root, &[]).unwrap();
        let request = fantasymapcraft_base::io::PathRequest::new("map").unwrap();
        let native = ReplaceTarget { dir: Box::new(NativeDir::open(&tmp.0).unwrap()), name: name("map") };
        let confined = fantasymapcraft_base::io::Authority::replace_target(&confined, &request).unwrap();
        // What is to be removed is taken aside in one step, onto no other file.
        for n in ["x", "y"] {
            native.dir.create_new(&name(n)).unwrap().write_all(n.as_bytes()).unwrap();
        }
        assert_eq!(native.dir.move_new(&name("x"), &name("y")).unwrap_err().kind(), RefusalKind::AlreadyExists);
        assert_eq!((read(native.dir.as_ref(), &name("x")), read(native.dir.as_ref(), &name("y"))), (b"x".to_vec(), b"y".to_vec()));
        assert!(native.dir.move_new(&name("x"), &name("z")).unwrap());
        assert!(remove_looked_at(native.dir.as_ref(), &name("z"), fantasymapcraft_base::blake3::hash(b"x")).unwrap());
        native.dir.remove(&name("y")).unwrap();
        assert!(native.dir.list().unwrap().is_empty());
        for target in [native, confined] {
            let (dir, map) = (target.dir.as_ref(), &target.name);
            let hash = fantasymapcraft_base::blake3::hash;
            target.write_durable_over(Found::Nothing, b"one").unwrap();
            assert_eq!(target.write_durable_over(Found::Nothing, b"two").unwrap_err().kind(), RefusalKind::AlreadyExists);
            assert_eq!(read(dir, map), b"one");
            target.write_durable_over(Found::File(hash(b"one")), b"two").unwrap();
            assert_eq!(write_durable_over(dir, map, Found::File(hash(b"one")), b"three").unwrap_err().kind(), RefusalKind::Changed);
            assert_eq!(read(dir, map), b"two");
            // The steps themselves, whose fallbacks would hide them.
            for (n, bytes) in [("a", b"a"), ("b", b"b")] {
                dir.create_new(&name(n)).unwrap().write_all(bytes).unwrap();
            }
            assert_eq!(dir.publish_new(&name("a"), &name("b")).unwrap_err().kind(), RefusalKind::AlreadyExists);
            let swapped = dir.exchange(&name("a"), &name("b")).unwrap();
            assert_eq!(swapped, cfg!(any(target_os = "linux", target_os = "macos")), "the test's folder is on a file system that swaps");
            assert_eq!(read(dir, &name("a")), if swapped { b"b" } else { b"a" });
            assert!(dir.publish_new(&name("a"), &name("c")).unwrap());
            let mut names: Vec<String> = dir.list().unwrap().into_iter().map(|e| e.name.as_str().to_owned()).collect();
            names.sort();
            assert_eq!(names, ["b", "c", "map"], "nothing is left beside them");
            for n in names {
                dir.remove(&name(&n)).unwrap();
            }
        }
    }

    /// A folder of the real file system as one that swaps no files; `meddle` runs right before the step it is given the name of.
    struct Swapless<'a> {
        dir: &'a dyn DirCap,
        meddle: &'a (dyn Fn(&str) + Sync),
    }

    impl DirCap for Swapless<'_> {
        fn list(&self) -> Result<Vec<Entry>, IoRefusal> {
            self.dir.list()
        }
        fn open_read(&self, name: &Name) -> Result<Box<dyn Source>, IoRefusal> {
            self.dir.open_read(name)
        }
        fn create_new(&self, name: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
            self.dir.create_new(name)
        }
        fn create_temporary(&self, temp: &TempName) -> Result<Box<dyn Sink>, IoRefusal> {
            self.dir.create_temporary(temp)
        }
        fn admit(&self, temp: &TempName, name: &Name) -> Access {
            self.dir.admit(temp, name)
        }
        fn open_append(&self, name: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
            self.dir.open_append(name)
        }
        fn replace(&self, temp: &Name, name: &Name) -> Result<(), IoRefusal> {
            panic!("{temp} replaces whatever is {name}")
        }
        fn publish_new(&self, temp: &Name, name: &Name) -> Result<bool, IoRefusal> {
            (self.meddle)("publish");
            self.dir.publish_new(temp, name)
        }
        fn take_aside(&self, name: &Name, aside: &Name) -> Result<bool, IoRefusal> {
            (self.meddle)("aside");
            let taken = self.dir.take_aside(name, aside)?;
            assert!(taken, "the test's folder is on a file system that can");
            Ok(taken)
        }
        fn mark(&self, name: &Name) -> Result<Option<(FileId, FileStamp)>, IoRefusal> {
            let mark = self.dir.mark(name)?;
            assert!(mark.is_some());
            Ok(mark)
        }
        fn remove(&self, name: &Name) -> Result<(), IoRefusal> {
            self.dir.remove(name)
        }
        fn sync(&self) -> Result<(), IoRefusal> {
            self.dir.sync()
        }
    }

    /// Where the system swaps no files, as Windows: the file is taken aside before the new one takes its name, and goes; what another
    /// program writes into it at the last moment, or puts under its name, is kept, in the user's folder and an automation root.
    #[test]
    fn without_a_swap_what_is_written_into_a_replaced_file_is_kept() {
        let tmp = TempDir::new("swapless");
        let root = std::slice::from_ref(&tmp.0);
        let confined = fantasymapcraft_platform::authority::ConfinedAuthority::new(root, root, &[]).unwrap();
        let request = fantasymapcraft_base::io::PathRequest::new("map.fmap").unwrap();
        let confined = fantasymapcraft_base::io::Authority::replace_target(&confined, &request).unwrap();
        let native = NativeDir::open(&tmp.0).unwrap();
        let hash = fantasymapcraft_base::blake3::hash;
        let map = name("map.fmap");
        let at = |n: &str| tmp.0.join(n);
        // Another program's file, renamed onto the name as a sync program does, and its words written into the file that is there.
        let put = || {
            std::fs::write(at("incoming"), b"theirs").unwrap();
            std::fs::rename(at("incoming"), at("map.fmap")).unwrap();
        };
        let into = |n: &str| native.open_append(&name(n)).and_then(|mut f| f.write_all(b" and theirs")).unwrap();
        for dir in [&native as &dyn DirCap, confined.dir.as_ref()] {
            let write = |found: &[u8], meddle: &(dyn Fn(&str) + Sync)| write_durable_over(&Swapless { dir, meddle }, &map, Found::File(hash(found)), b"new");
            let held = || {
                let mut held: Vec<Vec<u8>> = dir.list().unwrap().iter().map(|e| read(dir, &e.name)).collect();
                held.sort();
                held
            };
            std::fs::write(at("map.fmap"), b"one").unwrap();
            write(b"one", &|_| {}).unwrap();
            assert_eq!(held(), [b"new"], "nothing is left beside it");
            assert_eq!(write(b"one", &|_| {}).unwrap_err().kind(), RefusalKind::Changed);
            // Right before it is taken aside: what was there is there again.
            assert_eq!(
                write(b"new", &|step| if step == "aside" {
                    put()
                })
                .unwrap_err()
                .kind(),
                RefusalKind::Changed
            );
            assert_eq!(held(), [b"theirs"]);
            assert_eq!(
                write(b"theirs", &|step| if step == "aside" {
                    into("map.fmap")
                })
                .unwrap_err()
                .kind(),
                RefusalKind::Changed
            );
            assert_eq!((read(dir, &map), held().len()), (b"theirs and theirs".to_vec(), 1));
            // While no file has the name: theirs has it, or, written into the one that is aside, is kept beside the new one.
            std::fs::write(at("map.fmap"), b"one").unwrap();
            let once = AtomicBool::new(false);
            let put_once = |step: &str| {
                if step == "publish" && !once.swap(true, Ordering::SeqCst) {
                    put()
                }
            };
            let refused = write(b"one", &put_once).unwrap_err();
            let Some(Doubt::Others { kept, .. }) = refused.doubt() else { panic!("{refused}") };
            assert_eq!((read(dir, &map), read(dir, kept), held().len()), (b"theirs".to_vec(), b"one".to_vec(), 2));
            dir.remove(kept).unwrap();
            let once = AtomicBool::new(false);
            let into_once = |step: &str| {
                if step == "publish" && !once.swap(true, Ordering::SeqCst) {
                    into("map (replaced).fmap")
                }
            };
            let refused = write(b"theirs", &into_once).unwrap_err();
            let Some(Doubt::NotPutBack { kept, .. }) = refused.doubt() else { panic!("{refused}") };
            assert_eq!((read(dir, &map), read(dir, kept), held().len()), (b"new".to_vec(), b"theirs and theirs".to_vec(), 2));
            for n in dir.list().unwrap() {
                dir.remove(&n.name).unwrap();
            }
        }
    }

    /// A file marked read-only is not written over: on Windows that is how a person protects one, and taking it aside would not mind it.
    #[cfg(windows)]
    #[test]
    fn a_file_marked_read_only_is_left_as_it_is() {
        let tmp = TempDir::new("read-only");
        let (dir, map, path) = (NativeDir::open(&tmp.0).unwrap(), name("map.fmap"), tmp.0.join("map.fmap"));
        std::fs::write(&path, b"one").unwrap();
        let mark = |read_only| {
            let mut rights = std::fs::metadata(&path).unwrap().permissions();
            rights.set_readonly(read_only);
            std::fs::set_permissions(&path, rights).unwrap();
        };
        mark(true);
        let refused = write_durable_over(&dir, &map, Found::File(fantasymapcraft_base::blake3::hash(b"one")), b"two").unwrap_err();
        assert_eq!((refused.kind(), std::fs::read(&path).unwrap()), (RefusalKind::Denied, b"one".to_vec()));
        mark(false);
        assert_eq!(dir.list().unwrap().len(), 1);
    }

    /// A map closed to others stays so when it is saved, and is at no moment open to them, in the user's folder and in an automation
    /// root; what others may do with a file is kept as it is, with its access control list; a new file is as open as any
    /// program's.
    #[cfg(unix)]
    #[test]
    fn a_file_written_anew_lets_in_whom_it_let_in_before() {
        use fantasymapcraft_base::io::write_durable_over_with;
        use std::os::unix::fs::PermissionsExt;
        let tmp = TempDir::new("access");
        let root = std::slice::from_ref(&tmp.0);
        let confined = fantasymapcraft_platform::authority::ConfinedAuthority::new(root, root, &[]).unwrap();
        let native = NativeDir::open(&tmp.0).unwrap();
        let hash = fantasymapcraft_base::blake3::hash;
        let mode = |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        for (which, in_root) in [false, true].into_iter().enumerate() {
            let map = name(&format!("map-{which}.fmap"));
            let path = tmp.0.join(map.as_str());
            let request = fantasymapcraft_base::io::PathRequest::new(map.as_str()).unwrap();
            let target = fantasymapcraft_base::io::Authority::replace_target(&confined, &request).unwrap();
            let dir: &dyn DirCap = if in_root { target.dir.as_ref() } else { &native };
            // Whoever may read nothing now may not read what is being written either.
            let write = |found: Found, bytes: &[u8]| {
                write_durable_over_with(dir, &map, found, |sink| {
                    sink.write_all(bytes)?;
                    let temp = std::fs::read_dir(&tmp.0).unwrap().map(|e| e.unwrap().path()).find(|p| p.to_str().unwrap().ends_with(TEMP_SUFFIX)).unwrap();
                    assert_eq!(mode(&temp) & 0o077, 0, "{temp:?} while it is written");
                    Ok::<(), IoRefusal>(())
                })
                .unwrap();
            };
            write(Found::Nothing, b"one");
            let plain = tmp.0.join("plain");
            std::fs::write(&plain, b"any program's").unwrap();
            assert_eq!(mode(&path), mode(&plain), "a new file");
            std::fs::remove_file(plain).unwrap();
            for (n, rights) in [0o600, 0o640, 0o604, 0o664].into_iter().enumerate() {
                std::fs::set_permissions(&path, PermissionsExt::from_mode(rights)).unwrap();
                write(Found::File(hash(&std::fs::read(&path).unwrap())), format!("over {n}").as_bytes());
                assert_eq!(mode(&path), rights, "over the file that was looked at");
                write_durable(dir, &map, b"plainly").unwrap();
                assert_eq!(mode(&path), rights, "over whatever is there");
            }
            #[cfg(target_os = "linux")]
            {
                use rustix::fs::{XattrFlags, getxattr, setxattr};
                const LIST: &str = "system.posix_acl_access";
                // The owner reads and writes, one other person reads, the file's group and everybody else nothing.
                let entries: [(u16, u16, u32); 5] = [(1, 6, u32::MAX), (2, 4, 54_321), (4, 0, u32::MAX), (16, 4, u32::MAX), (32, 0, u32::MAX)];
                let list: Vec<u8> = 2u32
                    .to_le_bytes()
                    .into_iter()
                    .chain(entries.into_iter().flat_map(|(tag, may, id)| [&tag.to_le_bytes()[..], &may.to_le_bytes(), &id.to_le_bytes()].concat()))
                    .collect();
                // Not every file system keeps lists.
                if setxattr(&path, LIST, &list, XattrFlags::empty()).is_ok() {
                    write_durable(dir, &map, b"with a list").unwrap();
                    let mut now = vec![0u8; 1024];
                    let n = getxattr(&path, LIST, now.as_mut_slice()).unwrap();
                    assert_eq!(&now[..n], list, "its list says who may read it; its mode alone would let in its group");
                }
            }
            assert_eq!(native.list().unwrap().len(), which + 1, "nothing is left beside it");
        }
        // What is kept of a map for recovery is for its owner too, in a folder that was open to others as well.
        std::fs::create_dir_all(tmp.0.join("data/recovery")).unwrap();
        std::fs::set_permissions(tmp.0.join("data/recovery"), PermissionsExt::from_mode(0o755)).unwrap();
        fantasymapcraft_platform::authority::AppPrivate::at(tmp.0.join("data")).unwrap();
        assert_eq!(mode(&tmp.0.join("data/recovery")), 0o700);
    }

    #[test]
    fn durable_write_shows_readers_the_old_or_the_new_content_never_a_mix() {
        let tmp = TempDir::new("durable-write");
        let dir = Arc::new(NativeDir::open(&tmp.0).unwrap());
        let target = name("HEAD");
        let old = vec![b'o'; 300_000];
        let new = vec![b'n'; 200_000];
        write_durable(dir.as_ref(), &target, &old).unwrap();
        // A user's folder may hold files with reserved names (another program's, or a crash's): the
        // writes skip those names and never touch the files.
        let planted: Vec<PathBuf> = (0..32).map(|n| tmp.0.join(format!("HEAD.{n}{TEMP_SUFFIX}"))).collect();
        for path in &planted {
            std::fs::write(path, b"not ours").unwrap();
        }

        let done = Arc::new(AtomicBool::new(false));
        let reader = {
            let (dir, target, done) = (Arc::clone(&dir), target.clone(), Arc::clone(&done));
            let (old, new) = (old.clone(), new.clone());
            std::thread::spawn(move || {
                let mut reads = 0;
                while !done.load(Ordering::Acquire) {
                    let seen = read(dir.as_ref(), &target);
                    assert!(seen == old || seen == new, "a reader saw {} bytes that are neither version", seen.len());
                    reads += 1;
                }
                reads
            })
        };
        for i in 0..40 {
            write_durable(dir.as_ref(), &target, if i % 2 == 0 { &new } else { &old }).unwrap();
        }
        done.store(true, Ordering::Release);
        assert!(reader.join().unwrap() > 0);

        assert_eq!(read(dir.as_ref(), &target), old, "the last write wins");
        let save = ReplaceTarget { dir: Box::new(NativeDir::open(&tmp.0).unwrap()), name: target };
        save.write_durable(&new).unwrap();
        assert_eq!(dir.list().unwrap().len(), 33, "successful writes leave no temporary file of their own");
        for path in &planted {
            assert_eq!(std::fs::read(path).unwrap(), b"not ours", "a file the writes did not make is untouched");
        }
    }

    #[test]
    fn files_are_created_once_appended_to_and_removed() {
        let tmp = TempDir::new("lifecycle");
        let dir = NativeDir::open(&tmp.0).unwrap();
        let seg = name("seg-1.fmj");
        let mut sink = dir.create_new(&seg).unwrap();
        sink.write_all(b"first ").unwrap();
        sink.sync_all().unwrap();
        dir.sync().unwrap();
        drop(sink);
        assert_eq!(dir.create_new(&seg).err().map(|e| e.kind()), Some(RefusalKind::AlreadyExists), "create_new never truncates");

        let mut sink = dir.open_append(&seg).unwrap();
        sink.write_all(b"second").unwrap();
        sink.sync_data().unwrap();
        assert_eq!(read(&dir, &seg), b"first second");
        assert_eq!(dir.open_append(&name("absent")).err().map(|e| e.kind()), Some(RefusalKind::NotFound), "append does not create");

        let listed = dir.list().unwrap();
        assert!(listed.iter().any(|e| e.name == seg && e.kind == EntryKind::File));
        dir.remove(&seg).unwrap();
        assert!(dir.list().unwrap().is_empty());
        // write_durable relies on removing an absent file being reported as NotFound.
        assert_eq!(dir.remove(&seg).err().map(|e| e.kind()), Some(RefusalKind::NotFound));

        let reserved = name(&format!("seg{TEMP_SUFFIX}"));
        assert_eq!(dir.create_new(&reserved).err().map(|e| e.kind()), Some(RefusalKind::Denied), "reserved names are not created");
        std::fs::write(tmp.0.join(reserved.as_str()), b"x").unwrap();
        dir.create_new(&seg).unwrap();
        assert_eq!(dir.open_append(&reserved).err().map(|e| e.kind()), Some(RefusalKind::Denied), "nor appended to");
        assert_eq!(dir.replace(&seg, &reserved).err().map(|e| e.kind()), Some(RefusalKind::Denied), "nor renamed onto");
    }
}

/// The automation roots' confinement (architecture §4.2, AGENTS.md rule 18): every escape refused
/// at open time, whatever the request or the file system holds.
#[cfg(any(unix, windows))]
mod confined {
    use std::path::PathBuf;

    use fantasymapcraft_base::io::{Authority, IoRefusal, PathRequest, RefusalKind};
    use fantasymapcraft_platform::authority::{AppPrivate, ConfinedAuthority};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(test: &str) -> Self {
            // Absolute as this system spells it (a test built on Linux and run under Wine gets a
            // Unix path from Cargo, which Windows reads as relative to the current drive).
            let path = std::path::absolute(PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("confined-{test}-{}", std::process::id()))).unwrap();
            let _ = std::fs::remove_dir_all(&path);
            for sub in ["read", "write", "outside", "write/sub"] {
                std::fs::create_dir_all(path.join(sub)).unwrap();
            }
            std::fs::write(path.join("outside/secret.txt"), b"secret").unwrap();
            std::fs::write(path.join("read/in.txt"), b"inside").unwrap();
            Self(path)
        }

        fn authority(&self) -> ConfinedAuthority {
            ConfinedAuthority::new(&[self.0.join("read")], &[self.0.join("write")], &[]).unwrap()
        }

        fn at(&self, rel: &str) -> String {
            self.0.join(rel).to_str().unwrap().to_owned()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn req(path: &str) -> PathRequest {
        PathRequest::new(path).unwrap()
    }

    fn read(a: &ConfinedAuthority, path: &str) -> Result<Vec<u8>, IoRefusal> {
        let mut out = Vec::new();
        a.open_read(&req(path))?.read_to_end(&mut out)?;
        Ok(out)
    }

    fn write(a: &ConfinedAuthority, path: &str, bytes: &[u8]) -> Result<(), IoRefusal> {
        a.replace_target(&req(path))?.write_durable(bytes).map(drop)
    }

    #[test]
    fn automation_needs_both_kinds_of_root_and_stays_out_of_app_storage() {
        let t = TempDir::new("start");
        for (read, write) in [(vec![], vec![t.0.join("write")]), (vec![t.0.join("read")], vec![])] {
            assert!(ConfinedAuthority::new(&read, &write, &[]).is_err(), "a missing root kind must refuse the start");
        }
        assert!(ConfinedAuthority::new(&[t.0.join("read")], &[t.0.join("missing")], &[]).is_err());
        let private = AppPrivate::at(t.0.join("write/data")).unwrap();
        let e = ConfinedAuthority::new(&[t.0.join("read")], &[t.0.join("write")], &[private.path()]).unwrap_err();
        assert_eq!(e.kind(), RefusalKind::Denied, "a root holding the app's private folder must be refused");
        let e = ConfinedAuthority::new(&[t.0.join("write/data/recovery")], &[t.0.join("outside")], &[private.path()]).unwrap_err();
        assert_eq!(e.kind(), RefusalKind::Denied, "a root inside the app's private folder must be refused");
    }

    /// Clearing takes only folders that are spent, that nobody has open and that were left alone a while, `most` at a time.
    #[test]
    fn clearing_spent_recovery_folders_leaves_what_is_kept_open_or_new() {
        use fantasymapcraft_base::io::{DirCap, Name};
        use std::time::Duration;
        let t = TempDir::new("spent");
        let private = AppPrivate::at(t.0.join("outside/data")).unwrap();
        let name = |s: &str| Name::new(s).unwrap();
        let lock = name("lock");
        for n in ["kept", "open", "spent-1", "spent-2", "spent-3"] {
            let folder = private.recovery(&name(n)).unwrap();
            folder.dir().create_new(&name(if n == "kept" { "HEAD" } else { "ledger" })).unwrap();
            drop(folder.dir().try_lock(&lock).unwrap());
        }
        let left = || std::fs::read_dir(t.0.join("outside/data/recovery")).unwrap().count();
        let spent = |dir: &dyn DirCap| dir.list().unwrap().iter().all(|e| e.name.as_str() != "HEAD");
        let clear = |settled, most| private.clear_spent(&lock, &spent, settled, most).unwrap();
        assert_eq!((clear(Duration::from_secs(3600), 9), left()), (0, 5), "just made: left alone");
        let open = private.recovery(&name("open")).unwrap();
        let held = open.dir().try_lock(&lock).unwrap();
        assert_eq!((clear(Duration::ZERO, 2), left()), (2, 3));
        assert_eq!((clear(Duration::ZERO, 9), left()), (1, 2));
        drop(held);
        assert_eq!((clear(Duration::ZERO, 9), private.recoverable().unwrap()), (1, vec![name("kept")]));
    }

    /// "Your maps folder" (D161): in the data folder beside the recovery folders, made on first
    /// use; a name claimed in it is the app's own (`create_new` refuses it twice) and is still
    /// there for the next start; it never shows as a recovery; and an automation cannot take it
    /// as a root.
    #[test]
    fn the_maps_folder_is_in_the_data_folder_kept_apart_from_recovery_and_out_of_automations_reach() {
        use fantasymapcraft_base::io::Name;
        let t = TempDir::new("maps");
        let private = AppPrivate::at(t.0.join("outside/data")).unwrap();
        let name = Name::new("Untitled map.fmap").unwrap();
        private.maps().unwrap().dir().create_new(&name).unwrap().write_all(b"map").unwrap();
        assert_eq!(private.maps().unwrap().dir().create_new(&name).map(drop).unwrap_err().kind(), RefusalKind::AlreadyExists, "a name is claimed once");
        let again = AppPrivate::at(t.0.join("outside/data")).unwrap().maps().unwrap();
        assert_eq!(
            again.dir().list().unwrap().iter().map(|e| e.name.as_str().to_owned()).collect::<Vec<_>>(),
            ["Untitled map.fmap"],
            "kept for the next start"
        );
        assert!(t.0.join("outside/data/maps").is_dir() && private.recoverable().unwrap().is_empty(), "beside the recovery folders, not one of them");
        let e = ConfinedAuthority::new(&[t.0.join("read")], &[t.0.join("outside/data/maps")], &[private.path()]).unwrap_err();
        assert_eq!(e.kind(), RefusalKind::Denied, "the maps folder is out of an automation's roots");
    }

    #[test]
    fn requests_inside_the_roots_work_and_relative_ones_land_in_the_first_write_root() {
        let t = TempDir::new("inside");
        let a = t.authority();
        assert_eq!(read(&a, &t.at("read/in.txt")).unwrap(), b"inside");
        write(&a, &t.at("write/sub/out.txt"), b"one").unwrap();
        write(&a, "rel.txt", b"two").unwrap();
        assert_eq!(std::fs::read(t.0.join("write/rel.txt")).unwrap(), b"two");
        assert_eq!(read(&a, "./sub/out.txt").unwrap(), b"one", "write roots are readable");
    }

    #[test]
    fn paths_outside_the_roots_and_climbing_out_are_refused() {
        let t = TempDir::new("outside");
        let a = t.authority();
        let refused = [
            t.at("outside/secret.txt"),
            t.at("write/../outside/secret.txt"),
            "../outside/secret.txt".to_owned(),
            "sub/../../outside/secret.txt".to_owned(),
            t.at("write-sibling/x.txt"),
            // Another drive, a device, a stream and a verbatim path (portable names refuse them
            // on every system).
            "D:\\elsewhere\\x.txt".to_owned(),
            "C:x.txt".to_owned(),
            "\\\\?\\C:\\x.txt".to_owned(),
            "\\\\.\\PhysicalDrive0".to_owned(),
            "\\\\server\\share\\x.txt".to_owned(),
            "out.txt:stream".to_owned(),
            "NUL".to_owned(),
            "sub/con.txt".to_owned(),
            "trailing. ".to_owned(),
        ];
        for path in &refused {
            assert!(read(&a, path).is_err(), "read {path:?} must be refused");
            assert!(write(&a, path, b"x").is_err(), "write {path:?} must be refused");
        }
        assert!(write(&a, &t.at("read/new.txt"), b"x").is_err(), "a read root is not writable");
        assert!(!t.0.join("read/new.txt").exists());
        assert_eq!(std::fs::read(t.0.join("outside/secret.txt")).unwrap(), b"secret");
        assert_eq!(std::fs::read_dir(t.0.join("outside")).unwrap().count(), 1, "nothing was written outside");
    }

    #[cfg(unix)]
    #[test]
    fn symbolic_links_out_of_a_root_are_refused_and_links_inside_are_followed() {
        use std::os::unix::fs::symlink;
        let t = TempDir::new("links");
        symlink(t.0.join("outside/secret.txt"), t.0.join("write/abs-file")).unwrap();
        symlink("../outside/secret.txt", t.0.join("write/rel-file")).unwrap();
        symlink(t.0.join("outside"), t.0.join("write/abs-dir")).unwrap();
        symlink("../outside", t.0.join("write/rel-dir")).unwrap();
        symlink("sub", t.0.join("write/inner")).unwrap();
        let a = t.authority();
        for path in ["abs-file", "rel-file", "abs-dir/secret.txt", "rel-dir/secret.txt"] {
            assert!(read(&a, path).is_err(), "read through {path:?} must be refused");
            assert!(read(&a, &t.at(&format!("write/{path}"))).is_err(), "read through {path:?} must be refused");
        }
        for path in ["abs-dir/new.txt", "rel-dir/new.txt"] {
            assert!(write(&a, path, b"x").is_err(), "write through {path:?} must be refused");
        }
        assert_eq!(std::fs::read_dir(t.0.join("outside")).unwrap().count(), 1, "nothing was written outside");
        write(&a, "inner/kept.txt", b"in").unwrap();
        assert_eq!(std::fs::read(t.0.join("write/sub/kept.txt")).unwrap(), b"in", "a link inside the root is followed");
        // A link replaced by a file is overwritten, never written through.
        write(&a, "abs-file", b"replaced").unwrap();
        assert_eq!(std::fs::read(t.0.join("outside/secret.txt")).unwrap(), b"secret");
    }

    /// A root is located from its opened handle, so a root reached through a link is checked where
    /// it really is: a link into the app's folder is refused, and a root opened before its path is
    /// swapped keeps the folder it opened.
    #[cfg(unix)]
    #[test]
    fn roots_are_checked_where_the_opened_folder_is_not_where_their_path_pointed() {
        use std::os::unix::fs::symlink;
        let t = TempDir::new("root-link");
        let private = AppPrivate::at(t.0.join("outside/data")).unwrap();
        symlink(t.0.join("outside/data/recovery"), t.0.join("sneaky")).unwrap();
        let e = ConfinedAuthority::new(&[t.0.join("read")], &[t.0.join("sneaky")], &[private.path()]).unwrap_err();
        assert_eq!(e.kind(), RefusalKind::Denied, "a link into the app's folder must be refused as a root");
        symlink(t.0.join("write"), t.0.join("alias")).unwrap();
        let a = ConfinedAuthority::new(&[t.0.join("read")], &[t.0.join("alias")], &[private.path()]).unwrap();
        // The alias is swapped for a link to the app's folder after the start: requests by either
        // spelling still land in the folder that was opened and checked.
        std::fs::remove_file(t.0.join("alias")).unwrap();
        symlink(t.0.join("outside/data/recovery"), t.0.join("alias")).unwrap();
        write(&a, &t.at("alias/late.txt"), b"x").unwrap();
        write(&a, &t.at("write/later.txt"), b"y").unwrap();
        assert!(t.0.join("write/late.txt").is_file() && t.0.join("write/later.txt").is_file());
        assert_eq!(std::fs::read_dir(t.0.join("outside/data/recovery")).unwrap().count(), 0, "nothing reached the app's folder");
    }

    /// A hard link in a root to a file of the app's folder is the same file: reading it through
    /// the root is refused by identity, and writing to its name replaces the name (rename over
    /// it) without writing through to the app's file. A hard link to a file outside the app's
    /// folder is an ordinary file of the root and reads as one: the known exception.
    #[cfg(unix)]
    #[test]
    fn a_hard_link_in_a_root_to_an_app_file_is_not_read_and_is_replaced_not_written_through() {
        let t = TempDir::new("hardlink");
        let private = AppPrivate::at(t.0.join("outside/data")).unwrap();
        std::fs::write(t.0.join("outside/data/secret.txt"), b"app secret").unwrap();
        std::fs::write(t.0.join("outside/plain.txt"), b"outside").unwrap();
        let a = ConfinedAuthority::new(&[t.0.join("read")], &[t.0.join("write")], &[private.path()]).unwrap();
        std::fs::hard_link(t.0.join("outside/data/secret.txt"), t.0.join("write/linked.txt")).unwrap();
        std::fs::hard_link(t.0.join("outside/plain.txt"), t.0.join("write/plain-link.txt")).unwrap();
        assert!(read(&a, "linked.txt").is_err(), "the app's file must not be read through its hard link");
        assert!(read(&a, &t.at("write/linked.txt")).is_err(), "by either spelling");
        assert_eq!(read(&a, "plain-link.txt").unwrap(), b"outside", "a hard link to an outside file is the same file, read as one");
        write(&a, "linked.txt", b"replaced").unwrap();
        assert_eq!(
            std::fs::read(t.0.join("outside/data/secret.txt")).unwrap(),
            b"app secret",
            "the write replaced the name, never writing through to the app's file"
        );
        assert_eq!(std::fs::read(t.0.join("write/linked.txt")).unwrap(), b"replaced");
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_swapped_for_a_link_after_the_check_cannot_redirect_the_write() {
        use std::os::unix::fs::symlink;
        let t = TempDir::new("swap");
        let a = t.authority();
        let target = a.replace_target(&req("sub/late.txt")).unwrap();
        // The folder the target was opened in moves away and a link out of the root takes its name.
        std::fs::rename(t.0.join("write/sub"), t.0.join("write/moved")).unwrap();
        symlink(t.0.join("outside"), t.0.join("write/sub")).unwrap();
        target.write_durable(b"late").unwrap();
        assert!(!t.0.join("outside/late.txt").exists(), "the write followed the swap out of the root");
        assert_eq!(std::fs::read(t.0.join("write/moved/late.txt")).unwrap(), b"late", "the write stays in the folder that was checked");
        // A new request sees the link, and refuses it.
        assert!(write(&a, "sub/again.txt", b"x").is_err());
    }
}

/// The user's authority tells files apart by identity, not by spelling (R5 V3d, #360).
#[cfg(any(unix, windows))]
mod user {
    use std::path::PathBuf;

    use fantasymapcraft_base::io::{Authority, PathRequest};
    use fantasymapcraft_platform::authority::UserAuthority;

    struct TempDir(PathBuf);

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn id(path: &std::path::Path) -> Option<fantasymapcraft_base::io::FileId> {
        UserAuthority.identify(&PathRequest::new(path.to_str()?).ok()?).ok()
    }

    /// A file's length and time are the same while nobody writes it, and not once it is longer; a missing file has none.
    #[test]
    fn a_file_looks_the_same_until_it_is_written() {
        let t = TempDir(std::path::absolute(PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("user-stat-{}", std::process::id()))).unwrap());
        let _ = std::fs::remove_dir_all(&t.0);
        std::fs::create_dir_all(&t.0).unwrap();
        let file = t.0.join("map.fmap");
        let stat = || UserAuthority.stat(&PathRequest::new(file.to_str().unwrap()).unwrap());
        assert_eq!(stat().unwrap_err().kind(), fantasymapcraft_base::io::RefusalKind::NotFound);
        std::fs::write(&file, b"map").unwrap();
        let first = stat().unwrap();
        assert_eq!((stat().unwrap(), first.len), (first, 3));
        std::fs::write(&file, b"another map").unwrap();
        assert_ne!(stat().unwrap(), first);
    }

    /// A second path to one file (a symbolic link where the system lets this user make one, and
    /// another letter case where the file system ignores case) has that file's identity; another
    /// file, even with the same bytes, has its own; a missing file has none.
    #[test]
    fn a_second_path_to_one_file_has_its_identity_and_another_file_does_not() {
        let t = TempDir(std::path::absolute(PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("user-identity-{}", std::process::id()))).unwrap());
        let _ = std::fs::remove_dir_all(&t.0);
        std::fs::create_dir_all(&t.0).unwrap();
        let (file, twin) = (t.0.join("map.fmap"), t.0.join("twin.fmap"));
        std::fs::write(&file, b"map").unwrap();
        std::fs::write(&twin, b"map").unwrap();
        let own = id(&file).expect("an existing file has an identity");
        assert_ne!(id(&twin), Some(own), "another file with the same bytes is another file");
        assert_eq!(id(&t.0.join("missing.fmap")), None, "a missing file has no identity");
        let mut second = 0;
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(&file, t.0.join("link.fmap")).is_ok();
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_file(&file, t.0.join("link.fmap")).is_ok();
        if linked {
            assert_eq!(id(&t.0.join("link.fmap")), Some(own), "a link to the file is the file");
            second += 1;
        }
        let upper = t.0.join("MAP.FMAP");
        if std::fs::metadata(&upper).is_ok() {
            assert_eq!(id(&upper), Some(own), "another letter case on a file system that ignores case is the file");
            second += 1;
        }
        assert!(second > 0 || cfg!(windows), "this system gave a second path to the file");
    }
}

#[cfg(any(unix, windows))]
mod recent {
    use std::path::PathBuf;

    use fantasymapcraft_base::io::{OwnedDir, RefusalKind};
    use fantasymapcraft_platform::authority::{AppPrivate, RecentMaps};
    use fantasymapcraft_testkit::memfs::{Fault, MemFs};

    #[test]
    fn an_interrupted_recent_list_write_keeps_the_old_list() {
        let fs = MemFs::new();
        let store = || RecentMaps::new(OwnedDir::new(Box::new(fs.dir("data"))));
        store().write(b"old list").unwrap();
        fs.inject(fs.ops(), Fault::PartialWrite { keep: 3 });
        assert!(store().write(b"new longer list").is_err());
        assert_eq!(store().read().unwrap(), b"old list", "a short write leaves live readers the old list too");
        fs.inject(fs.ops(), Fault::TornWrite { keep: 3 });
        assert!(store().write(b"new longer list").is_err());
        assert!(!fs.fired().is_empty(), "the fault actually reached the write");
        fs.reboot();
        assert_eq!(store().read().unwrap(), b"old list");
        store().write(b"complete new list").unwrap();
        fs.reboot();
        assert_eq!(store().read().unwrap(), b"complete new list");
    }

    /// Through a real data folder (`AppPrivate::at`): the list lives in `recent.json` in the
    /// data folder, beside `recovery/`; a missing file reads as `NotFound`; `write` has no
    /// size bound, but a read over the bound is refused.
    #[test]
    fn the_recent_list_of_a_real_data_folder_is_beside_recovery_and_refuses_over_limit_reads() {
        let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("recent-native-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let store = AppPrivate::at(root.clone()).unwrap();
        assert_eq!(store.recent_maps().unwrap().read().err().map(|e| e.kind()), Some(RefusalKind::NotFound), "a missing list is NotFound");
        store.recent_maps().unwrap().write(b"old list").unwrap();
        assert!(root.join("recent.json").is_file() && root.join("recovery").is_dir(), "recent.json sits in the data folder, beside recovery/");
        assert_eq!(store.recent_maps().unwrap().read().unwrap(), b"old list");
        let again = AppPrivate::at(root.clone()).unwrap();
        assert_eq!(again.recent_maps().unwrap().read().unwrap(), b"old list", "the same file is read back from the same folder");

        let big = vec![b'x'; 2 * 1024 * 1024];
        store.recent_maps().unwrap().write(&big).unwrap();
        assert!(store.recent_maps().unwrap().read().is_err(), "a read over the bound is refused, though the write was taken");
        let _ = std::fs::remove_dir_all(&root);
    }
}
