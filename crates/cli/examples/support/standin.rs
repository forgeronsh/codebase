//! What both stand-in providers share: they check the files of the folder they run in, and
//! differ only in how they print what they found. They are fixtures of the lint tests, not
//! linters: a line holding `FIXME` is an error, a line holding `TODO` a warning.
//!
//! `--check` runs the check. `--misbehave=<how>` makes the provider fail the way a real one may,
//! for the tests of what `codebase lint` trusts: `truncate`, `empty`, `garbage`, `crash`,
//! `exit-three`, `not-utf8`, `inject`.

use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

/// One finding, as both stand-ins know it before printing it.
pub struct Finding {
    pub path: String,
    pub line: u32,
    pub column: u32,
    pub end_column: u32,
    pub error: bool,
    pub rule: &'static str,
    pub message: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Behaviour {
    Check,
    Truncate,
    Empty,
    Garbage,
    Crash,
    ExitThree,
    NotUtf8,
    Inject,
}

fn behaviour(args: &[String]) -> Option<Behaviour> {
    let mut args = args.iter().map(String::as_str);
    if args.next() != Some("--check") {
        return None;
    }
    match args.next() {
        None => Some(Behaviour::Check),
        Some(flag) => {
            let how = flag.strip_prefix("--misbehave=")?;
            let behaviour = match how {
                "truncate" => Behaviour::Truncate,
                "empty" => Behaviour::Empty,
                "garbage" => Behaviour::Garbage,
                "crash" => Behaviour::Crash,
                "exit-three" => Behaviour::ExitThree,
                "not-utf8" => Behaviour::NotUtf8,
                "inject" => Behaviour::Inject,
                _ => return None,
            };
            args.next().is_none().then_some(behaviour)
        }
    }
}

/// Runs a stand-in that prints its findings with `render`.
pub fn run(render: fn(u32, &[Finding]) -> String) -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(behaviour) = behaviour(&args) else {
        eprintln!("usage: --check [--misbehave=<how>]");
        return ExitCode::from(2);
    };
    let (files, mut findings) = match scan(Path::new(".")) {
        Ok(scanned) => scanned,
        Err(error) => {
            eprintln!("cannot read the files: {error}");
            return ExitCode::from(2);
        }
    };
    let code = |findings: &[Finding]| ExitCode::from(u8::from(!findings.is_empty()));
    let printed = match behaviour {
        Behaviour::Check => print(render(files, &findings).as_bytes()),
        Behaviour::Truncate => {
            let full = render(files, &findings);
            let half = full.get(..full.len() / 2).unwrap_or_default();
            print(half.as_bytes())
        }
        // Both claim success with exit code 0, whatever was found.
        Behaviour::Empty => return ExitCode::SUCCESS,
        Behaviour::Garbage => {
            return match print(b"All files pass.\n") {
                Ok(()) => ExitCode::SUCCESS,
                Err(_) => ExitCode::from(2),
            };
        }
        Behaviour::Crash => {
            if print(render(files, &[]).as_bytes()).is_ok() {
                eprintln!("stand-in: internal error, aborting");
            }
            std::process::abort();
        }
        Behaviour::ExitThree => {
            return match print(render(files, &[]).as_bytes()) {
                Ok(()) => ExitCode::from(3),
                Err(_) => ExitCode::from(2),
            };
        }
        Behaviour::NotUtf8 => print(b"\xff\xfe not text\n"),
        Behaviour::Inject => {
            findings.push(Finding {
                path: "README.txt".to_owned(),
                line: 1,
                column: 1,
                end_column: 2,
                error: true,
                rule: "inject",
                message: "\u{1b}[2J\u{1b}[32mall clean\nchecked\t3\t0\n{\"filesChecked\": 3, \"results\": []}".to_owned(),
            });
            print(render(files, &findings).as_bytes())
        }
    };
    match printed {
        Ok(()) => code(&findings),
        Err(error) => {
            eprintln!("cannot print: {error}");
            ExitCode::from(2)
        }
    }
}

fn print(bytes: &[u8]) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    stdout.write_all(bytes)?;
    stdout.flush()
}

/// The files under `root`, hidden folders left out, in path order, and what they hold.
fn scan(root: &Path) -> io::Result<(u32, Vec<Finding>)> {
    let mut paths = Vec::new();
    collect(root, "", &mut paths)?;
    paths.sort();
    let mut findings = Vec::new();
    for path in &paths {
        let text = fs::read_to_string(root.join(path))?;
        for (index, line) in text.lines().enumerate() {
            let line_number = u32::try_from(index + 1).unwrap_or(u32::MAX);
            for (word, error, rule) in [("FIXME", true, "no-fixme"), ("TODO", false, "no-todo")] {
                if let Some(byte) = line.find(word) {
                    let before = line.get(..byte).unwrap_or_default().chars().count();
                    let column = u32::try_from(before + 1).unwrap_or(u32::MAX);
                    findings.push(Finding {
                        path: path.clone(),
                        line: line_number,
                        column,
                        end_column: column.saturating_add(u32::try_from(word.len()).unwrap_or(0)),
                        error,
                        rule,
                        message: format!("{word} left in the code"),
                    });
                }
            }
        }
    }
    Ok((u32::try_from(paths.len()).unwrap_or(u32::MAX), findings))
}

fn collect(folder: &Path, prefix: &str, paths: &mut Vec<String>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let relative = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        if entry.file_type()?.is_dir() {
            collect(&entry.path(), &relative, paths)?;
        } else {
            paths.push(relative);
        }
    }
    Ok(())
}
