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
//!   file that is not staged. With `--log-opts=<revisions>` it reads the lines each commit of
//!   `git rev-list <revisions>` adds (`git log -p -U0 -n 1`, run as gitleaks runs it), and a leak names its commit, as gitleaks'
//!   does. As `git log -p` does, it shows a merge commit no diff, unless `--remerge-diff` is among
//!   the revisions: then it shows what the merge changed against git's own automatic merge, and,
//!   as gitleaks does with it, it names a file that holds a conflict `b/<path>`; `STANDIN_MODE=all-commits` makes it a scanner that reads every commit anyway, to see
//!   what Codebase does with a report that names a commit outside the scope;
//! - the configuration: `--config` first, else the `.gitleaks.toml` of the folder it runs in,
//!   whose `paths = ["..."]` allowlist excludes files, as gitleaks' does;
//! - the ignore files: the `.gitleaksignore` of the folder named by `--gitleaks-ignore-path` (or the
//!   file itself), and the one of the scan's source, the last argument when it is not an option
//!   (else the folder it runs in), each line `path:rule:line` (`commit:path:rule:line` for a leak of
//!   a commit) hiding a leak, as gitleaks 8.30.1 reads both whatever it is told;
//! - `gitleaks:allow` on a line, unless `--ignore-gitleaks-allow` is given;
//! - redaction: with `--redact` or `--redact=100` the value fields print `REDACTED`, unless
//!   `STANDIN_UNREDACTED` is set, which prints the value whatever it was told.
//!
//! What it does to be hostile, in the fields and the places a scanner could put the value:
//! when unredacted, `Secret`, `Match`, `Line` and `Description` hold it; `Fingerprint` holds the
//! sha256 of it in hex, and `STANDIN_MODE=chatty` also prints it on stderr. `STANDIN_MODE=fail`
//! prints it on stderr and exits 3, as a scanner that crashed; `STANDIN_MODE=crash` exits 1 with
//! nothing on stdout and nothing on stderr, the same code as "found something", and
//! `STANDIN_MODE=empty-exit-1` exits 1 with a report that holds no finding, and
//! `STANDIN_MODE=hang` sleeps two minutes, `STANDIN_MODE=garbage` exits 0 and prints text that is not a report. `STANDIN_RECORD`, a file the
//! test names, receives the arguments it got, one per line, then `--- config`, then the text of
//! the configuration file it was given, then `--- ignore`, then the text of the file named by
//! `--gitleaks-ignore-path` (`(none)` without it). In a history, `Fingerprint` starts with the
//! commit, as gitleaks' does.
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
    // A scanner that reads its behaviour from `GITLEAKS_*` fails when it is given any.
    if let Some((name, _)) = std::env::vars().find(|(name, _)| name.starts_with("GITLEAKS_")) {
        eprintln!("stand-in: {name} reached the scanner");
        return ExitCode::from(3);
    }
    if mode == "slow" {
        // Ends normally after a pause: a limit that is too low would stop it.
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    if mode == "hang" {
        // A scanner that does not end: the run is stopped from outside while it waits.
        std::thread::sleep(std::time::Duration::from_secs(120));
        return ExitCode::from(0);
    }
    if mode == "fail" {
        eprintln!("fatal: cannot scan: {value}");
        return ExitCode::from(3);
    }
    if mode == "crash" {
        return ExitCode::from(1);
    }
    if mode == "empty-exit-1" {
        println!("[]");
        return ExitCode::from(1);
    }
    if mode == "garbage" {
        println!("not a report: {value}");
        return ExitCode::from(0);
    }
    let revisions = args
        .iter()
        .find_map(|arg| arg.strip_prefix("--log-opts="))
        .map(str::to_owned);
    let staged_scope = args.iter().any(|arg| arg == "--staged");
    if args.first().map(String::as_str) != Some("git") || staged_scope == revisions.is_some() {
        eprintln!("stand-in: only `git --staged` and `git --log-opts=<revisions>` are known");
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
    let sources = match &revisions {
        Some(revisions) => commits(revisions, mode == "all-commits"),
        None if mode == "working-tree" => whole(working_tree()),
        None => whole(staged(source(&args))),
    };
    let mut leaks = Vec::new();
    if !value.is_empty() {
        for source in sources {
            let path = &source.path;
            if excluded.contains(path) {
                continue;
            }
            for (number, line) in &source.lines {
                let place = format!("{path}:standin-secret:{number}");
                let fingerprint = if source.commit.is_empty() {
                    place
                } else {
                    format!("{}:{place}", source.commit)
                };
                if hidden.contains(&fingerprint) {
                    continue;
                }
                if line.contains(&value) && !(allow_comments && line.contains("gitleaks:allow")) {
                    leaks.push(leak(&source, *number, line, &value, redacted));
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

/// The lines of one file, as a scan reads them: all of a staged file, those a commit adds.
struct Source {
    /// The commit, empty for a file of the index or the working tree.
    commit: String,
    path: String,
    /// Each line with its number in the file.
    lines: Vec<(usize, String)>,
}

fn whole(files: Vec<(String, String)>) -> Vec<Source> {
    files
        .into_iter()
        .map(|(path, text)| Source {
            commit: String::new(),
            path,
            lines: text
                .lines()
                .enumerate()
                .map(|(index, line)| (index + 1, line.to_owned()))
                .collect(),
        })
        .collect()
}

/// The lines added by the commits of `git rev-list <revisions>` (every commit with
/// `everything`), as `git log -p -U0 <revisions>` shows them to gitleaks: a merge shows nothing,
/// or with `--remerge-diff` what it changed against git's automatic merge.
fn commits(revisions: &str, everything: bool) -> Vec<Source> {
    let remerge = revisions.split(' ').any(|word| word == "--remerge-diff");
    let spec: Vec<&str> = revisions
        .split(' ')
        .filter(|word| *word != "--remerge-diff")
        .collect();
    let list = if everything {
        git(".", &["rev-list", "--all"])
    } else {
        git(".", &[&["rev-list"], spec.as_slice()].concat())
    };
    let mut sources = Vec::new();
    for commit in list.lines() {
        let merge = !git(".", &["rev-list", "--no-walk", "--min-parents=2", commit]).is_empty();
        if merge && !remerge {
            continue;
        }
        // As gitleaks runs it: `git log -p -U0`, with the configuration and the environment it
        // is given, and no option of its own for the colour or an external diff.
        let diff = git(
            ".",
            &[
                "-c",
                "core.quotepath=off",
                "log",
                "-p",
                "-U0",
                "-n",
                "1",
                "--format=",
                if merge {
                    "--remerge-diff"
                } else {
                    "--no-merges"
                },
                commit,
            ],
        );
        let mut path: Option<String> = None;
        let mut conflict = false;
        let mut next = 0;
        let mut in_hunk = false;
        let mut found: Vec<Source> = Vec::new();
        for line in diff.lines() {
            if line.starts_with("diff --git") {
                in_hunk = false;
                conflict = false;
            } else if !in_hunk && line.starts_with("remerge CONFLICT") {
                conflict = true;
            } else if !in_hunk && line.starts_with("+++ ") {
                path = line.strip_prefix("+++ b/").map(|name| {
                    if conflict {
                        format!("b/{name}")
                    } else {
                        name.to_owned()
                    }
                });
            } else if line.starts_with("@@") {
                in_hunk = true;
                next = line
                    .split_whitespace()
                    .nth(2)
                    .and_then(|part| part.trim_start_matches('+').split(',').next())
                    .and_then(|start| start.parse().ok())
                    .unwrap_or(1);
            } else if let (true, Some(added), Some(path)) =
                (in_hunk, line.strip_prefix('+'), path.as_ref())
            {
                if found.last().is_none_or(|last| last.path != *path) {
                    found.push(Source {
                        commit: commit.to_owned(),
                        path: path.clone(),
                        lines: Vec::new(),
                    });
                }
                if let Some(last) = found.last_mut() {
                    last.lines.push((next, added.to_owned()));
                }
                next += 1;
            }
        }
        sources.extend(found);
    }
    sources
}

/// The record of one leak, with every field gitleaks 8.30.1 prints.
fn leak(source: &Source, line_number: usize, line: &str, value: &str, redacted: bool) -> String {
    let path = source.path.as_str();
    let commit = source.commit.as_str();
    let fingerprint_start = if commit.is_empty() {
        path.to_owned()
    } else {
        format!("{commit}:{path}")
    };
    let shown = if redacted { "REDACTED" } else { value };
    let column = line.find(value).map_or(1, |byte| byte + 1);
    let shown_line = if redacted { "REDACTED" } else { line };
    format!(
        "  {{\n    \"RuleID\": \"standin-secret\",\n    \"Description\": {},\n    \"StartLine\": {line_number},\n    \"EndLine\": {line_number},\n    \"StartColumn\": {column},\n    \"EndColumn\": {},\n    \"Match\": {},\n    \"Secret\": {},\n    \"File\": {},\n    \"SymlinkFile\": \"\",\n    \"Commit\": {},\n    \"Entropy\": 4.5,\n    \"Author\": \"\",\n    \"Email\": \"\",\n    \"Date\": \"0001-01-01T00:00:00Z\",\n    \"Message\": \"\",\n    \"Tags\": [],\n    \"Line\": {},\n    \"Fingerprint\": {}\n  }}",
        quote(&format!("A stand-in leak: {shown}")),
        column + value.len(),
        quote(shown),
        quote(shown),
        quote(path),
        quote(commit),
        quote(shown_line),
        quote(&format!(
            "{fingerprint_start}:standin-secret:{line_number}:{}",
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

/// What git prints on stdout. What it prints on stderr is printed on the stand-in's, as gitleaks
/// logs it as an error, and the scan goes on as gitleaks' does.
fn git(source: &str, args: &[&str]) -> String {
    Command::new("git")
        .current_dir(source)
        .args(args)
        .output()
        .map(|output| {
            if !output.stderr.is_empty() {
                eprint!("ERR [git] {}", String::from_utf8_lossy(&output.stderr));
            }
            String::from_utf8_lossy(&output.stdout).into_owned()
        })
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
