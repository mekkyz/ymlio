//! Reads JSON, only as much as the tests need.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    dead_code,
    reason = "a test that cannot go on has to stop, and each test program uses only a part of it"
)]

/// JSON as it was read.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Json {
    Null,
    Boolean(bool),
    /// As it is written.
    Number(String),
    Text(String),
    List(Vec<Json>),
    Map(Vec<(String, Json)>),
}

impl Json {
    #[track_caller]
    pub(crate) fn get(&self, key: &str) -> &Json {
        let Json::Map(entries) = self else {
            panic!("{self:?} is no map");
        };
        let found = entries.iter().find(|(name, _)| name == key);
        &found.unwrap_or_else(|| panic!("{key} is missing in {self:?}")).1
    }

    #[track_caller]
    pub(crate) fn list(&self) -> &[Json] {
        let Json::List(items) = self else {
            panic!("{self:?} is no list");
        };
        items
    }

    #[track_caller]
    pub(crate) fn text(&self) -> &str {
        let Json::Text(text) = self else {
            panic!("{self:?} is no text");
        };
        text
    }

    #[track_caller]
    pub(crate) fn number(&self) -> &str {
        let Json::Number(number) = self else {
            panic!("{self:?} is no number");
        };
        number
    }
}

pub(crate) fn read_json(text: &str) -> Json {
    let mut characters = text.chars().peekable();
    let json = read_value(&mut characters);
    assert_eq!(
        characters.collect::<String>().trim(),
        "",
        "there is something after the JSON"
    );
    json
}

type Characters<'text> = std::iter::Peekable<std::str::Chars<'text>>;

fn skip_blanks(characters: &mut Characters) {
    while characters
        .next_if(|character| character.is_ascii_whitespace())
        .is_some()
    {}
}

fn read_value(characters: &mut Characters) -> Json {
    skip_blanks(characters);
    match characters.next().unwrap() {
        '"' => Json::Text(read_text(characters)),
        '[' => Json::List(read_items(characters, ']', read_value)),
        '{' => Json::Map(read_items(characters, '}', |characters| {
            skip_blanks(characters);
            assert_eq!(characters.next(), Some('"'));
            let key = read_text(characters);
            assert_eq!(characters.next(), Some(':'));
            (key, read_value(characters))
        })),
        first => {
            let mut word = String::from(first);
            while let Some(next) = characters.next_if(|next| next.is_alphanumeric() || "+-.".contains(*next)) {
                word.push(next);
            }
            match word.as_str() {
                "null" => Json::Null,
                "true" | "false" => Json::Boolean(word == "true"),
                _ => {
                    assert!(word.parse::<f64>().is_ok(), "{word} is no number");
                    Json::Number(word)
                }
            }
        }
    }
}

fn read_items<Item>(characters: &mut Characters, end: char, read: fn(&mut Characters) -> Item) -> Vec<Item> {
    let mut items = Vec::new();
    skip_blanks(characters);
    if characters.next_if_eq(&end).is_some() {
        return items;
    }
    loop {
        items.push(read(characters));
        skip_blanks(characters);
        match characters.next() {
            Some(',') => {}
            mark => {
                assert_eq!(mark, Some(end));
                return items;
            }
        }
    }
}

fn read_text(characters: &mut Characters) -> String {
    let mut text = String::new();
    loop {
        match characters.next().unwrap() {
            '"' => return text,
            '\\' => text.push(match characters.next().unwrap() {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                'u' => {
                    let digits: String = characters.by_ref().take(4).collect();
                    char::from_u32(u32::from_str_radix(&digits, 16).unwrap()).unwrap()
                }
                character => character,
            }),
            character => {
                assert!(!character.is_control(), "a control character in {text:?}");
                text.push(character);
            }
        }
    }
}
