//! Shared code of the fuzz targets, for example `cargo fuzz run set -- -dict=yaml.dict -max_len=700`.

#[path = "../../tests/held/mod.rs"]
pub mod held;
pub mod libyaml;
#[path = "../../tests/held/merging.rs"]
pub mod merging;

pub const JUDGES: &[held::Judge] = &[held::OURSELVES, libyaml::JUDGE];
