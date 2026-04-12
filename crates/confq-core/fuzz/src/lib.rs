//! Shared code of the fuzz targets, for example `cargo fuzz run set -- -dict=yaml.dict -max_len=700`.

#[path = "../../tests/held/mod.rs"]
pub mod held;
pub mod libyaml;
#[path = "../../tests/held/merging.rs"]
pub mod merging;

pub const JUDGES: &[held::Judge] = &[held::OURSELVES, libyaml::JUDGE];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_word_changes_only_its_line() {
        held::random_inputs(3000, |input| held::long_texts::long_texts(JUDGES, input));
    }
}
