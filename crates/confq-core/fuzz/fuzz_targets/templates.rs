#![no_main]
//! The checks of `places` for templates.
use confq_core::{Options, Templates};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = confq_core::text::decode(data) else {
        return;
    };
    for templates in [Templates::Always, Templates::IfNeeded] {
        confq_core_fuzz::held::places::check(
            text,
            Options {
                templates,
                ..Options::default()
            },
        );
    }
});
