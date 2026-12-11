//! A stand-in provider of lint that prints one JSON document: the fixture of the lint tests for
//! the adapter output `codebase-json`. See `support/standin.rs`.

#[path = "support/standin.rs"]
mod standin;

use std::process::ExitCode;

use standin::Finding;

fn main() -> ExitCode {
    standin::run(render)
}

fn render(files: u32, findings: &[Finding]) -> String {
    let results: Vec<String> = findings
        .iter()
        .map(|finding| {
            format!(
                "    {{\"file\": {}, \"line\": {}, \"column\": {}, \"endColumn\": {}, \"severity\": {}, \"ruleId\": {}, \"message\": {}}}",
                quote(&finding.path),
                finding.line,
                finding.column,
                finding.end_column,
                if finding.error { 2 } else { 1 },
                quote(finding.rule),
                quote(&finding.message)
            )
        })
        .collect();
    if results.is_empty() {
        format!("{{\"filesChecked\": {files}, \"results\": []}}\n")
    } else {
        format!(
            "{{\n  \"filesChecked\": {files},\n  \"results\": [\n{}\n  ]\n}}\n",
            results.join(",\n")
        )
    }
}

/// A JSON string: the stand-in needs no JSON library for what it prints.
fn quote(text: &str) -> String {
    let mut quoted = String::from("\"");
    for character in text.chars() {
        match character {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\t' => quoted.push_str("\\t"),
            control if control.is_control() => {
                quoted.push_str(&format!("\\u{:04x}", u32::from(control)));
            }
            other => quoted.push(other),
        }
    }
    quoted.push('"');
    quoted
}
