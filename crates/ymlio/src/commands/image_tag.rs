//! A new tag for images whose names fit, for `set --tag`.

use crate::failure::{Failure, Result};

/// Such as `ghcr.io/shop/*:2.1`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct NewTag {
    /// A `*` stands for any letters.
    name: String,
    /// It can have a digest behind it.
    tag: String,
}

/// What a new tag means for one value.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Fit {
    No,
    /// The tag is a variable, so it is chosen in another place.
    HasVariable,
    Yes {
        new: String,
        loses_digest: bool,
    },
}

impl NewTag {
    pub(super) fn read(value: &str) -> Result<NewTag> {
        let (image, digest) = split_digest(value);
        let (name, tag) = split_tag(image);
        match tag.filter(|tag| !tag.is_empty() && !name.is_empty()) {
            Some(tag) => Ok(NewTag {
                name: name.to_string(),
                tag: format!("{tag}{digest}"),
            }),
            None => {
                let message = "with --tag, VALUE is a name and a tag";
                Err(Failure::wrong_use(message).tip("such as 'ghcr.io/shop/*:2.1', where * stands for any letters"))
            }
        }
    }

    pub(super) fn name(&self) -> &str {
        &self.name
    }

    pub(super) fn fit(&self, old: &str) -> Fit {
        let (image, digest) = split_digest(old);
        // a variable such as ${TAG:-1.0} can have a colon
        let start = image.find(['$', '{']).unwrap_or(image.len());
        let (before, variable) = image.split_at(start);
        let (name, tag) = split_tag(before);
        if name.is_empty() || old.contains(char::is_whitespace) || !fits(&self.name, name) {
            return Fit::No;
        }
        if !variable.is_empty() {
            return if tag.is_some() { Fit::HasVariable } else { Fit::No };
        }
        Fit::Yes {
            new: format!("{name}:{}", self.tag),
            loses_digest: !digest.is_empty() && !self.tag.contains('@'),
        }
    }
}

fn split_digest(image: &str) -> (&str, &str) {
    image.split_at(image.find('@').unwrap_or(image.len()))
}

/// The colon in `localhost:5000/shop` belongs to a port.
fn split_tag(image: &str) -> (&str, Option<&str>) {
    let last = image.rfind('/').map_or(0, |slash| slash + 1);
    match image.get(last..).and_then(|end| end.find(':')) {
        Some(colon) => {
            let (name, tag) = image.split_at(last + colon);
            (name, tag.get(1..))
        }
        None => (image, None),
    }
}

fn fits(pattern: &str, name: &str) -> bool {
    let mut parts = pattern.split('*');
    let Some(mut rest) = parts.next().and_then(|start| name.strip_prefix(start)) else {
        return false;
    };
    let mut parts: Vec<&str> = parts.collect();
    let Some(end) = parts.pop() else {
        return rest.is_empty();
    };
    for part in parts {
        let Some(at) = rest.find(part) else { return false };
        rest = rest.get(at + part.len()..).unwrap_or_default();
    }
    rest.ends_with(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_fits_and_only_its_tag_changes() {
        for (value, old, expected) in [
            ("shop/*:2", "shop/web:1", Some("shop/web:2")),
            ("shop/*:2", "shop/web", Some("shop/web:2")),
            ("shop/*:2", "other/shop/web:1", None),
            ("*/shop-*-v*:2", "io/shop-a-v1:1", Some("io/shop-a-v1:2")),
            ("a*a:2", "a:1", None),
            ("nginx:2", "nginx:1", Some("nginx:2")),
            ("nginx:2", "nginx-x:1", None),
            ("*:2", "localhost:5000/web:1", Some("localhost:5000/web:2")),
            ("localhost:5000/*:2", "localhost:5000/web", Some("localhost:5000/web:2")),
            ("*:2@sha256:b", "web:1@sha256:a", Some("web:2@sha256:b")),
            ("*:2", "see web:1", None),
            ("*:2", "${IMAGE}", None),
            ("*:2", "", None),
        ] {
            let new = match NewTag::read(value).unwrap().fit(old) {
                Fit::Yes { new, .. } => Some(new),
                _ => None,
            };
            assert_eq!(new.as_deref(), expected, "{value} {old}");
        }
        let tag = NewTag::read("*:2").unwrap();
        assert_eq!(tag.fit("web:${TAG:-1}"), Fit::HasVariable);
        assert!(matches!(tag.fit("web:1@sha256:a"), Fit::Yes { loses_digest: true, .. }));
        for wrong in ["2", "shop/web", ":2", "web:", "localhost:5000/web"] {
            assert!(NewTag::read(wrong).is_err(), "{wrong}");
        }
    }
}
