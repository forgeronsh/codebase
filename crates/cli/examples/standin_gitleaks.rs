//! A stand-in for gitleaks, the fixture of the `codebase secrets` tests: it is built from the
//! arguments Codebase gives and prints a report in the shape of gitleaks 8.30.1's JSON. It is
//! not a scanner: it looks for one value, the one in `STANDIN_SECRET`, in the lines it is told to
//! look at, and prints what gitleaks would for a leak of the rule `standin-secret`.
//!
//! What it takes from gitleaks, so that a test of what Codebase gives it means something:
//!
//! - the scope: with `--staged` it reads the content of the index (`git diff --cached`, then
//!   `git show :path`, run in the source of the scan, with the environment it has), never the
//!   working tree; `STANDIN_MODE=working-tree` makes it a scanner
//!   that reads the working tree anyway, to see what Codebase does with a report that names a
//!   file that is not staged;
//! - the configuration: `--config` first, else the `.gitleaks.toml` of the folder it runs in,
//!   whose `paths = ["..."]` allowlist excludes files, as gitleaks' does;
//! - the ignore files: the `.gitleaksignore` of the folder named by `--gitleaks-ignore-path` (or the
//!   file itself), and the one of the scan's source, the last argument when it is not an option
//!   (else the folder it runs in), each line `path:rule:line` hiding a leak, as gitleaks 8.30.1
//!   reads both whatever it is told;
//! - `gitleaks:allow` on a line, unless `--ignore-gitleaks-allow` is given;
//! - redaction: with `--redact` or `--redact=100` the value fields print `REDACTED`, unless
//!   `STANDIN_UNREDACTED` is set, which prints the value whatever it was told.
//!
//! What it does to be hostile, in the fields and the places a scanner could put the value:
//! when unredacted, `Secret`, `Match`, `Line` and `Description` hold it; `Fingerprint` holds the
//! sha256 of it in hex, and `STANDIN_MODE=chatty` also prints it on stderr. `STANDIN_MODE=fail`
//! prints it on stderr and exits 3, as a scanner that crashed. `STANDIN_RECORD`, a file the
//! test names, receives the arguments it got, one per line, then `--- config`, then the text of
//! the configuration file it was given, then `--- ignore`, then the text of the file named by
//! `--gitleaks-ignore-path` (`(none)` without it).
//!
//! It exits 1 when it found something, else 0, and prints `[]` in that case.

#[path = "support/sha256.rs"]
mod sha256;

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = std::env::var("STANDIN_SECRET").unwrap_or_default();
    let mode = std::env::var("STANDIN_MODE").unwrap_or_default();
    let config_path = args
        .iter()
        .position(|arg| arg == "--config")
        .and_then(|at| args.get(at + 1));
    if let Ok(record) = std::env::var("STANDIN_RECORD") {
        let config = config_path
            .and_then(|path| fs::read_to_string(path).ok())
            .unwrap_or_else(|| "(none)".to_owned());
        let ignore = args
            .iter()
            .position(|arg| arg == "--gitleaks-ignore-path")
            .and_then(|at| args.get(at + 1))
            .and_then(|path| fs::read_to_string(path).ok())
            .unwrap_or_else(|| "(none)".to_owned());
        let text = format!(
            "{}\n--- config\n{config}\n--- ignore\n{ignore}",
            args.join("\n")
        );
        if fs::write(record, text).is_err() {
            return ExitCode::from(2);
        }
    }
    if mode == "fail" {
        eprintln!("fatal: cannot scan: {value}");
        return ExitCode::from(3);
    }
    if !args.iter().any(|arg| arg == "--staged") || args.first().map(String::as_str) != Some("git")
    {
        eprintln!("stand-in: only `git --staged` is known");
        return ExitCode::from(2);
    }
    let redacted = args
        .iter()
        .any(|arg| arg == "--redact" || arg == "--redact=100")
        && std::env::var_os("STANDIN_UNREDACTED").is_none();
    let allow_comments = !args.iter().any(|arg| arg == "--ignore-gitleaks-allow");
    // The repository's own configuration is read only when none is given.
    let excluded = if config_path.is_none() {
        fs::read_to_string(".gitleaks.toml")
            .map(|text| allowed_paths(&text))
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let hidden = ignored(&args);
    let files = if mode == "working-tree" {
        working_tree()
    } else {
        staged(source(&args))
    };
    let mut leaks = Vec::new();
    if !value.is_empty() {
        for (path, text) in files {
            if excluded.contains(&path) {
                continue;
            }
            for (index, line) in text.lines().enumerate() {
                let fingerprint = format!("{path}:standin-secret:{}", index + 1);
                if hidden.contains(&fingerprint) {
                    continue;
                }
                if line.contains(&value) && !(allow_comments && line.contains("gitleaks:allow")) {
                    leaks.push(leak(&path, index + 1, line, &value, redacted));
                }
            }
        }
    }
    if mode == "chatty" {
        eprintln!("leaks found: {} ({value})", leaks.len());
    }
    let mut stdout = std::io::stdout().lock();
    let printed = if leaks.is_empty() {
        stdout.write_all(b"[]\n")
    } else {
        stdout.write_all(format!("[\n{}\n]\n", leaks.join(",\n")).as_bytes())
    };
    if printed.is_err() {
        return ExitCode::from(2);
    }
    ExitCode::from(u8::from(!leaks.is_empty()))
}

/// The source of the scan: the last argument when it is not an option and not a value of one,
/// else `.`.
fn source(args: &[String]) -> &str {
    let value_of_an_option = |at: usize| {
        at.checked_sub(1)
            .and_then(|before| args.get(before))
            .is_some_and(|before| matches!(before.as_str(), "--config" | "--gitleaks-ignore-path"))
    };
    args.iter()
        .enumerate()
        .rfind(|(at, arg)| !arg.starts_with('-') && !value_of_an_option(*at) && *at > 0)
        .map_or(".", |(_, arg)| arg.as_str())
}

/// The fingerprints of the ignore files gitleaks reads: the one `--gitleaks-ignore-path` names
/// (a file, or a folder that holds one; `.` without the option), and the one in the source of
/// the scan, the last argument when it is not an option and not a value of one, else `.`.
fn ignored(args: &[String]) -> Vec<String> {
    let named = args
        .iter()
        .position(|arg| arg == "--gitleaks-ignore-path")
        .and_then(|at| args.get(at + 1))
        .map_or(".", String::as_str);
    let source = source(args);
    let mut fingerprints = Vec::new();
    for place in [named, source] {
        let path = Path::new(place);
        let file = if path.is_dir() {
            path.join(".gitleaksignore")
        } else {
            path.to_owned()
        };
        if let Ok(text) = fs::read_to_string(file) {
            fingerprints.extend(text.lines().map(|line| line.trim().to_owned()));
        }
    }
    fingerprints
}

/// The record of one leak, with every field gitleaks 8.30.1 prints.
fn leak(path: &str, line_number: usize, line: &str, value: &str, redacted: bool) -> String {
    let shown = if redacted { "REDACTED" } else { value };
    let column = line.find(value).map_or(1, |byte| byte + 1);
    let shown_line = if redacted { "REDACTED" } else { line };
    format!(
        "  {{\n    \"RuleID\": \"standin-secret\",\n    \"Description\": {},\n    \"StartLine\": {line_number},\n    \"EndLine\": {line_number},\n    \"StartColumn\": {column},\n    \"EndColumn\": {},\n    \"Match\": {},\n    \"Secret\": {},\n    \"File\": {},\n    \"SymlinkFile\": \"\",\n    \"Commit\": \"\",\n    \"Entropy\": 4.5,\n    \"Author\": \"\",\n    \"Email\": \"\",\n    \"Date\": \"0001-01-01T00:00:00Z\",\n    \"Message\": \"\",\n    \"Tags\": [],\n    \"Line\": {},\n    \"Fingerprint\": {}\n  }}",
        quote(&format!("A stand-in leak: {shown}")),
        column + value.len(),
        quote(shown),
        quote(shown),
        quote(path),
        quote(shown_line),
        quote(&format!(
            "{path}:standin-secret:{line_number}:{}",
            sha256::hex(value.as_bytes())
        )),
    )
}

/// The files of the index and their content, as `git show :path` gives it. As gitleaks does, it
/// runs git in the source of the scan, with the pathspec `.` and the environment it was given: a `GIT_INDEX_FILE` that
/// a git hook gives as a path relative to the work tree is then looked for from the source,
/// where there is no such file, and the index is read as empty.
fn staged(source: &str) -> Vec<(String, String)> {
    let listing = git(
        source,
        &[
            "diff",
            "--cached",
            "--name-only",
            "-z",
            "--diff-filter=d",
            // The pathspec gitleaks gives its own `git diff --staged`: from the git directory,
            // with a work tree known to git, it is the git directory's place in that work tree
            // and holds no staged file.
            "--",
            ".",
        ],
    );
    listing
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(|path| (path.to_owned(), git(source, &["show", &format!(":{path}")])))
        .collect()
}

fn git(source: &str, args: &[&str]) -> String {
    Command::new("git")
        .current_dir(source)
        .args(args)
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
        .unwrap_or_default()
}

/// The files of the working tree, hidden folders left out.
fn working_tree() -> Vec<(String, String)> {
    let mut files = Vec::new();
    collect(Path::new("."), "", &mut files);
    files
}

fn collect(folder: &Path, prefix: &str, files: &mut Vec<(String, String)>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let relative = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => collect(&entry.path(), &relative, files),
            Ok(_) => {
                if let Ok(text) = fs::read_to_string(entry.path()) {
                    files.push((relative, text));
                }
            }
            Err(_) => {}
        }
    }
}

/// The paths of the `paths = ["a", "b"]` lines of a gitleaks configuration.
fn allowed_paths(text: &str) -> Vec<String> {
    text.lines()
        .filter(|line| line.trim_start().starts_with("paths"))
        .flat_map(|line| {
            line.split('"')
                .skip(1)
                .step_by(2)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect()
}

fn quote(text: &str) -> String {
    let mut quoted = String::from("\"");
    for character in text.chars() {
        match character {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            control if control.is_control() => {
                quoted.push_str(&format!("\\u{:04x}", u32::from(control)));
            }
            other => quoted.push(other),
        }
    }
    quoted.push('"');
    quoted
}
