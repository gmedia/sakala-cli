//! Text the server sends is written by tenants: log lines, commit messages,
//! project names. Before a human sees it in a terminal, everything that could
//! drive that terminal is removed.

use anstream::adapter::strip_str;

/// Characters that reorder or hide text without being control characters:
/// bidirectional marks, embeddings, overrides, and isolates, line and
/// paragraph separators, and the byte order mark.
fn is_deceptive(character: char) -> bool {
    matches!(
        character,
        '\u{061C}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

fn clean(text: &str, keep_newlines: bool) -> String {
    // `strip_str` removes whole escape sequences so "[31m" is not left behind;
    // the filter below is what guarantees that no control character survives.
    strip_str(text)
        .to_string()
        .chars()
        .filter_map(|character| match character {
            '\n' if keep_newlines => Some('\n'),
            '\n' => Some(' '),
            '\t' => Some('\t'),
            _ if character.is_control() || is_deceptive(character) => None,
            _ => Some(character),
        })
        .collect()
}

/// One terminal line: no control characters except tab, no line breaks.
pub fn line(text: &str) -> String {
    clean(text.trim_end_matches(['\r', '\n']), false)
}

/// Text that may span lines, such as a multi-line variable value.
pub fn block(text: &str) -> String {
    clean(text, true)
}

/// A table cell: one line without tabs, at most `max` characters.
pub fn cell(text: &str, max: usize) -> String {
    let cleaned = line(text).replace('\t', " ");
    if cleaned.chars().count() <= max {
        return cleaned;
    }
    let mut short: String = cleaned.chars().take(max.saturating_sub(1)).collect();
    short.push('…');
    short
}

/// JSON text with the characters a terminal could act on written as `\uXXXX`.
///
/// `serde_json` already escapes U+0000 to U+001F. DEL, the C1 controls, and the
/// deceptive characters above can only occur inside JSON strings, so escaping
/// them leaves the document's meaning unchanged.
pub fn json_safe(json: &str) -> String {
    let mut output = String::with_capacity(json.len());
    for character in json.chars() {
        let layout = matches!(character, '\n' | '\t' | '\r');
        if (character.is_control() && !layout) || is_deceptive(character) {
            output.push_str(&format!("\\u{:04x}", u32::from(character)));
        } else {
            output.push(character);
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_removes_every_way_to_drive_a_terminal() {
        for (raw, expected) in [
            ("\u{1b}[31mmerah\u{1b}[0m", "merah"),
            ("\u{1b}]0;judul palsu\u{7}isi", "isi"),
            (
                "\u{1b}]8;;https://jahat.example\u{1b}\\klik\u{1b}]8;;\u{1b}\\",
                "klik",
            ),
            ("\u{1b}[2J\u{1b}[Hhapus", "hapus"),
            ("progres 10%\rprogres 90%\r\n", "progres 10%progres 90%"),
            ("a\nb", "a b"),
            ("kolom\tdua", "kolom\tdua"),
            ("a\u{8}\u{7f}b\u{0}", "ab"),
            ("abc\u{202E}gpj.exe", "abcgpj.exe"),
            ("Kopi ☕ é 日本 👩‍💻", "Kopi ☕ é 日本 👩‍💻"),
        ] {
            assert_eq!(line(raw), expected, "{raw:?}");
        }
    }

    #[test]
    fn no_control_character_survives_from_any_split_sequence() {
        for raw in [
            "\u{9b}31mx",
            "\u{1b}\u{1b}[31mx",
            "x\u{1b}",
            "\u{90}q\u{9c}x",
        ] {
            assert!(!line(raw).chars().any(char::is_control), "{raw:?}");
        }
    }

    #[test]
    fn block_keeps_line_breaks_only() {
        assert_eq!(block("satu\r\ndua\u{1b}[1m\n"), "satu\ndua\n");
    }

    #[test]
    fn cell_truncates_by_character() {
        assert_eq!(cell("éééé", 3), "éé…");
        assert_eq!(cell("abc", 3), "abc");
    }

    #[test]
    fn json_stays_equivalent_after_escaping() {
        let value = serde_json::json!({"pesan": "a\u{1b}[31m\u{9b}\u{202e}\u{7f}é"});
        let safe = json_safe(&serde_json::to_string_pretty(&value).unwrap());
        assert!(!safe.contains(['\u{1b}', '\u{9b}', '\u{202e}', '\u{7f}']));
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&safe).unwrap(),
            value
        );
    }
}
