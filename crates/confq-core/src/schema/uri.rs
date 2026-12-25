//! Addresses of schemas, such as `https://example.com/a.json#/definitions/x`.

/// The parts of an address in front of its `#`.
struct Parts<'a> {
    scheme: Option<&'a str>,
    host: Option<&'a str>,
    path: &'a str,
    query: Option<&'a str>,
}

impl<'a> Parts<'a> {
    fn of(address: &'a str) -> Parts<'a> {
        let is_scheme = |text: &str| {
            text.starts_with(|first: char| first.is_ascii_alphabetic())
                && text
                    .chars()
                    .all(|sign| sign.is_ascii_alphanumeric() || matches!(sign, '+' | '-' | '.'))
        };
        let (scheme, rest) = match address.split_once(':').filter(|(scheme, _)| is_scheme(scheme)) {
            Some((scheme, rest)) => (Some(scheme), rest),
            None => (None, address),
        };
        let (rest, query) = match rest.split_once('?') {
            Some((rest, query)) => (rest, Some(query)),
            None => (rest, None),
        };
        let (host, path) = match rest.strip_prefix("//") {
            Some(rest) => {
                let end = rest.find('/').unwrap_or(rest.len());
                let (host, path) = rest.split_at_checked(end).unwrap_or((rest, ""));
                (Some(host), path)
            }
            None => (None, rest),
        };
        Parts {
            scheme,
            host,
            path,
            query,
        }
    }

    fn write(&self, path: &str) -> String {
        let mut address = String::new();
        if let Some(scheme) = self.scheme {
            address.extend([scheme, ":"]);
        }
        if let Some(host) = self.host {
            address.extend(["//", host]);
        }
        address.push_str(path);
        if let Some(query) = self.query {
            address.extend(["?", query]);
        }
        address
    }
}

/// The address in front of the `#`, and what stands behind it.
pub(super) fn split(address: &str) -> (&str, &str) {
    address.split_once('#').unwrap_or((address, ""))
}

/// The address that a reference in the file `base` means, both without `#`.
pub(super) fn join(base: &str, reference: &str) -> String {
    let (from, to) = (Parts::of(base), Parts::of(reference));
    if to.scheme.is_some() {
        return if to.host.is_some() || to.path.starts_with('/') {
            to.write(&without_dots(to.path))
        } else {
            reference.to_string()
        };
    }
    let with = |host, query| Parts {
        scheme: from.scheme,
        host,
        path: "",
        query,
    };
    if to.host.is_some() {
        return with(to.host, to.query).write(&without_dots(to.path));
    }
    if to.path.is_empty() {
        return with(from.host, to.query.or(from.query)).write(from.path);
    }
    let folder = from.path.rfind('/').and_then(|end| from.path.get(..=end));
    let path = match folder {
        _ if to.path.starts_with('/') => to.path.to_string(),
        Some(folder) => format!("{folder}{}", to.path),
        None if from.host.is_some() => format!("/{}", to.path),
        None => to.path.to_string(),
    };
    with(from.host, to.query).write(&without_dots(&path))
}

/// `a/./b/../c` is `a/c`.
fn without_dots(path: &str) -> String {
    let mut kept: Vec<&str> = Vec::new();
    let count = path.split('/').count();
    for (index, part) in path.split('/').enumerate() {
        let is_last = index + 1 == count;
        match part {
            "." => {}
            ".." => {
                if kept.last().is_some_and(|last| !last.is_empty() && *last != "..") {
                    kept.pop();
                } else if !path.starts_with('/') {
                    kept.push("..");
                }
            }
            _ => kept.push(part),
        }
        if is_last && matches!(part, "." | "..") {
            kept.push("");
        }
    }
    kept.join("/")
}

/// `%25` is a `%`.
pub(super) fn decoded(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.bytes();
    while let Some(byte) = rest.next() {
        let mut behind = rest.clone();
        let mut digit = || behind.next().and_then(|byte| char::from(byte).to_digit(16));
        match (byte, digit(), digit()) {
            (b'%', Some(high), Some(low)) => {
                bytes.push(u8::try_from(high * 16 + low).unwrap_or_default());
                rest = behind;
            }
            _ => bytes.push(byte),
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::{decoded, join};

    #[test]
    fn references_are_joined_with_their_file() {
        for (base, reference, expected) in [
            ("", "", ""),
            ("", "a.json", "a.json"),
            ("schemas/a.json", "b.json", "schemas/b.json"),
            ("schemas/a.json", "../b.json", "b.json"),
            ("a.json", "../b.json", "../b.json"),
            ("a.json", "", "a.json"),
            ("http://x.com/a/b/c.json", "", "http://x.com/a/b/c.json"),
            ("http://x.com/a/b/c.json", "../d.json", "http://x.com/a/d.json"),
            ("http://x.com/a/b/c.json", "../../../d.json", "http://x.com/d.json"),
            ("http://x.com/a/b/c.json", "x/..", "http://x.com/a/b/"),
            ("http://x.com/a.json", "x/.", "http://x.com/x/"),
            ("http://x.com/a.json", "/b/c", "http://x.com/b/c"),
            ("http://x.com/a.json?x", "?y", "http://x.com/a.json?y"),
            ("http://x.com/a.json", "//y.com/b.json", "http://y.com/b.json"),
            ("http://x.com", "a.json", "http://x.com/a.json"),
            ("http://x.com/a", "urn:uuid:1-2", "urn:uuid:1-2"),
            ("urn:example:a?=b", "", "urn:example:a?=b"),
        ] {
            assert_eq!(join(base, reference), expected, "{reference} in {base}");
        }
    }

    #[test]
    fn signs_behind_a_percent_are_decoded() {
        assert_eq!(decoded("a%25b%22%c3%A4%zz%2"), "a%b\"ä%zz%2");
    }
}
