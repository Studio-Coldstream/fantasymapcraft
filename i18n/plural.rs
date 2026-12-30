//! Adapt spelled-out English counts to the suite's matching-placeholder plural keys.
//! These keys are internal; untranslated output always uses the original English forms.
use std::borrow::Cow;

pub fn key_forms<'a>(one: &'a str, other: &'a str) -> (Cow<'a, str>, Cow<'a, str>) {
    let counted = one.contains("{n}") || other.contains("{n}");
    let key = |source: &'a str| {
        if !counted || source.contains("{n}") {
            Cow::Borrowed(source)
        } else if let Some(prefix) = source.strip_suffix('…') {
            Cow::Owned(format!("{prefix}{{n}}…"))
        } else {
            Cow::Owned(format!("{source}{{n}}"))
        }
    };
    (key(one), key(other))
}
