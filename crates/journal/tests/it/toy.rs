//! The toy engine of the tests that need one is `testkit`'s ([`fantasymapcraft_testkit::kill`]); these
//! are the few helpers the journal's tests use around it.

use fantasymapcraft_journal::{InvocationId, Opened};
pub(crate) use fantasymapcraft_testkit::kill::doc::Doc;
pub(crate) use fantasymapcraft_testkit::kill::toy::{End, Toy, fingerprint};

/// The invocations a recovered folder's document applied, in order.
pub(crate) fn recovered_doc(opened: &Opened) -> Vec<InvocationId> {
    Doc::recovered(opened).unwrap().applied
}

/// A document that applied `ids`, as a checkpoint payload.
pub(crate) fn encode_doc(ids: &[InvocationId]) -> Vec<u8> {
    Doc { applied: ids.to_vec(), ..Doc::default() }.encode()
}
