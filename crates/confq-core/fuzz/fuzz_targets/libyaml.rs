#![no_main]
//! Reads the same data as libyaml if both accept the text.
use confq_core_fuzz::{held, libyaml};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = confq_core::text::decode(data) else {
        return;
    };
    let tree = held::yaml(text);
    if tree.problems().is_empty()
        && !libyaml::has_other_rules(&tree)
        && let Some(difference) = libyaml::difference(&tree)
    {
        panic!("{difference}");
    }
});
