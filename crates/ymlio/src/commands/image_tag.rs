//! A new tag for images whose names fit, for `set --tag`.

use crate::failure::{Failure, Result};

/// Such as `ghcr.io/shop/*:2.1`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct NewTag {
    /// A `*` stands for any letters.
    name: String,
    tag: String,
    /// With its `@`, or empty.
    digest: String,
}

/// What a new tag means for one value.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Fit {
    No,
    /// The tag comes from a variable, so it is chosen in another place.
    HasVariable,
    /// The image has this tag already.
    Same,
    Yes {
        image: String,
        loses_digest: bool,
    },
}

impl NewTag {
    pub(super) fn read(value: &str) -> Result<NewTag> {
        let Image { name, tag, digest } = Image::read(value);
        let has_blank = without_variables(value).contains(char::is_whitespace);
        let is_tag = |tag: &&str| !tag.is_empty() && !without_variables(tag).contains('*');
        match tag.filter(is_tag).filter(|_| !name.is_empty() && !has_blank) {
            Some(tag) => Ok(NewTag {
                name: name.to_string(),
                tag: tag.to_string(),
                digest: digest.to_string(),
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
        let Image { name, tag, digest } = Image::read(old);
        if name.is_empty() || without_variables(old).contains(char::is_whitespace) {
            return Fit::No;
        }
        let pattern: Vec<&str> = self.name.split('*').collect();
        let known = without_variables(name);
        // ${IMAGE} alone can bring its tag with it
        let end = tag.unwrap_or_else(|| name.get(last_part(&known)..).unwrap_or_default());
        if [end, digest]
            .iter()
            .any(|part| without_variables(part).contains(HIDDEN))
        {
            let known: Vec<&str> = known.split(HIDDEN).collect();
            return if can_be_same(&pattern, &known) {
                Fit::HasVariable
            } else {
                Fit::No
            };
        }
        if !fits(&pattern, name) {
            Fit::No
        } else if tag == Some(&self.tag) && (self.digest.is_empty() || self.digest == digest) {
            Fit::Same
        } else {
            Fit::Yes {
                image: format!("{name}:{}{}", self.tag, self.digest),
                loses_digest: !digest.is_empty() && self.digest.is_empty(),
            }
        }
    }
}

/// The parts of `ghcr.io/shop/web:2.1@sha256:0a`. A colon, a slash or an @ in a variable divides nothing.
struct Image<'text> {
    name: &'text str,
    tag: Option<&'text str>,
    /// With its `@`, or empty.
    digest: &'text str,
}

impl Image<'_> {
    fn read(text: &str) -> Image<'_> {
        let known = without_variables(text);
        let (image, digest) = text.split_at(known.find('@').unwrap_or(text.len()));
        let known = known.get(..image.len()).unwrap_or_default();
        // the colon in localhost:5000/shop belongs to a port
        let colon = known.rfind(':').filter(|colon| *colon >= last_part(known));
        let (name, tag) = image.split_at(colon.unwrap_or(image.len()));
        Image {
            name,
            tag: tag.strip_prefix(':'),
            digest,
        }
    }
}

/// Where the part behind the last slash starts.
fn last_part(name: &str) -> usize {
    name.rfind('/').map_or(0, |slash| slash + 1)
}

/// No image has this letter.
const HIDDEN: char = '\0';

/// The same text with [`HIDDEN`] in place of each byte of a variable, such as `${TAG:-1.0}`, `$TAG` or `{{ tag }}`.
fn without_variables(text: &str) -> String {
    let (mut depth, mut is_name) = (0_usize, false);
    let mut known = String::with_capacity(text.len());
    for letter in text.chars() {
        let was_inside = depth > 0;
        match letter {
            '{' => depth += 1,
            '(' if was_inside || is_name => depth += 1,
            '}' | ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        is_name = !was_inside && (letter == '$' || is_name && (letter.is_alphanumeric() || letter == '_'));
        if was_inside || depth > 0 || is_name {
            known.extend(std::iter::repeat_n(HIDDEN, letter.len_utf8()));
        } else {
            known.push(letter);
        }
    }
    known
}

/// True if both can stand for the same text, with any letters between the parts of each one.
fn can_be_same(one: &[&str], other: &[&str]) -> bool {
    match (one, other) {
        (parts, [text]) | ([text], parts) => fits(parts, text),
        ([start, .., end], [other_start, .., other_end]) => {
            (start.starts_with(other_start) || other_start.starts_with(start))
                && (end.ends_with(other_end) || other_end.ends_with(end))
        }
        _ => false,
    }
}

/// True if the text has these parts one after the other, with any letters between them.
fn fits(parts: &[&str], text: &str) -> bool {
    let [start, middle @ .., end] = parts else {
        return parts == [text];
    };
    let Some(mut rest) = text.strip_prefix(start) else {
        return false;
    };
    for part in middle {
        let Some((_, behind)) = rest.split_once(part) else {
            return false;
        };
        rest = behind;
    }
    rest.ends_with(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fit(value: &str, old: &str) -> Fit {
        NewTag::read(value).unwrap().fit(old)
    }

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
            ("*:2@sha256:b", "web:2", Some("web:2@sha256:b")),
            ("*:2", "see web:1", None),
            ("*:2", "", None),
            ("*:2", "${REG}/x:1", Some("${REG}/x:2")),
            ("*:2", "$REG/x:1", Some("$REG/x:2")),
            ("*:2", "${REG}/x", Some("${REG}/x:2")),
            ("*:2", "${REG:-ghcr.io/shop}/x:1", Some("${REG:-ghcr.io/shop}/x:2")),
            ("*/x:2", "{{ reg }}/x:1", Some("{{ reg }}/x:2")),
            ("*:2", "{{ reg }} x:1", None),
            ("${REG}/db:2", "${REG}/db:1", Some("${REG}/db:2")),
            ("${REG}/db:2", "${REG}/x:1", None),
            ("${REG:-a:5/b}/*:2", "${REG:-a:5/b}/db:1", Some("${REG:-a:5/b}/db:2")),
            ("ghcr.io/*:2", "${REG}/db:1", None),
            ("*:${TAG:-2}", "web:1", Some("web:${TAG:-2}")),
        ] {
            let new = match fit(value, old) {
                Fit::Yes { image, .. } => Some(image),
                _ => None,
            };
            assert_eq!(new.as_deref(), expected, "{value} {old}");
        }
        for wrong in [
            "2",
            "shop/web",
            ":2",
            "web:",
            "localhost:5000/web",
            "${IMAGE:-web:1}",
            "*: 2",
            "web:*",
        ] {
            assert!(NewTag::read(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_tag_from_a_variable_stays() {
        for (value, old, expected) in [
            ("*:2", "web:${TAG:-1}", true),
            ("*:2", "web:$TAG", true),
            ("*:2", "web:1.${PATCH}", true),
            ("*:2", "web:$(TAG)", true),
            ("*:2", "db:{{ tag }}", true),
            ("*:2", "db:${{ inputs.tag }}", true),
            ("*:2", "web:1@${DIGEST}", true),
            ("*:2", "${IMAGE}", true),
            ("*:2", "$REG/shop-${NAME}", true),
            ("web:2", "web:${TAG}", true),
            ("web:2", "db:${TAG}", false),
            ("shop/*:2", "${IMAGE}", true),
            ("shop/*:2", "shop/${NAME}", true),
            ("shop/*:2", "other/${NAME}", false),
            ("*/web:2", "${REG}/db:${TAG}", false),
            ("shop/web:2", "${REG}/web:${TAG}", true),
            ("shop/web:2", "${REG}/db:${TAG}", false),
            ("${REG}/db:2", "${REG}/db:${TAG}", true),
            ("*:2", "use ${IMAGE}", false),
        ] {
            let expected = if expected { Fit::HasVariable } else { Fit::No };
            assert_eq!(fit(value, old), expected, "{value} {old}");
        }
    }

    #[test]
    fn a_digest_goes_only_with_its_tag() {
        for old in ["web:2@sha256:a", "web:2"] {
            assert_eq!(fit("*:2", old), Fit::Same);
        }
        assert_eq!(fit("*:2@sha256:a", "web:2@sha256:a"), Fit::Same);
        for (value, old, expected) in [
            ("*:2", "web:1@sha256:a", true),
            ("*:2", "web@sha256:a", true),
            ("*:2@sha256:b", "web:2@sha256:a", false),
            ("*:2", "web:1", false),
        ] {
            let is_lost = matches!(fit(value, old), Fit::Yes { loses_digest, .. } if loses_digest);
            assert_eq!(is_lost, expected, "{value} {old}");
        }
    }
}
