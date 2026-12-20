#![no_main]
//! The same data as libyaml, if both accept the text. Where it follows YAML 1.1, the tree has to have a remark.
use libfuzzer_sys::fuzz_target;
use ymlio_core::{Options, Templates, parse_with};
use ymlio_core_fuzz::libyaml;

const OTHER_IN_YAML11: [&str; 6] =
    ["old-line-break", "unusual-anchor-name", "mark-in-brackets", "empty-key-in-brackets", "late-byte-order-mark", "text-without-indentation"];

fuzz_target!(|data: &[u8]| {
    let Ok(text) = ymlio_core::text::decode(data) else { return };
    let tree = parse_with(text, Options { templates: Templates::Never, ..Options::default() });
    let has_remark = tree.remarks().iter().any(|remark| OTHER_IN_YAML11.contains(&remark.code));
    // the official test suite wants something else than libyaml for blanks at the very end of a block of text
    let is_disputed = text.ends_with([' ', '\t']);
    // a text of C ends at a zero byte, which a tag can have as %00
    let has_zero = text.contains("%00");
    if tree.problems().is_empty()
        && !has_remark
        && !is_disputed
        && !has_zero
        && let Some(difference) = libyaml::difference(&tree)
    {
        panic!("{difference}");
    }
});
