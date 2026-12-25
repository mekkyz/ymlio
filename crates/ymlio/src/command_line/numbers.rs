//! Lets `ymlio set FILE PATH -5` and `ymlio get -:14` work, where a word with a minus is not a flag.

/// No argument of a program can hold this character.
const MARK: char = '\0';

/// Marks values that start with a minus, so that clap does not read them as flags.
pub(super) fn protect(command: &str, arguments: &[String]) -> Vec<String> {
    let end = arguments
        .iter()
        .position(|argument| argument == "--")
        .unwrap_or(arguments.len());
    let mark = |(place, argument): (usize, &String)| {
        let is_marked = is_line_of_input(argument) || command == "set" && is_value(argument);
        if place < end && is_marked {
            format!("{MARK}{argument}")
        } else {
            argument.clone()
        }
    };
    arguments.iter().enumerate().map(mark).collect()
}

/// True for `-:14`, a line of standard input.
fn is_line_of_input(argument: &str) -> bool {
    argument
        .strip_prefix("-:")
        .is_some_and(|rest| rest.starts_with(|letter: char| letter.is_ascii_digit()))
}

/// True for `-5`, `-.5`, `-.inf` and a list such as `- a`.
pub(super) fn is_value(argument: &str) -> bool {
    let Some(rest) = argument.strip_prefix('-') else {
        return false;
    };
    let number = rest.strip_prefix('.').unwrap_or(rest);
    number.starts_with(|letter: char| letter.is_ascii_digit())
        || rest.starts_with(".inf")
        || rest.starts_with([' ', '\n'])
}

pub(super) fn restore(value: &str) -> String {
    value.strip_prefix(MARK).unwrap_or(value).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_values_of_set_are_marked() {
        let words = |text: &str| text.split(' ').map(str::to_string).collect::<Vec<_>>();
        for (typed, marked) in [
            ("set a.yml b -5 --create", vec!["-5"]),
            ("set a.yml b -.5 c -.inf", vec!["-.5", "-.inf"]),
            ("set a.yml b -x -n", vec![]),
            ("set - b -- -5", vec![]),
            ("get a.yml -5", vec![]),
            ("get -:5 --document 1", vec!["-:5"]),
        ] {
            let typed = words(typed);
            let protected = protect(&typed[0], &typed);
            let found: Vec<_> = protected
                .iter()
                .filter(|word| word.starts_with(MARK))
                .map(|word| restore(word))
                .collect();
            assert_eq!(found, marked);
            assert_eq!(protected.iter().map(|word| restore(word)).collect::<Vec<_>>(), typed);
        }
        assert!(is_value("- 1\n- 2") && !is_value("-") && !is_value("-n"));
    }
}
