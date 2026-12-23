//! Shared code of the fuzz targets, for example `cargo fuzz run set -- -dict=yaml.dict -max_len=700`.

#[path = "../../tests/held/mod.rs"]
pub mod held;
pub mod libyaml;

pub const JUDGES: &[held::Judge] = &[held::OURSELVES, libyaml::JUDGE];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_word_changes_only_its_line() {
        held::long_texts::random_long_texts(JUDGES, 3000);
    }
}
