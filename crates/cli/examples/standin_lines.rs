//! A stand-in provider of lint that prints one line per finding, then a `checked` line: the
//! fixture of the lint tests for the adapter output `codebase-lines`. See `support/standin.rs`.

#[path = "support/standin.rs"]
mod standin;

use std::process::ExitCode;

use standin::Finding;

fn main() -> ExitCode {
    standin::run(render)
}

/// The message is written as it is: a message holding a new line breaks the record, which is
/// what `--misbehave=inject` relies on.
fn render(files: u32, findings: &[Finding]) -> String {
    let mut text = String::new();
    for finding in findings {
        text.push_str(&format!(
            "finding\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            finding.path,
            finding.line,
            finding.column,
            finding.end_column,
            if finding.error { "error" } else { "warning" },
            finding.rule,
            finding.message
        ));
    }
    text.push_str(&format!("checked\t{files}\t{}\n", findings.len()));
    text
}
