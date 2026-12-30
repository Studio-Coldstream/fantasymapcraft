//! The browser's side of files: one is chosen in its picker and read whole, one that was made is given to it as a download.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use fantasymapcraft_base::io::{IoRefusal, Name, RefusalKind};
use fantasymapcraft_platform::tab::TabFiles;
use fantasymapcraft_ui_egui::app::{Choice, Dialogs, ExportFormat};
use fantasymapcraft_ui_egui::i18n::trf;
use js_sys::{Array, Uint8Array};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Blob, BlobPropertyBag, Document, HtmlAnchorElement, HtmlInputElement, Url};

/// What a chosen file is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum For {
    Map,
    Picture,
}

/// The files chosen since the editor last looked: each by the name it has in the page, or why it has none.
pub type Chosen = Rc<RefCell<Vec<(For, Result<String, String>)>>>;

/// Opens the browser's picker; saves and exports under the suggested name, as a page cannot ask where a download goes.
pub struct PageDialogs {
    pub files: TabFiles,
    pub chosen: Chosen,
    pub ctx: egui::Context,
    /// What the last picker does with a file: kept until the next one, as a picker closed without a file never says so.
    pub reading: Option<Closure<dyn FnMut()>>,
}

fn words(e: &JsValue) -> String {
    e.dyn_ref::<js_sys::Error>().map_or_else(|| format!("{e:?}"), |e| String::from(e.message()))
}

fn document() -> Result<Document, String> {
    web_sys::window().and_then(|w| w.document()).ok_or_else(|| "the page has no document".to_owned())
}

impl PageDialogs {
    fn pick(&mut self, what: For, endings: &str) -> Choice {
        match self.ask(what, endings) {
            Ok(()) => Choice::Later,
            Err(why) => Choice::Failed(why),
        }
    }

    fn ask(&mut self, what: For, endings: &str) -> Result<(), String> {
        let input: HtmlInputElement = document()?.create_element("input").map_err(|e| words(&e))?.dyn_into().map_err(|e| words(&e))?;
        input.set_type("file");
        input.set_accept(endings);
        let (files, chosen, ctx, asked) = (self.files.clone(), Rc::clone(&self.chosen), self.ctx.clone(), input.clone());
        let read = Closure::new(move || {
            let Some(file) = asked.files().and_then(|f| f.get(0)) else { return };
            if file.size() > fantasymapcraft_ui_egui::app::largest_opened() as f64 {
                chosen.borrow_mut().push((what, Err(trf("{path} is larger than a map file can be.", &[("path", &file.name())]))));
                return ctx.request_repaint();
            }
            let (files, chosen, ctx) = (files.clone(), Rc::clone(&chosen), ctx.clone());
            wasm_bindgen_futures::spawn_local(async move {
                let got = match wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await {
                    Ok(bytes) => files.opened(&file.name(), Uint8Array::new(&bytes).to_vec()).map_err(|e| e.detail().to_owned()),
                    Err(e) => Err(words(&e)),
                };
                chosen.borrow_mut().push((what, got));
                ctx.request_repaint();
            });
        });
        input.set_onchange(Some(read.as_ref().unchecked_ref()));
        input.click();
        self.reading = Some(read);
        Ok(())
    }
}

impl Dialogs for PageDialogs {
    fn open_map(&mut self, _start: Option<&str>) -> Choice {
        self.pick(For::Map, ".fmap")
    }

    fn save_map(&mut self, suggested: &str, _start: Option<&str>) -> Choice {
        Choice::Chosen(suggested.to_owned())
    }

    fn export_to(&mut self, _format: ExportFormat, suggested: &str) -> Choice {
        Choice::Chosen(suggested.to_owned())
    }

    fn open_picture(&mut self) -> Choice {
        self.pick(For::Picture, ".png,.jpg,.jpeg")
    }

    fn written_is_kept(&self) -> bool {
        false
    }
}

/// How long a download's bytes are kept for the browser to take them.
const KEEP_MS: i32 = 60_000;

/// Gives `bytes` to the browser as a download named `name`. `Ok` when it was asked to take them: it tells no more.
pub fn download(name: &Name, bytes: &[u8]) -> Result<(), IoRefusal> {
    let give = || -> Result<(), String> {
        let options = BlobPropertyBag::new();
        options.set_type("application/octet-stream");
        let parts = Array::of1(&Uint8Array::from(bytes));
        let blob = Blob::new_with_u8_array_sequence_and_options(&parts, &options).map_err(|e| words(&e))?;
        let url = Url::create_object_url_with_blob(&blob).map_err(|e| words(&e))?;
        let link: HtmlAnchorElement = document()?.create_element("a").map_err(|e| words(&e))?.dyn_into().map_err(|e| words(&e))?;
        link.set_href(&url);
        link.set_download(name.as_str());
        link.click();
        let forget = Closure::once_into_js(move || {
            // One that cannot be let go stays until the page closes.
            let _ = Url::revoke_object_url(&url);
        });
        if let Some(window) = web_sys::window() {
            let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(forget.unchecked_ref(), KEEP_MS);
        }
        Ok(())
    };
    give().map_err(|why| IoRefusal::new(RefusalKind::Io, format!("{name} could not be given to the browser: {why}")))
}

/// The page's files.
pub fn page_files() -> TabFiles {
    TabFiles::new(".fmap", Arc::new(download))
}
