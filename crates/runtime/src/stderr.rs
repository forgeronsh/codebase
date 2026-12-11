//! What a provider said on stderr, as an error shows it.

/// The most lines of a failed provider's stderr repeated in the error.
const STDERR_LINES: usize = 10;

/// The first lines of what the provider said on stderr, its control characters replaced so
/// that it cannot drive the terminal.
pub fn stderr_excerpt(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let lines: Vec<String> = text
        .lines()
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
