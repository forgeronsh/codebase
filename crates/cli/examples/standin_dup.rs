//! A stand-in provider of lint that ignores its arguments and prints one `codebase-json` document
//! with two findings of one rule at one place, whose messages differ: the fixture of the test that
//! a run keeps every finding of one output. It is not a linter.

use std::process::ExitCode;

fn main() -> ExitCode {
    let finding = |message: &str| {
        format!(
            "{{\"file\": \"src/x.ts\", \"line\": 1, \"column\": 1, \"severity\": 2, \
             \"ruleId\": \"r\", \"message\": \"{message}\"}}"
        )
    };
    println!(
        "{{\"filesChecked\": 1, \"results\": [{}, {}]}}",
        finding("first problem"),
        finding("second, different problem")
    );
    ExitCode::from(1)
}
