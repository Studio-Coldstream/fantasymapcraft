//! [`PageFolders`] in the browser's own storage for the site (IndexedDB): each piece of a file is a value under
//! `[folder, file, number]`.
//!
//! One write goes at a time, with all that was handed over meanwhile in the next, so that nothing is written behind one that
//! failed. One page has the folders at a time (a Web Lock, which the browser lets go when the page closes, however it closes).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use fantasymapcraft_base::io::{IoRefusal, Name, RefusalKind};
use js_sys::{Array, Function, Object, Promise, Reflect, Uint8Array};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{DomException, IdbDatabase, IdbKeyRange, IdbObjectStore, IdbOpenDbRequest, IdbRequest, IdbTransaction, IdbTransactionMode};

use super::{Change, KeptFile, PageFolders};

/// The database, its one store, and the lock of the page that has them.
const DATABASE: &str = "fantasymapcraft-recovery";
const STORE: &str = "pieces";
const VERSION: u32 = 1;

/// How often the lock is asked for, and the wait between: a page loaded again may start before the browser let go of the last.
const ASKED: u32 = 10;
const WAIT_MS: i32 = 100;

enum Write {
    Piece(JsValue, Uint8Array),
    /// Every piece of the file goes.
    Gone(IdbKeyRange),
}

struct Site {
    database: IdbDatabase,
    folders: PageFolders,
    waiting: Vec<Write>,
    /// The write that is under way.
    writing: Option<IdbTransaction>,
    written: Closure<dyn FnMut()>,
    failed: Closure<dyn FnMut()>,
    /// For as long as the page is open.
    _alone: Alone,
}

/// The page's hold on the folders: a promise the browser waits for.
struct Alone {
    until: Promise,
    end: Function,
}

impl Drop for Alone {
    /// Lets another page have them.
    fn drop(&mut self) {
        // The promise's own function: it does not throw.
        let _ = self.end.call0(&JsValue::UNDEFINED);
    }
}

thread_local! {
    static SITE: RefCell<Option<Site>> = const { RefCell::new(None) };
}

fn words(e: &JsValue) -> String {
    if let Some(e) = e.dyn_ref::<DomException>() {
        return format!("{}: {}", e.name(), e.message());
    }
    e.dyn_ref::<js_sys::Error>().map_or_else(|| format!("{e:?}"), |e| String::from(e.message()))
}

fn refusal(e: &JsValue) -> IoRefusal {
    let full = e.dyn_ref::<DomException>().is_some_and(|e| e.name() == "QuotaExceededError");
    IoRefusal::new(if full { RefusalKind::StorageFull } else { RefusalKind::Io }, format!("the browser's storage: {}", words(e)))
}

fn none(what: &str) -> IoRefusal {
    IoRefusal::new(RefusalKind::Io, format!("the browser gives this page no {what}"))
}

/// The folders kept for the site, for this page alone. Refused with [`RefusalKind::Locked`] while another page has them, and
/// when the browser gives no storage. Once in a page.
pub async fn open() -> Result<PageFolders, IoRefusal> {
    // Let go again if the storage cannot be opened.
    let alone = have_alone().await?;
    let database = database().await?;
    let folders = PageFolders::new(load(&database).await?, Arc::new(keep));
    let closed = folders.clone();
    let gone = Closure::once_into_js(move || closed.stop(IoRefusal::new(RefusalKind::Io, "the browser's storage was cleared")));
    database.set_onclose(Some(gone.unchecked_ref()));
    let site = Site {
        database,
        folders: folders.clone(),
        waiting: Vec::new(),
        writing: None,
        written: Closure::new(|| {
            with_site(|site| {
                site.writing = None;
                site.write();
            })
        }),
        failed: Closure::new(|| {
            with_site(|site| {
                let why = site.writing.take().and_then(|t| t.error()).map_or(JsValue::NULL, JsValue::from);
                site.stop(&why);
            })
        }),
        _alone: alone,
    };
    SITE.set(Some(site));
    Ok(folders)
}

fn with_site(act: impl FnOnce(&mut Site)) {
    SITE.with_borrow_mut(|site| site.as_mut().map(act));
}

async fn have_alone() -> Result<Alone, IoRefusal> {
    let window = web_sys::window().ok_or_else(|| none("window"))?;
    let locks = Reflect::get(&window.navigator(), &"locks".into()).map_err(|e| refusal(&e))?;
    // Only over https, as the app's WebGPU.
    let request: Function = Reflect::get(&locks, &"request".into()).ok().and_then(|f| f.dyn_into().ok()).ok_or_else(|| none("locks"))?;
    let options = Object::new();
    Reflect::set(&options, &"ifAvailable".into(), &JsValue::TRUE).map_err(|e| refusal(&e))?;
    for _ in 0..ASKED {
        let mut end = None;
        let until = Promise::new(&mut |done, _| end = Some(done));
        let alone = Alone { until, end: end.ok_or_else(|| none("promises"))? };
        let mut asked = Ok(JsValue::UNDEFINED);
        let answer = Promise::new(&mut |answer, _| {
            let hold = alone.until.clone();
            let got = Closure::once_into_js(move |lock: JsValue| -> JsValue {
                // The answer is the executor's own function: it does not throw.
                let _ = answer.call1(&JsValue::UNDEFINED, &JsValue::from_bool(!lock.is_null()));
                if lock.is_null() { JsValue::UNDEFINED } else { hold.into() }
            });
            asked = request.call3(&locks, &DATABASE.into(), &options, &got);
        });
        // The request itself ends first only when it is refused: while the lock is held it does not end.
        let first = Promise::race(&Array::of2(&answer, &asked.map_err(|e| refusal(&e))?));
        if JsFuture::from(first).await.map_err(|e| refusal(&e))?.is_truthy() {
            return Ok(alone);
        }
        let pause = Promise::new(&mut |done, _| {
            let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&done, WAIT_MS);
        });
        let _ = JsFuture::from(pause).await;
    }
    Err(IoRefusal::new(RefusalKind::Locked, "another page of this browser has them"))
}

/// The request's answer, listened for from now on: before anything else is waited for.
fn answered(request: &IdbRequest) -> impl Future<Output = Result<JsValue, IoRefusal>> + use<> {
    let done = Promise::new(&mut |done, failed| {
        request.set_onsuccess(Some(&done));
        request.set_onerror(Some(&failed));
    });
    let request = request.clone();
    async move {
        match JsFuture::from(done).await {
            Ok(_) => request.result().map_err(|e| refusal(&e)),
            Err(_) => Err(refusal(&request.error().ok().flatten().map_or(JsValue::NULL, JsValue::from))),
        }
    }
}

async fn database() -> Result<IdbDatabase, IoRefusal> {
    let storage = web_sys::window().and_then(|w| w.indexed_db().ok().flatten()).ok_or_else(|| none("storage"))?;
    let request: IdbOpenDbRequest = storage.open_with_u32(DATABASE, VERSION).map_err(|e| refusal(&e))?;
    let asked = request.clone();
    let make = Closure::once_into_js(move || {
        if let Some(database) = asked.result().ok().and_then(|d| d.dyn_into::<IdbDatabase>().ok()) {
            // Without its store the database answers no request: the next one is refused.
            let _ = database.create_object_store(STORE);
        }
    });
    request.set_onupgradeneeded(Some(make.unchecked_ref()));
    answered(&request).await?.dyn_into().map_err(|e| refusal(&e))
}

async fn load(database: &IdbDatabase) -> Result<Vec<KeptFile>, IoRefusal> {
    let store = database.transaction_with_str(STORE).and_then(|t| t.object_store(STORE)).map_err(|e| refusal(&e))?;
    let (keys, values) = (answered(&store.get_all_keys().map_err(|e| refusal(&e))?), answered(&store.get_all().map_err(|e| refusal(&e))?));
    let (keys, values): (Array, Array) = (keys.await?.unchecked_into(), values.await?.unchecked_into());
    let mut files: BTreeMap<(Name, Name), BTreeMap<u32, Vec<u8>>> = BTreeMap::new();
    for (key, value) in keys.iter().zip(values.iter()) {
        let key: Array = key.unchecked_into();
        let name = |at: u32| key.get(at).as_string().and_then(|n| Name::new(&n).ok());
        // What this app did not write is left alone.
        if let (Some(folder), Some(file), Some(number), Some(bytes)) = (name(0), name(1), key.get(2).as_f64(), value.dyn_ref::<Uint8Array>()) {
            files.entry((folder, file)).or_default().insert(number as u32, bytes.to_vec());
        }
    }
    Ok(files.into_iter().map(|((folder, file), pieces)| KeptFile { folder, file, pieces }).collect())
}

fn key(folder: &Name, file: &Name, last: &JsValue) -> JsValue {
    Array::of3(&folder.as_str().into(), &file.as_str().into(), last).into()
}

/// All of a file's numbers: an array comes behind every number.
fn pieces(folder: &Name, file: &Name) -> Result<IdbKeyRange, JsValue> {
    IdbKeyRange::bound(&key(folder, file, &0.into()), &key(folder, file, &Array::new()))
}

fn keep(changes: &[Change<'_>]) {
    with_site(|site| {
        for change in changes {
            let (gone, piece) = match *change {
                Change::Piece { folder, file, number, bytes } => (None, Some((folder, file, number, bytes))),
                Change::Whole { folder, file, bytes } => (Some((folder, file)), Some((folder, file, 0, bytes))),
                Change::Gone { folder, file } => (Some((folder, file)), None),
            };
            if let Some((folder, file)) = gone {
                match pieces(folder, file) {
                    Ok(range) => site.waiting.push(Write::Gone(range)),
                    Err(why) => return site.stop(&why),
                }
            }
            if let Some((folder, file, number, bytes)) = piece {
                site.waiting.push(Write::Piece(key(folder, file, &number.into()), Uint8Array::from(bytes)));
            }
        }
        site.write();
    });
}

impl Site {
    /// Starts writing what waits, unless a write is under way: its end starts this one.
    fn write(&mut self) {
        if self.writing.is_some() || self.waiting.is_empty() {
            return;
        }
        match self.begin() {
            Ok(transaction) => self.writing = Some(transaction),
            Err(why) => self.stop(&why),
        }
    }

    fn begin(&mut self) -> Result<IdbTransaction, JsValue> {
        let transaction = self.database.transaction_with_str_and_mode(STORE, IdbTransactionMode::Readwrite)?;
        let store: IdbObjectStore = transaction.object_store(STORE)?;
        for write in self.waiting.drain(..) {
            let asked = match write {
                Write::Piece(key, bytes) => store.put_with_key(&bytes, &key),
                Write::Gone(range) => store.delete(&range),
            };
            if let Err(why) = asked {
                // Part of it must not be kept.
                let _ = transaction.abort();
                return Err(why);
            }
        }
        transaction.set_oncomplete(Some(self.written.as_ref().unchecked_ref()));
        transaction.set_onabort(Some(self.failed.as_ref().unchecked_ref()));
        // So the browser ends it without the page, which may be busy or closing; one that cannot ends it when the page is idle.
        if let Ok(commit) = Reflect::get(&transaction, &"commit".into()).and_then(JsCast::dyn_into::<Function>) {
            let _ = commit.call0(&transaction);
        }
        Ok(transaction)
    }

    /// Nothing more is kept.
    fn stop(&mut self, why: &JsValue) {
        self.waiting.clear();
        self.folders.stop(refusal(why));
    }
}
