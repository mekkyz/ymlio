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
    use std::path::Path;

    #[test]
    fn what_broke_something_once_is_solved_for_libyaml_too() {
        let each = |name: &str, check: &dyn Fn(&[u8])| {
            let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/found").join(name);
            for file in std::fs::read_dir(folder).unwrap() {
                let file = file.unwrap().path();
                println!("{}", file.display());
                check(&std::fs::read(file).unwrap());
            }
        };
        each("circle", &|input| held::circle::circle(JUDGES, input));
        each("data", &|input| held::data::data(JUDGES, input));
        each("delete", &|input| held::changes::delete(JUDGES, input));
        each("merge", &|input| {
            merging::merging(JUDGES, input);
            merging::known_changes(JUDGES, input);
        });
        each("set", &|input| held::changes::set(JUDGES, input));
    }

    #[test]
    fn a_change_of_an_everyday_file_changes_nothing_else() {
        held::random_files(2000, |input| held::changes::set(JUDGES, input));
    }

    #[test]
    fn a_changed_word_changes_only_its_line() {
        held::random_inputs(3000, |input| held::long_texts::long_texts(JUDGES, input));
    }
}
