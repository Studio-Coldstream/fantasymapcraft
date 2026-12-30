//! What the drafts of version 1 had and it has no more (docs/map-format.md §5.7), stepped over as a draft's file or journal is read:
//!
//! - `tooth` of `settings`, `frame` and `wear` of `paper`: gone, as nothing was drawn by them;
//! - the `channels` of a settled run but `roughness`, which no brush gave. A journal's edits know a run by all that is in it, so these are read
//!   under a name of their own ([`RunOutput::FORMER`]) and go once nothing more is replayed ([`fantasymapcraft_doc::Map::without_former`]);
//! - an object that is a decoration of the kind `compass`, which was drawn by nothing and made by no command: gone. One in a journal is
//!   not stepped over, for a later edit may name it: that journal is refused and kept as it is.
//!
//! **Nothing else is.** Each is looked for at its own place alone and taken as what it was, a value of its form; the rest of the text is copied
//! byte for byte, a field given twice twice, so the reader refuses what it would have refused. Where none of them is there the text is not
//! touched.
//!
//! Only a development build reads a draft, and only there is any of it looked for. A file of a final version that has it is refused, as one
//! with any field no reader knows.

use fantasymapcraft_base::{ObjectId, Seed};
use fantasymapcraft_brush_model::painted::RunOutput;
use fantasymapcraft_doc::layer::MAX_OBJECTS;
use fantasymapcraft_doc::{LayerId, PackItemRef, StyleOverrides, SymbolChoice, Xform};
use serde::Deserialize;
use serde::de::{DeserializeOwned, Deserializer, Error, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::value::RawValue;

/// What every map of those drafts had: a document without it has nothing of them.
const MARK: &[u8] = b"\"tooth\"";
/// What an object has in it, one of these at least, when something of it is gone.
const IN_OBJECTS: [&[u8]; 6] = [b"\"compass\"", b"\"size\"", b"\"load\"", b"\"nib_angle\"", b"\"softness\"", b"\"scatter\""];
/// More fields than any object here has.
const FIELDS: usize = 64;

/// A place in a document or a patch below which something is gone, or may be.
#[derive(Clone, Copy)]
enum Place {
    Document,
    Settings,
    Paper,
    Objects,
    Object,
    Content,
    Payload,
    PaintedObject,
    Painted,
    /// A base, and a patch's base edit, whose `set` is one.
    Base,
    BaseEdit,
    Runs,
    Run,
    Channels,
    Channel,
    Patch,
    PatchSettings,
    PatchPaper,
    PatchContent,
    PatchBase,
}

/// What is done with a field.
enum Field {
    /// Something below it may be gone.
    Into(Place),
    /// It is gone, if it is one: a value of its form.
    Gone(fn(&str) -> bool),
    /// What a channel varies.
    Output,
}

fn is<T: DeserializeOwned>(text: &str) -> bool {
    serde_json::from_str::<T>(text).is_ok()
}

/// The grain that every map's settings had.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tooth {
    #[serde(rename = "seed")]
    _seed: Seed,
    scale: f64,
}

/// An object that was a compass, whole.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CompassObject {
    #[serde(rename = "id")]
    _id: ObjectId,
    #[serde(rename = "layer")]
    _layer: LayerId,
    #[serde(rename = "content")]
    _content: CompassContent,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CompassContent {
    #[serde(rename = "name")]
    _name: String,
    #[serde(rename = "locked")]
    _locked: bool,
    #[serde(default, rename = "style")]
    _style: StyleOverrides,
    #[serde(rename = "payload")]
    _payload: CompassPayload,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CompassPayload {
    #[serde(rename = "decoration")]
    _decoration: CompassDecoration,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum CompassDecoration {
    Compass {
        #[serde(rename = "symbol")]
        _symbol: SymbolChoice,
        #[serde(rename = "xform")]
        _xform: Xform,
    },
}

impl Place {
    fn field(self, name: &str) -> Option<Field> {
        use Place as P;
        let tooth = |text: &str| serde_json::from_str::<Tooth>(text).is_ok_and(|t| t.scale > 0.0 && t.scale <= 1000.0);
        Some(match (self, name) {
            (P::Document, "settings") | (P::PatchSettings, "settings") => Field::Into(P::Settings),
            (P::Document, "paper") | (P::PatchPaper, "sheet") => Field::Into(P::Paper),
            (P::Document, "objects") => Field::Into(P::Objects),
            (P::Settings, "tooth") => Field::Gone(tooth),
            (P::Paper, "frame") => Field::Gone(is::<PackItemRef>),
            (P::Paper, "wear") => Field::Gone(is::<ObjectId>),
            (P::Object | P::PatchContent, "content") => Field::Into(P::Content),
            (P::Content, "payload") => Field::Into(P::Payload),
            (P::Payload, "painted") => Field::Into(P::PaintedObject),
            (P::PaintedObject, "painted") => Field::Into(P::Painted),
            (P::Painted, "base") | (P::BaseEdit, "set") => Field::Into(P::Base),
            (P::Base, "runs") => Field::Into(P::Runs),
            (P::Run, "channels") => Field::Into(P::Channels),
            (P::Channel, "output") => Field::Output,
            (P::Patch, "settings") => Field::Into(P::PatchSettings),
            (P::Patch, "paper") => Field::Into(P::PatchPaper),
            (P::Patch, "object_insert" | "object_replace" | "object_restore") => Field::Into(P::PatchContent),
            (P::Patch, "painted_edit" | "stack_settle") => Field::Into(P::PatchBase),
            (P::PatchBase, "base") => Field::Into(P::BaseEdit),
            _ => return None,
        })
    }

    /// What each item of the list that is here is; `None` where an object is.
    fn items(self) -> Option<Place> {
        match self {
            Place::Objects => Some(Place::Object),
            Place::Runs => Some(Place::Run),
            Place::Channels => Some(Place::Channel),
            _ => None,
        }
    }
}

fn has(text: &str, what: &[u8]) -> bool {
    text.as_bytes().windows(what.len()).any(|w| w == what)
}

/// A draft's document without what is gone, its former channels under their own name; `None` where there is nothing of it.
pub(crate) fn document(text: &[u8]) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(text).ok().filter(|t| has(t, MARK))?;
    without(text, Place::Document)
}

/// The same of a patch.
pub(crate) fn patch(text: &[u8]) -> Option<Vec<u8>> {
    without(std::str::from_utf8(text).ok()?, Place::Patch)
}

fn without(text: &str, place: Place) -> Option<Vec<u8>> {
    let mut out = Copy { out: Vec::with_capacity(text.len()), found: false };
    // Only of one whole JSON value.
    serde_json::from_str::<IgnoredAny>(text).ok()?;
    out.copy(text.trim_matches([' ', '\t', '\r', '\n']), place);
    out.found.then_some(out.out)
}

struct Copy {
    out: Vec<u8>,
    /// Whether something that is gone was there.
    found: bool,
}

impl Copy {
    fn raw(&mut self, text: &str) {
        self.out.extend_from_slice(text.as_bytes());
    }

    /// Puts a comma before each but the first of a list or an object.
    fn next(&mut self, first: &mut bool) {
        if !std::mem::take(first) {
            self.out.push(b',');
        }
    }

    /// Copies `text`, the JSON at `place`. What is of another form than belongs there is copied as it is, for the reader to refuse.
    fn copy(&mut self, text: &str, place: Place) {
        if matches!(place, Place::Object) && !IN_OBJECTS.iter().any(|w| has(text, w)) {
            return self.raw(text);
        }
        match place.items() {
            Some(each) => {
                let Ok(Items(items)) = serde_json::from_str(text) else { return self.raw(text) };
                let mut first = true;
                self.out.push(b'[');
                for item in items {
                    if matches!(place, Place::Objects) && has(item.get(), IN_OBJECTS[0]) && is::<CompassObject>(item.get()) {
                        self.found = true;
                        continue;
                    }
                    self.next(&mut first);
                    self.copy(item.get(), each);
                }
                self.out.push(b']');
            }
            None => {
                let Ok(Fields(fields)) = serde_json::from_str(text) else { return self.raw(text) };
                let (mut first, mut gone) = (true, Vec::new());
                self.out.push(b'{');
                for (name, value) in fields {
                    let field = place.field(&name);
                    // Once each: one given twice is damage, as it was.
                    if let Some(Field::Gone(is)) = &field
                        && is(value.get())
                        && !gone.contains(&name)
                    {
                        self.found = true;
                        gone.push(name);
                        continue;
                    }
                    self.next(&mut first);
                    self.raw(&serde_json::Value::from(name).to_string());
                    self.out.push(b':');
                    match field {
                        Some(Field::Into(place)) => self.copy(value.get(), place),
                        Some(Field::Output) => self.output(value.get()),
                        _ => self.raw(value.get()),
                    }
                }
                self.out.push(b'}');
            }
        }
    }

    fn output(&mut self, text: &str) {
        match serde_json::from_str::<String>(text).ok().filter(|name| RunOutput::former(name).is_some()) {
            Some(name) => {
                self.found = true;
                self.raw(&serde_json::Value::from(format!("{}{name}", RunOutput::FORMER)).to_string());
            }
            None => self.raw(text),
        }
    }
}

/// An object's fields as they are written, one given twice twice.
struct Fields<'a>(Vec<(String, &'a RawValue)>);

impl<'de: 'a, 'a> Deserialize<'de> for Fields<'a> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Each;
        impl<'de> Visitor<'de> for Each {
            type Value = Vec<(String, &'de RawValue)>;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a document")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut out = Vec::new();
                while let Some((name, value)) = map.next_entry::<String, &RawValue>()? {
                    if out.len() == FIELDS {
                        return Err(A::Error::custom("too many fields"));
                    }
                    out.push((name, value));
                }
                Ok(out)
            }
        }
        d.deserialize_map(Each).map(Fields)
    }
}

/// A list's items as they are written, no more than a map has objects.
struct Items<'a>(Vec<&'a RawValue>);

impl<'de: 'a, 'a> Deserialize<'de> for Items<'a> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Each;
        impl<'de> Visitor<'de> for Each {
            type Value = Vec<&'de RawValue>;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a list")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut out = Vec::new();
                while let Some(item) = seq.next_element::<&RawValue>()? {
                    if u64::try_from(out.len()).unwrap_or(u64::MAX) >= MAX_OBJECTS {
                        return Err(A::Error::custom("too many objects"));
                    }
                    out.push(item);
                }
                Ok(out)
            }
        }
        d.deserialize_seq(Each).map(Items)
    }
}
