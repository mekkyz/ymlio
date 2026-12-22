#![no_main]
//! Reads the same data as libyaml if both accept the text.
use libfuzzer_sys::fuzz_target;
use ymlio_core_fuzz::{held, libyaml};

fuzz_target!(|data: &[u8]| {
    let Ok(text) = ymlio_core::text::decode(data) else { return };
    let tree = held::yaml(text);
    if tree.problems().is_empty()
        && !libyaml::has_other_rules(&tree)
        && let Some(difference) = libyaml::difference(&tree)
    {
        panic!("{difference}");
    }
});
