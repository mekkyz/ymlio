#![no_main]
//! Reads the same data as granit if both accept the text.
use libfuzzer_sys::fuzz_target;
use ymlio_core::{Options, Templates, parse_with, second_opinion};

fuzz_target!(|data: &[u8]| {
    let Ok(text) = ymlio_core::text::decode(data) else { return };
    let tree = parse_with(text, Options { templates: Templates::Never, ..Options::default() });
    if tree.problems().is_empty()
        && let Err(problem) = second_opinion::ask(&tree)
    {
        panic!("{problem}");
    }
});
