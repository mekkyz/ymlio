//! The language of the script that asks.

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Language {
    Python,
    JavaScript,
}

impl Language {
    pub(super) fn read(name: &str) -> Option<Language> {
        match name {
            "python" => Some(Language::Python),
            "javascript" => Some(Language::JavaScript),
            _ => None,
        }
    }

    /// An argument as its user writes it.
    pub(super) fn argument(self, name: &str, value: &str) -> String {
        match self {
            Language::Python => format!("{name}={value}"),
            Language::JavaScript => format!("{{ {name}: {value} }}"),
        }
    }

    pub(super) fn true_or_false(self) -> &'static str {
        match self {
            Language::Python => "True or False",
            Language::JavaScript => "true or false",
        }
    }

    /// Allows a value of another type.
    pub(super) fn change_type(self) -> String {
        self.switch(match self {
            Language::Python => "change_type",
            Language::JavaScript => "changeType",
        })
    }

    pub(super) fn switch(self, name: &str) -> String {
        let on = match self {
            Language::Python => "True",
            Language::JavaScript => "true",
        };
        self.argument(name, on)
    }
}
