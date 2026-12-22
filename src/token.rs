//! The personal access token, wrapped so it cannot be printed by accident.

use std::borrow::Cow;
use std::fmt;

use serde::{Deserialize, Serialize};

const PREFIX: &str = "skl_pat_";
const SECRET_LENGTH: usize = 40;
const CHECKSUM_LENGTH: usize = 8;

/// What replaces a token wherever text that may hold one is printed.
pub const REDACTED: &str = "skl_pat_[disamarkan]";

/// A token that matches the contract's pattern
/// `^skl_pat_[A-Za-z0-9]{40}[0-9a-f]{8}$`.
///
/// `Debug` is redacted and there is no `Display`: reading the value takes an
/// explicit [`Token::expose`].
#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct Token(String);

#[derive(Debug, PartialEq, Eq)]
pub struct InvalidToken;

impl fmt::Display for InvalidToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("bentuk token tidak dikenal")
    }
}

impl Token {
    pub fn parse(raw: &str) -> Result<Self, InvalidToken> {
        let raw = raw.trim();
        let body = raw.strip_prefix(PREFIX).ok_or(InvalidToken)?;
        if body.len() != SECRET_LENGTH + CHECKSUM_LENGTH || !body.is_ascii() {
            return Err(InvalidToken);
        }
        let (secret, checksum) = body.split_at(SECRET_LENGTH);
        let valid = secret.bytes().all(|byte| byte.is_ascii_alphanumeric())
            && checksum
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
        valid.then(|| Self(raw.to_owned())).ok_or(InvalidToken)
    }

    /// The raw value, for the `Authorization` header and the config file only.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Token([disamarkan])")
    }
}

impl TryFrom<String> for Token {
    type Error = InvalidToken;

    fn try_from(raw: String) -> Result<Self, Self::Error> {
        Self::parse(&raw)
    }
}

impl From<Token> for String {
    fn from(token: Token) -> Self {
        token.0
    }
}

/// Replaces everything that looks like a token, also a truncated one.
pub fn redact(text: &str) -> Cow<'_, str> {
    if !text.contains(PREFIX) {
        return Cow::Borrowed(text);
    }
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(PREFIX) {
        output.push_str(&rest[..start]);
        let after = &rest[start + PREFIX.len()..];
        rest = after.trim_start_matches(|c: char| c.is_ascii_alphanumeric());
        // The bare prefix is how messages explain what a token looks like.
        let is_bare = rest.len() == after.len();
        output.push_str(if is_bare { PREFIX } else { REDACTED });
    }
    output.push_str(rest);
    Cow::Owned(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> String {
        format!("{PREFIX}{}{}", "Ab3".repeat(13) + "Z", "0123abcd")
    }

    #[test]
    fn accepts_the_contract_pattern_and_trims_whitespace() {
        let token = Token::parse(&format!("  {}\r\n", sample())).unwrap();
        assert_eq!(token.expose(), sample());
    }

    #[test]
    fn rejects_everything_else() {
        let upper_checksum = sample().replace("abcd", "ABCD");
        let with_newline = sample().replace("Ab3", "A\n3");
        for raw in [
            "",
            "skl_pat_",
            "ghp_123",
            &sample()[..55],
            &upper_checksum,
            &with_newline,
        ] {
            assert_eq!(Token::parse(raw), Err(InvalidToken), "{raw:?}");
        }
        // 48 bytes that are not 48 characters must not panic on a char boundary.
        let multibyte = format!("{PREFIX}{}", "é".repeat(24));
        assert_eq!(Token::parse(&multibyte), Err(InvalidToken));
    }

    #[test]
    fn debug_never_shows_the_value() {
        let token = Token::parse(&sample()).unwrap();
        assert_eq!(format!("{token:?}"), "Token([disamarkan])");
    }

    #[test]
    fn redacts_every_occurrence() {
        let text = format!("a {0} b={0}, skl_pat_pendek.", sample());
        assert_eq!(
            redact(&text),
            format!("a {REDACTED} b={REDACTED}, {REDACTED}.")
        );
        assert!(matches!(redact("tanpa token"), Cow::Borrowed(_)));
        assert_eq!(redact("berawalan skl_pat_ saja"), "berawalan skl_pat_ saja");
    }
}
