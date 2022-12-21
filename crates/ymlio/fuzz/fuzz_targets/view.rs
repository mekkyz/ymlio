#![no_main]
//! Any keys in any text: nothing breaks, a text that can be read stays one, and everything goes back.
use libfuzzer_sys::fuzz_target;
use std::path::PathBuf;
use std::sync::OnceLock;

/// A folder for this process. The fuzzer ends without a clean end, so the folder of the last run is used again.
fn folder() -> &'static PathBuf {
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    FOLDER.get_or_init(|| {
        let folder = std::env::temp_dir().join(format!("ymlio-fuzz-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("the folder for temporary files can be written");
        folder
    })
}

fuzz_target!(|input: &[u8]| ymlio::view::play(input, folder()));
