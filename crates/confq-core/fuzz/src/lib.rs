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
    fn a_change_of_an_everyday_file_changes_nothing_else() {
        held::random_files(2000, |input| held::changes::set(JUDGES, input));
    }

    #[test]
    fn a_changed_word_changes_only_its_line() {
        held::random_inputs(3000, |input| held::long_texts::long_texts(JUDGES, input));
    }
}
