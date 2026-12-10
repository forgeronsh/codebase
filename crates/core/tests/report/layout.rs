//! The layout rules of the spike 08 style guide that a person sees at once when they break: the
//! arrow line of a diagnostic lines up with the gutter of its excerpt, and blank lines never
//! follow each other.

/// The text without its ANSI escape sequences (`ESC [ ... letter`).
pub fn strip_ansi(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            plain.push(c);
        }
    }
    plain
}

fn is_gutter_mark(c: char) -> bool {
    matches!(c, '│' | '|' | '=')
}

/// What breaks the layout rules in a plain (unstyled) rendering; empty when it holds.
///
/// After an arrow line (`-->` at column `a`), every line of the diagnostic up to the next blank
/// line has its gutter mark (`│`, `|` or `=`) at column `a + 1`, with only spaces or a line
/// number before it; the lines of a mini-diff (`- ` or `+ ` after the indent) are the exception.
pub fn layout_errors(text: &str) -> Vec<String> {
    let mut errors = Vec::new();
    let lines: Vec<Vec<char>> = text.lines().map(|line| line.chars().collect()).collect();
    for (index, pair) in lines.windows(2).enumerate() {
        if pair[0].is_empty() && pair[1].is_empty() {
            errors.push(format!(
                "lines {} and {} are both blank",
                index + 1,
                index + 2
            ));
        }
    }
    let mut gutter: Option<usize> = None;
    for (index, line) in lines.iter().enumerate() {
        let number = index + 1;
        let text: String = line.iter().collect();
        let trimmed = text.trim_start();
        if line.is_empty() || !line[0].is_whitespace() && !line[0].is_ascii_digit() {
            gutter = None;
            continue;
        }
        if trimmed.starts_with("--> ") {
            let arrow = line.len() - trimmed.chars().count();
            gutter = Some(arrow + 1);
            continue;
        }
        let Some(column) = gutter else {
            continue;
        };
        if trimmed.starts_with("- ") || trimmed.starts_with("+ ") {
            continue;
        }
        let aligned = line.get(column).copied().is_some_and(is_gutter_mark)
            && line[..column]
                .iter()
                .all(|c| *c == ' ' || c.is_ascii_digit());
        if !aligned {
            errors.push(format!(
                "line {number}: gutter not at column {column}: {text:?}"
            ));
        }
    }
    errors
}

#[test]
fn the_checker_catches_a_misaligned_arrow_and_double_blanks() {
    let aligned = "error[x]: y\n  --> a.ts:9:1  (p)\n   │\n 9 │ z\n10 │ w\n   = fix (safe): v\n";
    assert!(
        layout_errors(aligned).is_empty(),
        "{:?}",
        layout_errors(aligned)
    );
    let shifted = aligned.replace("  --> ", " --> ");
    assert_eq!(layout_errors(&shifted).len(), 4);
    let blanks = format!("{aligned}\n\nnext\n");
    assert_eq!(layout_errors(&blanks).len(), 1);
}
