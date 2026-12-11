//! What a provider said on stderr, as an error shows it.

/// The most lines of a failed provider's stderr repeated in the error.
const STDERR_LINES: usize = 10;

/// The first lines of what the provider said on stderr, its colour codes dropped and its other
/// control characters replaced so
/// that it cannot drive the terminal.
pub fn stderr_excerpt(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let lines: Vec<String> = text
        .lines()
        .map(without_colour)
        .filter(|line| !line.trim().is_empty())
        .take(STDERR_LINES)
        .map(|line| {
            line.chars()
                .map(|character| {
                    if character.is_control() {
                        '\u{fffd}'
                    } else {
                        character
                    }
                })
                .collect()
        })
        .collect();
    if lines.is_empty() {
        String::new()
    } else {
        format!("\nit printed on stderr:\n  {}", lines.join("\n  "))
    }
}

/// The line without its complete `ESC [ ... m` sequences, the colour codes a tool prints when it
/// thinks it writes to a terminal: they are text styling, and dropping them leaves the words.
/// Any other escape is left for the caller to replace.
fn without_colour(line: &str) -> String {
    let mut kept = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '\u{1b}' && chars.peek() == Some(&'[') {
            let mut ahead = chars.clone();
            ahead.next();
            let mut length = 0;
            let mut ended = false;
            for next in ahead {
                length += 1;
                if next == 'm' {
                    ended = true;
                    break;
                }
                if !(next.is_ascii_digit() || next == ';') {
                    break;
                }
            }
            if ended {
                // The `[`, the parameters and the `m`.
                for _ in 0..=length {
                    chars.next();
                }
                continue;
            }
        }
        kept.push(character);
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::stderr_excerpt;

    #[test]
    fn the_colour_codes_of_a_provider_are_dropped_not_shown_as_replacement_characters() {
        let coloured = b"\x1b[1m\x1b[31merror\x1b[0m: boom\n\x1b[38;5;208mwarning\x1b[0m: odd\n";
        let shown = stderr_excerpt(coloured);
        assert_eq!(
            shown,
            "\nit printed on stderr:\n  error: boom\n  warning: odd"
        );
    }

    #[test]
    fn any_other_control_character_is_still_replaced() {
        // A lone escape, a bell, a carriage return, an unfinished sequence: none reaches the
        // terminal; an OSC title sequence is not dropped as colour, its escape is replaced.
        let shown = stderr_excerpt(b"a\x1bb\x07c\rd\x1b[31");
        assert!(
            !shown
                .chars()
                .any(|c| c == '\x1b' || c == '\x07' || c == '\r')
        );
        assert!(shown.contains('\u{fffd}'), "{shown:?}");
        let osc = stderr_excerpt(b"\x1b]0;title\x07text");
        assert!(!osc.contains('\x1b') && !osc.contains('\x07'), "{osc:?}");
    }

    #[test]
    fn a_line_of_only_codes_is_blank() {
        assert_eq!(stderr_excerpt(b"\x1b[0m\n\x1b[1m\x1b[0m\n"), "");
    }
}
