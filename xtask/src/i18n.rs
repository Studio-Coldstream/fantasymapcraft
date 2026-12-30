//! `cargo xtask i18n` (rule 16, R8 T1): text a person reads goes through translation, with its English as the key.
//!
//! Read from the source of the crates and apps that ship, without their tests:
//!
//! - **Bare text**: words given straight to a widget, an accessibility node or the status line of the editor, without `tr`, `trf`,
//!   `tr_text` or `message`. [`ALLOWED`] names the few that are no language's. This sees only a text written where it is used; the
//!   editor's own test (`language::every_text_of_the_editor_can_be_translated`) finds the others where it looks.
//! - **Placeholders**: each `{name}` of a template has an argument of that name, and each argument a place. A person would read
//!   `{name}`, and a translator would not know of a value that is never shown.
//!
//! It writes the texts it finds to `target/i18n/en.txt`, for the catalogues: those looked up where they are written, and those in tables and
//! names that are looked up elsewhere. The second part is found by its form, and has a few that are never shown. What only an assistant
//! reads ([`ENGLISH_ONLY`], and a command's `summary`) is not among them. `target/i18n/translation-review.md` lists those with a count or a
//! name in them that may be hard to translate, but for what `i18n/reviewed.json` settles.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Expr, Lit, Token};

#[path = "../../i18n/catalog.rs"]
mod catalog;
mod catalogs;

/// Texts the editor draws as they are: names and notations.
const ALLOWED: &[&str] = &["JSON", "https://…"];

/// The folders whose source is not shown to a person who uses the program.
const UNSHIPPED: &[&str] = &[
    // sorted
    "apps/fantasymapcraft-feelrig/",
    "crates/testkit/",
];

/// Assistant and CLI-only text stays English; its placeholders are still checked.
const ENGLISH_ONLY: &[&str] = &["apps/fantasymapcraft-cli/", "crates/mcp/"];

/// Where the editor is drawn: bare text is looked for here.
const DRAWN: &[&str] = &[
    // sorted
    "apps/fantasymapcraft/",
    "crates/ui-egui/",
];

/// The methods whose text a person reads.
const READ_METHODS: &[&str] = &[
    // sorted
    "button",
    "checkbox",
    "collapsing",
    "colored_label",
    "heading",
    "hint_text",
    "label",
    "layout_no_wrap",
    "menu_button",
    "monospace",
    "on_disabled_hover_text",
    "on_hover_text",
    "radio",
    "radio_value",
    "say",
    "selectable_label",
    "selectable_value",
    "selected_text",
    "set_description",
    "set_label",
    "set_value",
    "small",
    "small_button",
    "strong",
    "text",
    "warn",
    "weak",
];

/// The types whose `new` takes such a text.
const READ_TYPES: &[&str] = &[
    // sorted
    "Button",
    "CollapsingHeader",
    "Label",
    "RichText",
    "WidgetText",
    "Window",
];

/// The fields of a table's rows that hold such a text.
const READ_FIELDS: &[&str] = &["beginner", "label", "name", "title"];

/// What was found in the source.
#[derive(Default)]
pub struct Found {
    /// What is wrong, with its place.
    pub wrong: Vec<String>,
    looked_up: BTreeSet<String>,
    plain: BTreeSet<String>,
    tables: BTreeSet<String>,
    plurals: BTreeSet<String>,
    contexts: BTreeMap<String, BTreeSet<String>>,
    origins: BTreeMap<String, BTreeSet<String>>,
    agent_descriptions: BTreeSet<String>,
    cli_help: BTreeSet<String>,
    cli_texts: BTreeSet<String>,
    allowed: BTreeSet<&'static str>,
}

pub fn run(root: &Path) -> Result<(), String> {
    run_catalog(root, None)
}

pub fn run_catalog(root: &Path, locale: Option<&str>) -> Result<(), String> {
    let out = std::process::Command::new("git")
        .args(["ls-files", "-z", "--", "crates/*.rs", "apps/*.rs", "packs/*.toml", "packaging/*.desktop", "packaging/*.wxs"])
        .current_dir(root)
        .output()
        .map_err(|e| format!("git ls-files: {e}"))?;
    if !out.status.success() {
        return Err(format!("git ls-files: {}", String::from_utf8_lossy(&out.stderr)));
    }
    let names = String::from_utf8(out.stdout).map_err(|e| e.to_string())?;
    let mut files = BTreeMap::new();
    for name in names.split('\0').filter(|n| n.contains("/src/") && !UNSHIPPED.iter().any(|u| n.starts_with(u))) {
        // A file deleted but not yet staged has nothing to read.
        if let Ok(text) = std::fs::read_to_string(root.join(name)) {
            files.insert(name.to_owned(), text);
        }
    }
    let mut found = read(&files)?;
    catalogs::resources(root, &names, &mut found)?;
    for a in ALLOWED.iter().filter(|a| !found.allowed.contains(*a)) {
        found.wrong.push(format!("ALLOWED (xtask/src/i18n.rs) has {a:?}, which no widget is given"));
    }
    let dir = root.join("target/i18n");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let lines = |texts: &BTreeSet<String>| texts.iter().map(|t| format!("{t:?}\n")).collect::<String>();
    let tables: BTreeSet<String> = found.tables.difference(&found.looked_up).cloned().collect();
    let text = format!("# Looked up where they are written\n{}\n# In tables and names\n{}", lines(&found.looked_up), lines(&tables));
    std::fs::write(dir.join("en.txt"), text).map_err(|e| e.to_string())?;
    let reviewed_file = root.join("i18n/reviewed.json");
    let reviewed = match std::fs::read_to_string(&reviewed_file) {
        Ok(text) => catalog::parse("i18n/reviewed.json", &text)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
        Err(e) => return Err(format!("i18n/reviewed.json: {e}")),
    };
    std::fs::write(dir.join("translation-review.md"), catalogs::audit(&found, &reviewed)?).map_err(|e| e.to_string())?;
    if !found.wrong.is_empty() {
        return Err(format!(
            "{}\n{} found; wrap text in `tr`, or name what is no language's in ALLOWED (xtask/src/i18n.rs)",
            found.wrong.join("\n"),
            found.wrong.len()
        ));
    }
    println!(
        "i18n exclusions: {} agent-only description literals; {} CLI help blocks; {} CLI-only lookup/table candidates",
        found.agent_descriptions.len(),
        found.cli_help.len(),
        found.cli_texts.len()
    );
    catalogs::run(root, locale, &found)?;
    catalogs::packaging(root, &names)?;
    println!("i18n: ok ({} texts looked up where they are written, {} in tables; target/i18n/en.txt)", found.looked_up.len(), tables.len());
    Ok(())
}

/// Reads `files`, each by its path from the root.
pub fn read(files: &BTreeMap<String, String>) -> Result<Found, String> {
    let mut parsed = Vec::new();
    let mut tests = BTreeSet::new();
    for (name, text) in files {
        let file = syn::parse_file(text).map_err(|e| format!("{name}:{}: {e}", e.span().start().line))?;
        let folder = name.strip_suffix(".rs").filter(|n| !["lib", "main", "mod"].iter().any(|m| n.ends_with(&format!("/{m}"))));
        let folder = folder.or_else(|| name.rsplit_once('/').map(|(f, _)| f)).unwrap_or_default();
        test_files(&file.items, folder, name.rsplit_once('/').map_or("", |(f, _)| f), &mut tests);
        parsed.push((name, file));
    }
    let mut found = Found::default();
    for (name, file) in &parsed {
        if tests.iter().any(|t| *name == t || t.ends_with('/') && name.starts_with(t)) {
            continue;
        }
        if name.starts_with("crates/mcp/") || name.starts_with("apps/fantasymapcraft-cli/") {
            Excluded { agent: name.starts_with("crates/mcp/"), found: &mut found }.visit_file(file);
        }
        let drawn = DRAWN.iter().any(|d| name.starts_with(d));
        let mut given = Given::default();
        given.visit_file(file);
        let mut here = Found::default();
        Reader { name, drawn, table: false, given: BTreeSet::new(), file: &given.0, met: BTreeSet::new(), found: &mut here }.visit_file(file);
        found.wrong.append(&mut here.wrong);
        found.allowed.append(&mut here.allowed);
        found.agent_descriptions.append(&mut here.agent_descriptions);
        if name.starts_with("apps/fantasymapcraft-cli/") {
            found.cli_texts.extend(here.looked_up.union(&here.tables).filter(|text| !found.cli_help.contains(*text)).cloned());
        }
        if !ENGLISH_ONLY.iter().any(|a| name.starts_with(a)) {
            found.looked_up.append(&mut here.looked_up);
            found.tables.append(&mut here.tables);
            found.plain.append(&mut here.plain);
            found.plurals.append(&mut here.plurals);
            for (context, mut keys) in here.contexts {
                found.contexts.entry(context).or_default().append(&mut keys);
            }
            for (source, mut locations) in here.origins {
                found.origins.entry(source).or_default().append(&mut locations);
            }
        }
    }
    Ok(found)
}

/// The files of the modules for tests that `items` name, theirs in `folder`, or from `beside` where a
/// `#[path]` names one: each file, and the folder of its own modules.
fn test_files(items: &[syn::Item], folder: &str, beside: &str, out: &mut BTreeSet<String>) {
    for item in items {
        let syn::Item::Mod(m) = item else { continue };
        match &m.content {
            Some((_, items)) if !for_tests(&m.attrs) => {
                let inner = format!("{folder}/{}", m.ident);
                test_files(items, &inner, &inner, out);
            }
            None if for_tests(&m.attrs) => {
                let path = m.attrs.iter().find_map(|a| match &a.meta {
                    syn::Meta::NameValue(v) if v.path.is_ident("path") => match &v.value {
                        Expr::Lit(syn::ExprLit { lit: Lit::Str(s), .. }) => Some(s.value()),
                        _ => None,
                    },
                    _ => None,
                });
                if let Some(path) = path {
                    out.insert(format!("{beside}/{path}"));
                    continue;
                }
                out.insert(format!("{folder}/{}.rs", m.ident));
                out.insert(format!("{folder}/{}/", m.ident));
            }
            _ => {}
        }
    }
}

struct Reader<'a> {
    name: &'a str,
    drawn: bool,
    /// Inside a table, or a function that names things.
    table: bool,
    /// The names any message of this function is given: a message may be chosen first and given its arguments after.
    given: BTreeSet<String>,
    /// The same for the whole file.
    file: &'a BTreeSet<String>,
    /// The messages met as the start of a chain of calls.
    met: BTreeSet<(usize, usize)>,
    found: &'a mut Found,
}

/// Whether the item is compiled for tests only.
fn for_tests(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|a| {
        a.path().is_ident("test")
            || a.path().is_ident("cfg")
                && a.parse_args::<syn::Meta>().is_ok_and(|m| match m {
                    syn::Meta::Path(p) => p.is_ident("test"),
                    syn::Meta::List(l) => {
                        l.path.is_ident("all")
                            && l.parse_args_with(Punctuated::<syn::Meta, Token![,]>::parse_terminated)
                                .is_ok_and(|p| p.iter().any(|m| m.path().is_ident("test")))
                    }
                    syn::Meta::NameValue(_) => false,
                })
    })
}

/// The expressions an expression can give: itself, or those of an `if`'s, a `match`'s or a block's ends.
fn ends<'a>(e: &'a Expr, out: &mut Vec<&'a Expr>) {
    match e {
        Expr::Reference(r) => ends(&r.expr, out),
        Expr::Paren(p) => ends(&p.expr, out),
        Expr::Group(g) => ends(&g.expr, out),
        Expr::Block(b) => last(&b.block, out),
        Expr::If(i) => {
            last(&i.then_branch, out);
            if let Some((_, other)) = &i.else_branch {
                ends(other, out);
            }
        }
        Expr::Match(m) => m.arms.iter().for_each(|a| ends(&a.body, out)),
        _ => out.push(e),
    }
}

fn last<'a>(b: &'a syn::Block, out: &mut Vec<&'a Expr>) {
    if let Some(syn::Stmt::Expr(e, None)) = b.stmts.last() {
        ends(e, out);
    }
}

/// The texts an expression can be, with where each is written.
fn texts(e: &Expr, out: &mut Vec<syn::LitStr>) {
    let mut all = Vec::new();
    ends(e, &mut all);
    for e in all {
        if let Expr::Lit(l) = e
            && let Lit::Str(s) = &l.lit
        {
            out.push(s.clone());
        }
    }
}

/// The texts an expression makes without a lookup: as [`texts`], and those formatted, copied or joined from them.
fn bare(e: &Expr, out: &mut Vec<syn::LitStr>) {
    let mut all = Vec::new();
    ends(e, &mut all);
    for e in all {
        match e {
            Expr::Macro(m) if m.mac.path.is_ident("format") => {
                if let Some(first) = arguments(&m.mac).first() {
                    texts(first, out);
                }
            }
            Expr::MethodCall(m) if ["into", "to_owned", "to_string", "as_str"].iter().any(|n| m.method == n) => bare(&m.receiver, out),
            Expr::Call(c) if name_of(&c.func).is_some_and(|n| n == "String::from") => c.args.iter().for_each(|a| bare(a, out)),
            _ => texts(e, out),
        }
    }
}

/// A macro's arguments, where they are expressions.
fn arguments(m: &syn::Macro) -> Vec<Expr> {
    m.parse_body_with(Punctuated::<Expr, Token![,]>::parse_terminated).map(|p| p.into_iter().collect()).unwrap_or_default()
}

/// A called path's last two names: `tr`, `Message::new`.
fn name_of(f: &Expr) -> Option<String> {
    let Expr::Path(p) = f else { return None };
    let names: Vec<String> = p.path.segments.iter().map(|s| s.ident.to_string()).collect();
    Some(
        names
            .get(names.len().saturating_sub(2)..)?
            .iter()
            .filter(|n| n.starts_with(char::is_uppercase) || Some(*n) == names.last())
            .cloned()
            .collect::<Vec<_>>()
            .join("::"),
    )
}

/// The names in braces.
fn places(text: &str) -> BTreeSet<String> {
    let named = |p: &str| p.split_once('}').map(|(n, _)| n.to_owned()).filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
    text.split('{').skip(1).filter_map(named).collect()
}

/// Whether a text has a word in it, its placeholders left out: two letters side by side. A command's id (`edit.group`) is none.
fn wordy(text: &str) -> bool {
    if text.trim_matches('.') == text && text.contains('.') && text.chars().all(|c| c.is_ascii_lowercase() || c == '.' || c == '_') {
        return false;
    }
    let mut depth = 0;
    let outside: Vec<char> = text
        .chars()
        .map(|c| {
            depth += i32::from(c == '{') - i32::from(c == '}');
            if depth > 0 || c == '}' { ' ' } else { c }
        })
        .collect();
    outside.windows(2).any(|w| w.iter().all(|c| c.is_alphabetic()))
}

impl Reader<'_> {
    fn at(&self, span: proc_macro2::Span) -> String {
        format!("{}:{}", self.name, span.start().line)
    }

    /// Templates looked up, with the names of the arguments given them where those are written there.
    fn templates(&mut self, key: &Expr, given: Option<&BTreeSet<String>>, plain: bool) {
        let mut all = Vec::new();
        texts(key, &mut all);
        let mut used = BTreeSet::new();
        for t in &all {
            let (text, at) = (t.value(), self.at(t.span()));
            let wanted = places(&text);
            if let Some(given) = given {
                for p in wanted.difference(given) {
                    self.found.wrong.push(format!("{at}: {text:?} has a place for {p}, which it is not given"));
                }
            }
            used.extend(wanted);
            self.found.origins.entry(text.clone()).or_default().insert(at);
            if plain {
                self.found.plain.insert(text.clone());
            }
            self.found.looked_up.insert(text);
        }
        // Where a text is chosen by a call, its places are not known here.
        if !all.is_empty()
            && let Some(given) = given
        {
            for g in given.difference(&used) {
                self.found.wrong.push(format!("{}: {:?} is given {g}, which it has no place for", self.at(key.span()), all[0].value()));
            }
        }
    }

    /// The names given to messages in a function; one that makes a message may leave a place for its callers, in the same file.
    fn given_to(&self, sig: &syn::Signature, body: &syn::Block) -> BTreeSet<String> {
        if matches!(&sig.output, syn::ReturnType::Type(_, t) if matches!(&**t, syn::Type::Path(p) if p.path.is_ident("Message"))) {
            return self.file.clone();
        }
        let mut given = Given::default();
        given.visit_block(body);
        given.0
    }

    /// An engine message: each place is given. One may be given more, as fields for agents, and one in a constant is given its
    /// values where it is used.
    fn message(&mut self, c: &syn::ExprCall, given: &BTreeSet<String>) {
        let counted = name_of(&c.func).is_some_and(|n| n == "Message::plural" || n == "trn");
        let mut all = Vec::new();
        c.args.iter().take(1 + usize::from(counted)).for_each(|a| texts(a, &mut all));
        if counted && all.len() == 2 {
            self.found.plurals.insert(format!("{}|{}", all[0].value(), all[1].value()));
        }
        for t in &all {
            let at = self.at(t.span());
            self.found.origins.entry(t.value()).or_default().insert(at);
            let known = |p: &str| self.table || counted && p == "n" || self.given.contains(p);
            for p in places(&t.value()).difference(given).filter(|p| !known(p)) {
                self.found.wrong.push(format!("{}: {:?} has a place for {p}, which it is not given", self.at(t.span()), t.value()));
            }
            if !counted {
                self.found.plain.insert(t.value());
            }
            self.found.looked_up.insert(t.value());
        }
    }

    fn shown(&mut self, e: &Expr) {
        if !self.drawn {
            return;
        }
        let mut all = Vec::new();
        bare(e, &mut all);
        for t in all.iter().filter(|t| wordy(&t.value())) {
            let text = t.value();
            if let Some(a) = ALLOWED.iter().find(|a| **a == text) {
                self.found.allowed.insert(a);
            } else {
                self.found.wrong.push(format!("{}: {text:?} is shown without a lookup", self.at(t.span())));
            }
        }
    }
}

/// The names given to messages in a function's body.
#[derive(Default)]
struct Given(BTreeSet<String>);

impl<'ast> Visit<'ast> for Given {
    fn visit_item(&mut self, i: &'ast syn::Item) {
        if !attributes(i).is_some_and(for_tests) {
            visit::visit_item(self, i);
        }
    }

    fn visit_expr_method_call(&mut self, m: &'ast syn::ExprMethodCall) {
        // One written with its message is that message's own.
        if !start_of(m).is_some_and(|(c, _)| is_message(c)) {
            self.0.extend(with_name(m));
        }
        visit::visit_expr_method_call(self, m);
    }
}

/// The name in `.with("name", …)`.
fn with_name(m: &syn::ExprMethodCall) -> Option<String> {
    let Some(Expr::Lit(l)) = m.args.first().filter(|_| m.method == "with") else { return None };
    if let Lit::Str(s) = &l.lit { Some(s.value()) } else { None }
}

/// The call a chain of methods starts at, and the names its `with`s give.
fn start_of(m: &syn::ExprMethodCall) -> Option<(&syn::ExprCall, BTreeSet<String>)> {
    let (mut from, mut given) = (&*m.receiver, BTreeSet::new());
    given.extend(with_name(m));
    while let Expr::MethodCall(inner) = from {
        given.extend(with_name(inner));
        from = &inner.receiver;
    }
    if let Expr::Call(c) = from { Some((c, given)) } else { None }
}

fn is_message(c: &syn::ExprCall) -> bool {
    name_of(&c.func).is_some_and(|n| n == "Message::new" || n == "Message::plural")
}

/// The attributes of the items that hold code.
fn attributes(i: &syn::Item) -> Option<&[syn::Attribute]> {
    match i {
        syn::Item::Fn(x) => Some(&x.attrs),
        syn::Item::Mod(x) => Some(&x.attrs),
        syn::Item::Impl(x) => Some(&x.attrs),
        syn::Item::Const(x) => Some(&x.attrs),
        syn::Item::Static(x) => Some(&x.attrs),
        _ => None,
    }
}

/// Where a call is written.
fn place(c: &syn::ExprCall) -> (usize, usize) {
    let at = c.span().start();
    (at.line, at.column)
}

/// The names given by `&[("name", value), …]`; `None` when they are written elsewhere.
fn given_list(e: &Expr) -> Option<BTreeSet<String>> {
    let Expr::Reference(r) = e else { return None };
    let Expr::Array(a) = &*r.expr else { return None };
    a.elems
        .iter()
        .map(|e| {
            let Expr::Tuple(t) = e else { return None };
            let Some(Expr::Lit(l)) = t.elems.first() else { return None };
            if let Lit::Str(s) = &l.lit { Some(s.value()) } else { None }
        })
        .collect()
}

/// Count excluded material explicitly; JSON metadata's strings are tokens, not Rust expressions.
struct Excluded<'a> {
    agent: bool,
    found: &'a mut Found,
}

impl<'ast> Visit<'ast> for Excluded<'_> {
    fn visit_item_const(&mut self, item: &'ast syn::ItemConst) {
        if !self.agent
            && item.ident == "HELP"
            && let Expr::Lit(literal) = &*item.expr
            && let Lit::Str(text) = &literal.lit
        {
            self.found.cli_help.insert(text.value());
        }
        visit::visit_item_const(self, item);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        fn descriptions(tokens: proc_macro2::TokenStream, out: &mut BTreeSet<String>) {
            use proc_macro2::TokenTree;
            let tokens: Vec<_> = tokens.into_iter().collect();
            for triple in tokens.windows(3) {
                if let [TokenTree::Literal(key), TokenTree::Punct(colon), TokenTree::Literal(value)] = triple
                    && colon.as_char() == ':'
                    && syn::parse_str::<syn::LitStr>(&key.to_string()).is_ok_and(|s| s.value() == "description")
                    && let Ok(value) = syn::parse_str::<syn::LitStr>(&value.to_string())
                {
                    out.insert(value.value());
                }
            }
            for token in tokens {
                if let TokenTree::Group(group) = token {
                    descriptions(group.stream(), out);
                }
            }
        }
        if self.agent {
            descriptions(mac.tokens.clone(), &mut self.found.agent_descriptions);
        }
    }
}

impl Reader<'_> {
    /// A text in a table, which is shown through a lookup elsewhere.
    fn named(&mut self, s: &syn::LitStr) {
        let text = s.value();
        if self.table && wordy(&text) && text.starts_with(char::is_uppercase) {
            let at = self.at(s.span());
            self.found.origins.entry(text.clone()).or_default().insert(at);
            self.found.tables.insert(text);
        }
    }

    /// The texts among `tokens`, but for attributes: a comment for the documentation is one.
    fn named_in(&mut self, tokens: proc_macro2::TokenStream) {
        use proc_macro2::TokenTree;
        let mut attribute = false;
        for token in tokens {
            match &token {
                TokenTree::Group(group) if !attribute => self.named_in(group.stream()),
                TokenTree::Literal(literal) => {
                    // `RawLabel` and `OUT_DIR` name types and variables.
                    if let Lit::Str(s) = Lit::new(literal.clone())
                        && (s.value().contains(' ') || !s.value().chars().skip(1).any(char::is_uppercase))
                    {
                        self.named(&s);
                    }
                }
                _ => {}
            }
            attribute = matches!(&token, TokenTree::Punct(p) if p.as_char() == '#');
        }
    }
}

impl<'ast> Visit<'ast> for Reader<'_> {
    fn visit_item(&mut self, i: &'ast syn::Item) {
        if self.name.starts_with("apps/fantasymapcraft-cli/") && matches!(i, syn::Item::Const(c) if c.ident == "HELP") {
            return;
        }
        let Some(attrs) = attributes(i) else { return visit::visit_item(self, i) };
        if for_tests(attrs) {
            return;
        }
        let before = std::mem::replace(
            &mut self.table,
            match i {
                syn::Item::Const(_) | syn::Item::Static(_) => true,
                syn::Item::Fn(f) => names_things(&f.sig),
                _ => false,
            },
        );
        visit::visit_item(self, i);
        self.table = before;
    }

    fn visit_impl_item(&mut self, i: &'ast syn::ImplItem) {
        let (attrs, table) = match i {
            syn::ImplItem::Fn(f) => (&f.attrs, names_things(&f.sig)),
            syn::ImplItem::Const(c) => (&c.attrs, true),
            _ => return visit::visit_impl_item(self, i),
        };
        if for_tests(attrs) {
            return;
        }
        let before = std::mem::replace(&mut self.table, table);
        visit::visit_impl_item(self, i);
        self.table = before;
    }

    fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
        let here = self.given_to(&f.sig, &f.block);
        let before = std::mem::replace(&mut self.given, here);
        visit::visit_item_fn(self, f);
        self.given = before;
    }

    fn visit_impl_item_fn(&mut self, f: &'ast syn::ImplItemFn) {
        let here = self.given_to(&f.sig, &f.block);
        let before = std::mem::replace(&mut self.given, here);
        visit::visit_impl_item_fn(self, f);
        self.given = before;
    }

    // Documentation is not shown.
    fn visit_attribute(&mut self, _: &'ast syn::Attribute) {}

    // A table that a macro of ours reads, such as the document's core layers with their names.
    fn visit_item_macro(&mut self, i: &'ast syn::ItemMacro) {
        if i.ident.is_none() && !for_tests(&i.attrs) {
            let before = std::mem::replace(&mut self.table, true);
            self.named_in(i.mac.tokens.clone());
            self.table = before;
        }
        visit::visit_item_macro(self, i);
    }

    fn visit_lit_str(&mut self, s: &'ast syn::LitStr) {
        self.named(s);
    }

    fn visit_field_value(&mut self, f: &'ast syn::FieldValue) {
        // A command's `summary` is for agents and the command line, in English; a person reads its `beginner` line.
        if matches!(&f.member, syn::Member::Named(n) if n == "summary") {
            let mut descriptions = Vec::new();
            texts(&f.expr, &mut descriptions);
            self.found.agent_descriptions.extend(descriptions.into_iter().map(|text| text.value()));
            return;
        }
        let read = matches!(&f.member, syn::Member::Named(n) if READ_FIELDS.iter().any(|r| n == r));
        let before = self.table;
        self.table |= read;
        visit::visit_field_value(self, f);
        self.table = before;
    }

    fn visit_expr_call(&mut self, c: &'ast syn::ExprCall) {
        let name = name_of(&c.func).unwrap_or_default();
        match (name.as_str(), c.args.first()) {
            ("tr" | "tr_text", Some(key)) => self.templates(key, None, true),
            ("trc", Some(context)) => {
                let mut labels = Vec::new();
                texts(context, &mut labels);
                if let Some(key) = c.args.get(1) {
                    let mut keys = Vec::new();
                    texts(key, &mut keys);
                    for label in &labels {
                        for key in &keys {
                            self.found.contexts.entry(label.value()).or_default().insert(key.value());
                        }
                    }
                    self.templates(key, None, false);
                }
            }
            ("trf", Some(key)) => {
                let given = c.args.get(1).and_then(given_list);
                self.templates(key, given.as_ref(), true);
            }
            ("Message::new" | "Message::plural" | "trn", _) if self.met.insert(place(c)) => self.message(c, &BTreeSet::new()),
            (n, _) if n.strip_suffix("::new").is_some_and(|t| READ_TYPES.contains(&t)) => c.args.iter().for_each(|a| self.shown(a)),
            _ => {}
        }
        let table = self.table;
        if ["tr", "tr_text", "trc", "trf", "trn"].contains(&name.as_str()) {
            self.table = false;
        }
        visit::visit_expr_call(self, c);
        self.table = table;
    }

    fn visit_expr_method_call(&mut self, m: &'ast syn::ExprMethodCall) {
        if READ_METHODS.iter().any(|r| m.method == r) {
            // The value chosen comes before its text.
            let before = if m.method == "selectable_value" || m.method == "radio_value" { 2 } else { 0 };
            m.args.iter().skip(before).for_each(|a| self.shown(a));
        }
        // `Message::new(…).with("name", …)…`, met from its end: what is given is all before.
        if let Some((c, given)) = start_of(m)
            && is_message(c)
            && self.met.insert(place(c))
        {
            self.message(c, &given);
        }
        visit::visit_expr_method_call(self, m);
    }

    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        let args = arguments(m);
        if m.path.segments.last().is_some_and(|s| s.ident == "invalid") {
            let mut all = Vec::new();
            args.iter().skip(1).for_each(|a| texts(a, &mut all));
            self.found.looked_up.extend(all.iter().map(|t| format!("The parameters do not fit this command: `{{field}}` {}", t.value())));
            return;
        }
        // The arguments live no longer than this call, and the visitor wants the file's.
        let mut inner = Reader {
            name: self.name,
            drawn: self.drawn,
            table: self.table && m.path.is_ident("vec"),
            given: self.given.clone(),
            file: self.file,
            met: BTreeSet::new(),
            found: &mut *self.found,
        };
        for a in &args {
            inner.visit_expr(a);
        }
    }
}

/// Whether a function gives things' names: there is a `&'static str` in what it returns.
fn names_things(s: &syn::Signature) -> bool {
    struct Name(bool);
    impl<'ast> Visit<'ast> for Name {
        fn visit_type_reference(&mut self, r: &'ast syn::TypeReference) {
            self.0 |= r.lifetime.as_ref().is_some_and(|l| l.ident == "static") && matches!(&*r.elem, syn::Type::Path(p) if p.path.is_ident("str"));
            visit::visit_type_reference(self, r);
        }
    }
    let mut name = Name(false);
    name.visit_return_type(&s.output);
    name.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_use_survives_when_the_same_english_is_also_counted_or_contextual() {
        let source = r#"fn a() {
            tr("{n} items");
            trn("{n} item", "{n} items", 2);
            tr("Name");
            trc("tool", "Name");
            trc("date-month", "January");
        }"#;
        let found = read(&BTreeMap::from([("crates/ui-egui/src/a.rs".to_owned(), source.to_owned())])).unwrap();
        let texts = catalogs::catalog_texts(&found);
        assert!(texts.contains("{n} items") && texts.contains("Name"));
        assert!(!texts.contains("{n} item") && !texts.contains("January"));
        assert!(found.contexts["date-month"].contains("January"));
        assert!(found.plurals.contains("{n} item|{n} items"));
    }

    #[test]
    fn agent_only_descriptions_and_cli_help_are_counted_but_not_cataloged() {
        let files = BTreeMap::from([
            ("crates/mcp/src/a.rs".to_owned(), r#"fn a() { json!({"description": "Agent explanation"}); Message::new("Agent error"); }"#.to_owned()),
            (
                "apps/fantasymapcraft-cli/src/main.rs".to_owned(),
                r#"const HELP: &str = "Command-line help"; fn a() { Message::new("File refused"); }"#.to_owned(),
            ),
            ("crates/ui-egui/src/a.rs".to_owned(), r#"fn a() { tr("Shared description"); }"#.to_owned()),
        ]);
        let found = read(&files).unwrap();
        assert!(found.agent_descriptions.contains("Agent explanation"));
        assert!(found.cli_help.contains("Command-line help"));
        assert!(!found.looked_up.contains("Agent error") && !found.tables.contains("Command-line help"));
        assert!(!found.looked_up.contains("File refused") && !found.tables.contains("File refused"));
        assert!(found.cli_texts.contains("File refused"));
        assert!(found.looked_up.contains("Shared description"));
    }

    fn wrong(file: &str, text: &str) -> Vec<String> {
        read(&BTreeMap::from([(file.to_owned(), text.to_owned())])).unwrap().wrong
    }

    const EDITOR: &str = "crates/ui-egui/src/a.rs";

    #[test]
    fn text_shown_without_a_lookup_is_found_however_it_is_made() {
        for shown in [
            r#"ui.button("Save it");"#,
            r#"ui.label(format!("{n} objects"));"#,
            r#"ui.add(egui::Button::new(if on { "Stop" } else { tr("Go") }));"#,
            r#"self.say("Saved".to_owned());"#,
            r#"ui.label(if n > 0 { format!("{n} objects") } else { tr("None").to_owned() });"#,
            r#"ui.colored_label(red, "Careful");"#,
            r#"ui.label("done.");"#,
            r#"ui.selectable_value(&mut a, "wide", "Wide");"#,
            r#"ui.horizontal(|ui| { ui.label("Width"); });"#,
            r#"let x = vec![ui.label("Width")];"#,
        ] {
            let text = format!("fn f() {{ {shown} }}");
            assert_eq!(wrong(EDITOR, &text).len(), 1, "{shown}: {:?}", wrong(EDITOR, &text));
            assert!(wrong("crates/engine/src/a.rs", &text).is_empty(), "nothing is drawn there: {shown}");
            assert!(wrong(EDITOR, &format!("#[cfg(test)]\nmod tests {{ {text} }}")).is_empty(), "a test: {shown}");
        }
        for fine in [r#"ui.button(tr("Save it"));"#, r#"ui.label(format!("{n} %"));"#, r#"self.hint(ui.button(tr("Group")), "edit.group");"#] {
            assert!(wrong(EDITOR, &format!("fn f() {{ {fine} }}")).is_empty(), "{fine}: {:?}", wrong(EDITOR, &format!("fn f() {{ {fine} }}")));
        }
    }

    #[test]
    fn places_and_arguments_belong_together() {
        for bad in [
            r#"trf("{n} of {all}", &[("n", a)]);"#,
            r#"trf("None", &[("n", a)]);"#,
            r#"Message::new("{n} left");"#,
            r#"let a = Message::new("{n} left"); let b = Message::new("{n} right").with("n", c);"#,
            r#"Message::new("{n} of {all}").with("n", a);"#,
            r#"Message::plural("{n} in {place}", "some", a);"#,
        ] {
            assert_eq!(wrong(EDITOR, &format!("fn f() {{ {bad} }}")).len(), 1, "{bad}");
        }
        for fine in [
            r#"trf(if one { "One" } else { "{n} left" }, &[("n", a)]);"#,
            r#"trf("{n}", given);"#,
            r#"Message::new("{n} left").with("n", a).with("id", b);"#,
            r#"Message::plural("{n} in {place}", "{n} of them in {place}", a).with("place", b);"#,
            r#"const M: Message = Message::new("{n} left"); M.with("n", a);"#,
            r#"let m = if a { Message::new("{n} left") } else { Message::new("None") }; m.with("n", a);"#,
        ] {
            assert!(wrong(EDITOR, &format!("fn f() {{ {fine} }}")).is_empty(), "{fine}");
        }
    }

    #[test]
    fn a_place_left_for_the_caller_is_filled_in_the_same_file() {
        let makes = |of: &str| format!("fn why() -> {of} {{ Message::new(\"The {{layer}} layer\").into() }}");
        let fills = "fn f() { why().with(\"layer\", l); }";
        assert!(wrong(EDITOR, &format!("{} {fills}", makes("Message"))).is_empty());
        assert_eq!(wrong(EDITOR, &makes("Message")).len(), 1, "no one fills it");
        assert_eq!(wrong(EDITOR, &format!("{} {fills}", makes("Outcome"))).len(), 1, "nothing can be filled in later");
    }

    #[test]
    fn a_module_for_tests_in_a_file_of_its_own_is_not_shipped() {
        let files = |outer: &str| {
            BTreeMap::from([
                ("crates/ui-egui/src/a.rs".to_owned(), outer.to_owned()),
                ("crates/ui-egui/src/a/b/t.rs".to_owned(), "fn f() { ui.label(\"Width\"); }".to_owned()),
            ])
        };
        assert!(read(&files("mod b { #[cfg(test)] mod t; }")).unwrap().wrong.is_empty());
        assert_eq!(read(&files("mod b { mod t; }")).unwrap().wrong.len(), 1);
        assert!(read(&files("#[cfg(test)] #[path = \"a/b/t.rs\"] mod tests;")).unwrap().wrong.is_empty());
    }

    #[test]
    fn what_only_an_assistant_reads_is_checked_and_not_listed() {
        let of = |file: &str| read(&BTreeMap::from([(file.to_owned(), r#"fn f() { Message::new("{n} waits"); }"#.to_owned())])).unwrap();
        let (agents, others) = (of("crates/mcp/src/a.rs"), of("crates/engine/src/a.rs"));
        assert!(agents.looked_up.is_empty() && !others.looked_up.is_empty());
        assert_eq!((agents.wrong.len(), others.wrong.len()), (1, 1), "a place nobody fills is wrong in both");
    }

    #[test]
    fn texts_are_listed_by_where_they_are_looked_up() {
        let text = r#"const T: &[(&str, u8)] = &[("Two words", 1), ("edit.id", 2)];
            const S: Spec = Spec { beginner: "Lay a road.", summary: "For agents too" };
            impl K { fn english(self) -> &'static str { match self { K::A => "Paper" } } }
            kinds! { /// Told to nobody.
                Streets = "city.streets", "Streets", RawKind = "RawKind"; }
            macro_rules! kinds { ($a:tt) => { "Not a name" } }
            fn all() -> Vec<(u8, &'static str)> { vec![(1, "First one")] }
            fn f() { tr("Open"); spec(Spec { id: "a.b", title: "Draw route", summary: "For agents" }); other("Not shown"); }"#;
        let found = read(&BTreeMap::from([(EDITOR.to_owned(), text.to_owned())])).unwrap();
        assert_eq!(found.looked_up.iter().collect::<Vec<_>>(), ["Open"]);
        assert_eq!(found.tables.iter().collect::<Vec<_>>(), ["Draw route", "First one", "Lay a road.", "Paper", "Streets", "Two words"]);
    }
}
