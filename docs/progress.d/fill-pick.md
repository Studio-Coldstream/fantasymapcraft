# Two fill tests wait for what lies under the pointer

`ui-egui`: a click right after a fill is kept and made once the index of what lies under the pointer is built. Two tests of fills looked before that, and
failed about once in 70 runs on a busy machine; now they wait for it, and so also test that such a click is answered.
