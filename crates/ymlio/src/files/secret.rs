//! Files that look like they hold secrets. Of them no second copy is made unless somebody asks for it.

use std::path::Path;

const NAMES: [&str; 6] = ["secret", "password", "passwd", "credential", "vault", "token"];
const ENDINGS: [&str; 10] = [
    ".env",
    ".pem",
    ".key",
    ".p12",
    ".pfx",
    "id_rsa",
    "id_ed25519",
    "kubeconfig",
    ".netrc",
    ".htpasswd",
];
const LAST_WORDS: [&str; 10] = [
    "password",
    "passwd",
    "passphrase",
    "pwd",
    "secret",
    "token",
    "apikey",
    "credential",
    "credentials",
    "secretkey",
];
const WORDS_BEFORE_KEY: [&str; 7] = ["api", "access", "secret", "private", "encryption", "signing", "auth"];

/// Why a file looks like it holds a secret. The secret itself is never part of the answer.
pub(super) fn reason(file: &Path, content: &[u8], mode: u32) -> Option<String> {
    let parts = file
        .iter()
        .rev()
        .take(2)
        .map(|part| part.to_string_lossy().to_lowercase());
    for (number, part) in parts.enumerate() {
        let has_secret_ending = number == 0 && ENDINGS.iter().any(|ending| part.ends_with(ending));
        if has_secret_ending || NAMES.iter().any(|name| part.contains(name)) {
            return Some("it has the name of a file with secrets".into());
        }
    }
    if mode & 0o077 == 0 {
        return Some("only its owner may read it".into());
    }
    let text = String::from_utf8_lossy(content);
    let lines = text
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim_start().starts_with('#'));
    lines
        .into_iter()
        .find_map(|(number, line)| Some(format!("line {}: {}", number + 1, secret_in(line)?)))
}

fn secret_in(line: &str) -> Option<String> {
    if line.contains("-----BEGIN") && line.contains("PRIVATE KEY") {
        return Some("a private key".into());
    }
    if line.trim_end() == "kind: Secret" {
        return Some("kind: Secret".into());
    }
    if has_password_in_address(line) {
        return Some("an address with a password".into());
    }
    line.split([',', '{', '}', '[', ']']).find_map(secret_key)
}

/// The key, if it stands for a secret and the value is one.
fn secret_key(piece: &str) -> Option<String> {
    let piece = piece
        .trim()
        .trim_start_matches("- ")
        .trim_start_matches("export ")
        .trim_start_matches(['"', '\'']);
    let (key, value) = match (piece.split_once(": "), piece.split_once('=')) {
        (Some((key, value)), Some((name, _))) if key.len() < name.len() => (key, value),
        (_, Some((key, value))) | (Some((key, value)), None) => (key, value),
        (None, None) => return None,
    };
    let key = key.trim().trim_end_matches(['"', '\'']);
    let is_name = key
        .chars()
        .all(|letter| letter.is_alphanumeric() || matches!(letter, '_' | '-' | '.'));
    let is_sentence = value.split(" #").next().unwrap_or_default().trim().contains(' ') && !key.ends_with("phrase");
    // "reset_password: Reset your password" belongs to a translation
    (is_name && !is_sentence && is_secret_key(key) && is_secret_value(value)).then(|| super::name::shown(key))
}

fn is_secret_key(key: &str) -> bool {
    let words = words(key);
    match words.as_slice() {
        [.., before, last] if last == "key" => WORDS_BEFORE_KEY.contains(&before.as_str()),
        [.., last] => LAST_WORDS.contains(&last.as_str()),
        [] => false,
    }
}

/// `client`, `secret` for `clientSecret` and `CLIENT_SECRET`.
fn words(key: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut was_small = false;
    for letter in key.chars() {
        if !letter.is_alphanumeric() || was_small && letter.is_uppercase() {
            words.push(String::new());
        }
        if let (true, Some(word)) = (letter.is_alphanumeric(), words.last_mut()) {
            word.extend(letter.to_lowercase());
        }
        was_small = letter.is_lowercase();
    }
    words.retain(|word| !word.is_empty());
    words
}

/// False for nothing, for words that are no secret, and for a hint to the place where the secret really is.
fn is_secret_value(value: &str) -> bool {
    let value = value
        .split(" #")
        .next()
        .unwrap_or_default()
        .trim()
        .trim_matches(['"', '\''])
        .trim();
    let is_reference = value.starts_with(['$', '*', '!', '<', '%', '@', '/', '#', '&']);
    let is_word = [
        "", "null", "~", "true", "false", "yes", "no", "none", "read", "write", "password", "token", "secret",
    ]
    .contains(&value.to_lowercase().as_str());
    !is_reference && !is_word && !value.starts_with("./") && value != "ENC"
}

/// `://name:password@`
fn has_password_in_address(line: &str) -> bool {
    line.split("://").skip(1).any(|rest| {
        let host = rest.split(['/', ' ', '"', '\'']).next().unwrap_or_default();
        let password = host
            .rsplit_once('@')
            .and_then(|(person, _)| person.split_once(':'))
            .map(|(_, password)| password);
        password.is_some_and(is_secret_value)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn looks_secret(text: &str) -> bool {
        reason(Path::new("/srv/app/compose.yml"), text.as_bytes(), 0o644).is_some()
    }

    #[test]
    fn secrets_are_noticed() {
        for text in [
            "db:\n  password: hunter2\n",
            "environment:\n  - POSTGRES_PASSWORD=example\n",
            "\"clientSecret\": \"abc\",\n",
            "login: {user: a, password: 'bc'}\n",
            "passphrase: correct horse battery\n",
            "auth_token: 12345 # old\n",
            "api-key: abc\n",
            "AWS_SECRET_ACCESS_KEY: abc\n",
            "password: |\n  hunter2\n",
            "apiVersion: v1\nkind: Secret\n",
            "url: postgres://admin:hunter2@db/app\n",
            "key: |\n  -----BEGIN RSA PRIVATE KEY-----\n",
            "export DB_PASSWD=abc\n",
        ] {
            assert!(looks_secret(text), "{text}");
        }
    }

    #[test]
    fn ordinary_files_and_references_are_no_secrets() {
        for text in [
            "image: nginx\nports: [80]\n",
            "password: ${DB_PASSWORD}\n",
            "password: \"{{ db_password }}\"\n",
            "password: !secret db_password\n",
            "password: !vault |\n  $ANSIBLE_VAULT;1.1\n",
            "password: ENC[AES256_GCM,data:abc]\n",
            "password:\n  valueFrom: x\n",
            "password: ''\ntoken: null\nsecret: true\n",
            "POSTGRES_PASSWORD_FILE: /run/secrets/db\n",
            "secretName: web-tls\nmax_tokens: 4096\nkey: a\ncache_key: b\n",
            "# password: hunter2\n",
            "url: https://example.com:8080/a@b\nother: postgres://admin:${PASSWORD}@db\n",
            "kind: SealedSecret\n",
            "time: 12:30:00\n",
            "reset_password: Reset your password\npassword: Password\n",
            "permissions:\n  id-token: write\n",
            "If there is no token: ask for one\n",
        ] {
            assert!(!looks_secret(text), "{text}");
        }
    }

    #[test]
    fn the_name_and_the_mode_count_too() {
        for name in [
            "/a/secrets/app.yml",
            "/a/db-password.yml",
            "/a/prod.env",
            "/a/.env",
            "/a/Vault.yml",
        ] {
            assert!(reason(Path::new(name), b"a: 1", 0o644).is_some(), "{name}");
        }
        assert!(reason(Path::new("/secrets/deep/down/app.yml"), b"a: 1", 0o644).is_none());
        assert_eq!(
            reason(Path::new("/a/b.yml"), b"a: 1", 0o600).as_deref(),
            Some("only its owner may read it")
        );
    }

    #[test]
    fn the_reason_names_the_place_and_not_the_secret() {
        let reason = reason(Path::new("/a/b.yml"), b"a: 1\n  db_password: hunter2\n", 0o644);
        assert_eq!(reason.as_deref(), Some("line 2: db_password"));
    }
}
