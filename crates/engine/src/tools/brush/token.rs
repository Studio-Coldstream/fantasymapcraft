//! Preview tokens (architecture §3.6, N8; P1b-T2): what `brush.preview` binds its result to, and
//! the checks `brush.stroke` makes with it whenever it is staged and the session makes again when
//! the stroke enters `Committing`.
//!
//! **The token is an opaque handle.** What a preview binds stays in its session, in a table of the
//! last [`MAX_PREVIEWS`] previews ([`Previews`], the oldest dropped first); the token the caller
//! holds is only the session's tag and a handle into that table, both derived under the session's
//! nonce, so nothing in it can be altered to change what a stroke commits. A token whose handle the
//! session does not hold (made by another session, dropped, or damaged) is refused with
//! [`ToolError::UnknownPreview`]: preview again.
//!
//! A preview binds ([`Bound`]) the first **id** the stroke takes, its **resolved seed**, the
//! **identity** of what it reads and the **request** it was made for. The base view it was
//! computed on is reported with the preview but not bound: a base that changed only where the
//! stroke does not read still commits. The identity is a BLAKE3 hash, under the session's nonce,
//! of the Hand's and the evaluator's versions, the map's meta, the brush's recipe and the content
//! hash of the pack it comes from, the session's look, and each key the stroke reads: an object's
//! content, lock and core layer, a core layer's structure, or the whole map's semantic hash when
//! the stroke reads the map whole. Anything else may change beneath it.
//!
//! A stroke sent with a token is admitted with the token's seed, so it commits what the preview
//! showed; a token sent with another stroke than the one previewed is refused as a bad parameter,
//! and a change to what it binds refuses it with [`ToolError::BaseChanged`] (never a silent
//! recompute).

use std::collections::VecDeque;
use std::sync::Arc;

use fantasymapcraft_base::Seed;
use fantasymapcraft_base::blake3::Hasher;
use fantasymapcraft_doc::{CoreLayer, Map, NodeKind};
use fantasymapcraft_pack::{Look, Pack};
use serde_json::{Value, json};

use super::stroke_deps;
use crate::error::ToolError;
use crate::tx::{Key, core_of_object, object_lock};

/// The most previews a session keeps the bindings of; the oldest is dropped first.
pub const MAX_PREVIEWS: usize = 64;

/// The token format's version: its first byte.
const VERSION: u8 = 2;
/// The bytes a token encodes: its version, the session's tag and the handle.
const BYTES: usize = 1 + 8 + 16;
/// The length of a token's text: its bytes in hexadecimal.
pub(crate) const TOKEN_LEN: usize = 2 * BYTES;

/// The BLAKE3 key-derivation contexts of a session's tag, a handle, a binding's identity and
/// request.
const SESSION_CONTEXT: &[u8] = b"FantasyMapCraft 2026-11-25 brush preview token session.";
const HANDLE_CONTEXT: &[u8] = b"FantasyMapCraft 2026-11-25 brush preview token handle.";
const IDENTITY_CONTEXT: &[u8] = b"FantasyMapCraft 2026-11-25 brush preview token identity.";
const REQUEST_CONTEXT: &[u8] = b"FantasyMapCraft 2026-11-25 brush preview token request.";

/// A token's text, read: the tag of the session that made it and its handle there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Token {
    pub session: [u8; 8],
    pub handle: [u8; 16],
}

impl Token {
    /// The token as `brush.preview` returns it: lower-case hexadecimal.
    pub(crate) fn encode(&self) -> String {
        let mut bytes = Vec::with_capacity(BYTES);
        bytes.push(VERSION);
        bytes.extend_from_slice(&self.session);
        bytes.extend_from_slice(&self.handle);
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// A token from its text; `None` unless it has the form `brush.preview` gives.
    pub(crate) fn decode(text: &str) -> Option<Token> {
        if text.len() != TOKEN_LEN {
            return None;
        }
        // Lower-case hexadecimal only, so a token has one text.
        let nibble = |b: u8| match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            _ => None,
        };
        let (pairs, odd) = text.as_bytes().as_chunks::<2>();
        if !odd.is_empty() {
            return None;
        }
        let bytes = pairs.iter().map(|&[hi, lo]| Some((nibble(hi)? << 4) | nibble(lo)?)).collect::<Option<Vec<u8>>>()?;
        let (&version, rest) = bytes.split_first()?;
        let (session, rest) = rest.split_first_chunk::<8>()?;
        let (handle, rest) = rest.split_first_chunk::<16>()?;
        if version != VERSION || !rest.is_empty() {
            return None;
        }
        Some(Token { session: *session, handle: *handle })
    }
}

/// The tag a session's tokens carry: derived from its nonce, which it does not reveal.
fn session_tag(nonce: &[u8; 16]) -> [u8; 8] {
    let mut tag = [0; 8];
    Hasher::new_derive_key(SESSION_CONTEXT).update(nonce).finalize_xof(&mut tag);
    tag
}

/// What a preview binds (see the [module](self) docs), kept by its session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Bound {
    /// The first id the stroke takes.
    pub first: u64,
    pub seed: Seed,
    /// Whether the preview read the whole map (a stroke that chose its other objects from it).
    pub whole: bool,
    pub identity: [u8; 32],
    pub request: [u8; 32],
}

/// A session's recent previews: at most [`MAX_PREVIEWS`] bindings by handle, the oldest dropped
/// first. A clone keeps them (a clone of a session is a session of its own, with its own table).
#[derive(Clone, Debug, Default)]
pub(crate) struct Previews {
    /// Handles issued so far: the next handle's index. Never rewinds.
    issued: u64,
    recent: VecDeque<([u8; 16], Arc<Bound>)>,
}

impl Previews {
    /// Keeps `bound`, dropping the oldest past [`MAX_PREVIEWS`], and gives its token's text.
    pub(crate) fn keep(&mut self, nonce: &[u8; 16], bound: Bound) -> Result<String, ToolError> {
        let index = self.issued;
        self.issued = index.checked_add(1).ok_or(ToolError::internal("The session has made every preview it can."))?;
        let mut handle = [0; 16];
        Hasher::new_derive_key(HANDLE_CONTEXT).update(nonce).update(&index.to_le_bytes()).finalize_xof(&mut handle);
        self.recent.push_back((handle, Arc::new(bound)));
        while self.recent.len() > MAX_PREVIEWS {
            self.recent.pop_front();
        }
        Ok(Token { session: session_tag(nonce), handle }.encode())
    }

    /// Forgets every binding kept: other packs draw what they bound. Handles are never given twice.
    pub(crate) fn forget(&mut self) {
        self.recent.clear();
    }

    /// The binding of token `text`: [`ToolError::UnknownPreview`] unless this session (`nonce`)
    /// made it and still keeps it.
    fn find(&self, nonce: &[u8; 16], text: &str) -> Result<Arc<Bound>, ToolError> {
        let unknown = ToolError::UnknownPreview { max: u32::try_from(MAX_PREVIEWS).unwrap_or(u32::MAX) };
        let token = Token::decode(text).ok_or_else(|| unknown.clone())?;
        if token.session != session_tag(nonce) {
            return Err(unknown);
        }
        self.recent.iter().rev().find(|(h, _)| *h == token.handle).map(|(_, b)| Arc::clone(b)).ok_or(unknown)
    }

    /// Resolves the token of `brush.stroke` parameters `params`, if they carry one, at their
    /// admission: refused unless this session keeps it and it was made for this same request.
    /// The token leaves the parameters, and its resolved seed takes its place, so the stroke is
    /// computed again (and restored after a crash) with that seed; its binding is returned.
    pub(crate) fn resolve(&self, nonce: &[u8; 16], params: &mut Value) -> Result<Option<Arc<Bound>>, ToolError> {
        let Some(text) = params.get("preview_token").filter(|t| !t.is_null()) else { return Ok(None) };
        let bound = self.find(nonce, text.as_str().unwrap_or_default())?;
        if request(params)? != bound.request {
            return Err(crate::invalid!("preview_token", "was made for another stroke: send the stroke that was previewed, or preview this one"));
        }
        if let Value::Object(fields) = params {
            fields.remove("preview_token");
            fields.insert("seed".into(), json!(bound.seed.0));
        }
        Ok(Some(bound))
    }
}

/// What a stroke reads besides its parameters: the map beneath it and the session's look, packs,
/// evaluator versions and nonce.
pub(crate) struct Ground<'a> {
    pub map: &'a Map,
    pub look: Option<&'a Look>,
    pub packs: &'a [Arc<Pack>],
    pub versions: Vec<(&'static str, u32)>,
    pub nonce: [u8; 16],
    /// The session's dependents: what they read is bound too, since the stroke commits with
    /// what they re-arrange (R5 AD1a).
    pub dependents: Option<&'a dyn crate::dependents::Dependents>,
}

/// Feeds what is written into a hasher, counting it.
struct Feed<'a> {
    hasher: &'a mut Hasher,
    bytes: u64,
}

impl std::io::Write for Feed<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.hasher.update(buf);
        self.bytes = self.bytes.saturating_add(buf.len() as u64);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Adds `bytes`, then their length, so that consecutive parts cannot run into each other.
fn part(h: &mut Hasher, bytes: &[u8]) {
    h.update(bytes).update(&(bytes.len() as u64).to_le_bytes());
}

/// Adds `value`'s JSON text, then its length.
fn json(h: &mut Hasher, value: &impl serde::Serialize) -> Result<(), ToolError> {
    let mut feed = Feed { hasher: h, bytes: 0 };
    serde_json::to_writer(&mut feed, value).map_err(|_| ToolError::internal("A preview token's identity could not be encoded."))?;
    let bytes = feed.bytes;
    h.update(&bytes.to_le_bytes());
    Ok(())
}

/// Adds a core layer's structure: its flags, the user layer it adds to, and each node with its
/// objects.
fn core_layer(h: &mut Hasher, core: &CoreLayer) {
    part(h, core.kind.id().as_bytes());
    h.update(&[u8::from(core.visible), u8::from(core.locked)]).update(&core.insert_into.0.raw().to_le_bytes());
    for n in &core.nodes {
        h.update(&n.id.0.raw().to_le_bytes()).update(&n.parent.map_or(0, |p| p.0.raw()).to_le_bytes());
        part(h, n.name.as_bytes());
        h.update(&[u8::from(n.visible), u8::from(n.locked)]);
        match &n.kind {
            NodeKind::Layer { objects } => {
                h.update(&[1]).update(&(objects.len() as u64).to_le_bytes());
                for o in objects {
                    h.update(&o.raw().to_le_bytes());
                }
            }
            NodeKind::Group => {
                h.update(&[2]);
            }
        }
    }
    h.update(&(core.nodes.len() as u64).to_le_bytes());
}

/// The identity of what the stroke `params` describes reads on `ground` (see the [module](self)
/// docs); `whole` when its preview read the whole map.
pub(crate) fn identity(ground: &Ground<'_>, params: &Value, whole: bool) -> Result<[u8; 32], ToolError> {
    let map = ground.map;
    let mut h = Hasher::new_derive_key(IDENTITY_CONTEXT);
    h.update(&ground.nonce).update(&fantasymapcraft_stroke::HAND_VERSION.to_le_bytes());
    for (name, version) in &ground.versions {
        part(&mut h, name.as_bytes());
        h.update(&version.to_le_bytes());
    }
    json(&mut h, map.meta())?;
    // The recipe as the stroke finds it (`stroke::recipe`), and the pack it comes from.
    let id = params.get("brush").and_then(|b| b.get("id")).and_then(Value::as_str).unwrap_or_default();
    let version = params.get("brush").and_then(|b| b.get("version")).and_then(Value::as_u64);
    let brush = fantasymapcraft_brush_model::BrushId::new(id).ok().zip(version.and_then(|v| u32::try_from(v).ok()));
    let source = brush.and_then(|(id, version)| {
        let brush = fantasymapcraft_brush_model::BrushRef { id, version };
        fantasymapcraft_pack::resolve_brush_source(&fantasymapcraft_derive::pinned_packs(map), ground.packs, &brush).ok()
    });
    match source {
        Some((recipe, pack)) => {
            h.update(&[1]).update(&pack.content_hash());
            json(&mut h, recipe)?;
        }
        None => {
            h.update(&[0]);
        }
    }
    match ground.look {
        Some(look) => {
            h.update(&[1]);
            json(&mut h, look)?;
        }
        None => {
            h.update(&[0]);
        }
    }
    match ground.dependents {
        Some(d) => h.update(&[1]).update(&d.binding(map, ground.packs)),
        None => h.update(&[0]),
    };
    let reads = stroke_deps(params, Some(map)).reads;
    let whole = whole || reads.is_whole_map() || reads.iter().any(|k| matches!(k, Key::Paper | Key::Settings));
    if whole {
        h.update(b"map").update(&map.semantic_hash().0);
        return Ok(h.finalize());
    }
    for key in reads.iter() {
        match *key {
            Key::Object(id) => {
                h.update(b"object").update(&id.raw().to_le_bytes());
                match map.object(id) {
                    Some(o) => {
                        h.update(&[1]);
                        json(&mut h, o.content())?;
                        part(&mut h, object_lock(map, id).unwrap_or("").as_bytes());
                        part(&mut h, core_of_object(map, id).map_or("", |k| k.id()).as_bytes());
                    }
                    None => {
                        h.update(&[0]);
                    }
                }
            }
            Key::Core(kind) => {
                h.update(b"core");
                match map.layer(kind) {
                    Some(core) => {
                        h.update(&[1]);
                        core_layer(&mut h, core);
                    }
                    None => {
                        part(&mut h, kind.id().as_bytes());
                    }
                }
            }
            // Never a stroke's: the paper and settings are read as the whole map above, and a
            // stroke reads neither the title nor the reference picture.
            Key::Paper | Key::Reference | Key::Settings | Key::Title => {}
        }
    }
    Ok(h.finalize())
}

/// The hash of the request a token is for: every parameter but the token, by name.
pub(crate) fn request(params: &Value) -> Result<[u8; 32], ToolError> {
    let mut h = Hasher::new_derive_key(REQUEST_CONTEXT);
    if let Value::Object(fields) = params {
        let mut names: Vec<&String> = fields.keys().filter(|k| k.as_str() != "preview_token").collect();
        names.sort_unstable();
        for name in names {
            part(&mut h, name.as_bytes());
            if let Some(value) = fields.get(name) {
                json(&mut h, value)?;
            }
        }
    }
    Ok(h.finalize())
}

/// Checks preview binding `bound` of stroke `params` against `ground`, the base it is staged or
/// committed on: [`ToolError::BaseChanged`] when what it binds differs. `first` is the first id the
/// stroke takes when it is checked as it is staged; `None` once its ids are its own.
pub(crate) fn check(bound: &Bound, params: &Value, ground: &Ground<'_>, first: Option<u64>) -> Result<(), ToolError> {
    if first.is_some_and(|f| f != bound.first) || identity(ground, params, bound.whole)? != bound.identity {
        return Err(ToolError::BaseChanged);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_round_trips_and_damaged_text_is_refused() {
        let token = Token { session: [0xab; 8], handle: [0xcd; 16] };
        let text = token.encode();
        assert_eq!(text.len(), TOKEN_LEN);
        assert_eq!(Token::decode(&text), Some(token));
        let upper = text.to_uppercase();
        let mut version = text.clone();
        version.replace_range(0..2, "01");
        let non_ascii = format!("é{}", text.get(2..).unwrap());
        for bad in [&text[..TOKEN_LEN - 2], &format!("{text}00"), &upper, &version, &non_ascii, "", "t"] {
            assert_eq!(Token::decode(bad), None, "{bad}");
        }
    }
}
