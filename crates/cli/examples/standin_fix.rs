//! A stand-in linter that can fix, the fixture of the tests of `codebase lint --fix`. It is no
//! real tool. It looks for three words in the text files it is given (or, with no file after
//! `--`, in every file under the current folder, as a workspace tool does):
//!
//! - `SAFE`: a finding of the rule `safe`; the fix turns it into `fixed`;
//! - `UNSAFE`: a finding of the rule `unsafe`; the fix turns it into `risky` only with the
//!   argument `--unsafe`, the tool's own opt-in to its unsafe level;
//! - `STEP2`: a finding of the rule `steps`; one pass of the fix turns `STEP2` into `STEP1`, and
//!   the next one `STEP1` into `done`, as a tool whose first pass uncovers what a second removes.
//!
//! `--check [--] [files]` prints the findings as `codebase-lines`; `--fix [--unsafe] [--]
//! [files]` rewrites the files. The environment variable `STANDIN_TOUCH`, when set, names a file
//! the fix also writes, whatever it was given: a tool that reaches beyond its files; `STANDIN_REPLACE`
//! names a link it replaces with a file.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let fix = args.iter().any(|arg| arg == "--fix");
    let unsafe_level = args.iter().any(|arg| arg == "--unsafe");
    let files = match args.iter().position(|arg| arg == "--") {
        Some(at) => args.get(at + 1..).unwrap_or_default().to_vec(),
        None => Vec::new(),
    };
    let result = if fix {
        run_fix(&files, unsafe_level)
    } else {
        run_check(&files)
    };
    match result {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("standin_fix: {error}");
            ExitCode::from(3)
        }
    }
}

/// The files to look at: those given, or every file under the current folder.
fn targets(files: &[String]) -> io::Result<Vec<String>> {
    if !files.is_empty() {
        return Ok(files.to_vec());
    }
    let mut found = Vec::new();
    walk(Path::new("."), &mut found)?;
    found.sort();
    Ok(found)
}

fn walk(folder: &Path, found: &mut Vec<String>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let path: PathBuf = entry?.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name == ".git" || name == ".codebase" {
            continue;
        }
        if path.is_dir() {
            walk(&path, found)?;
        } else if let Some(text) = path.to_str() {
            // Paths use `/`, as Codebase reads them, on every system.
            let text = text.replace('\\', "/");
            found.push(text.trim_start_matches("./").to_owned());
        }
    }
    Ok(())
}

fn run_check(files: &[String]) -> io::Result<u8> {
    let files = targets(files)?;
    let mut lines = String::new();
    let mut count = 0_u32;
    for file in &files {
        let Ok(text) = fs::read_to_string(file) else {
            continue;
        };
        for (number, line) in text.lines().enumerate() {
            for (word, rule) in [("UNSAFE", "unsafe"), ("SAFE", "safe"), ("STEP2", "steps")] {
                let found = line.matches(word).count();
                // `SAFE` is inside `UNSAFE`: count it only where it stands alone.
                let alone = if word == "SAFE" {
                    line.matches(word).count() - line.matches("UNSAFE").count()
                } else {
                    found
                };
                for _ in 0..alone {
                    count += 1;
                    lines.push_str(&format!(
                        "finding\t{file}\t{}\t1\t-\terror\t{rule}\tthe word {word}\n",
                        number + 1
                    ));
                }
            }
        }
    }
    println!("{lines}checked\t{}\t{count}", files.len());
    Ok(u8::from(count > 0))
}

fn run_fix(files: &[String], unsafe_level: bool) -> io::Result<u8> {
    for file in targets(files)? {
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        // `UNSAFE` holds `SAFE`: it is set aside first.
        let mut fixed = text.replace("UNSAFE", "\u{1}").replace("SAFE", "fixed");
        fixed = if unsafe_level {
            fixed.replace('\u{1}', "risky")
        } else {
            fixed.replace('\u{1}', "UNSAFE")
        };
        fixed = if fixed.contains("STEP2") {
            fixed.replace("STEP2", "STEP1")
        } else {
            fixed.replace("STEP1", "done")
        };
        if fixed != text {
            fs::write(&file, fixed)?;
        }
    }
    if let Ok(touched) = std::env::var("STANDIN_TOUCH") {
        fs::write(touched, "touched by the fix\n")?;
    }
    // A tool that replaces a link with a file of its own: the link is removed, never followed.
    if let Ok(replaced) = std::env::var("STANDIN_REPLACE") {
        fs::remove_file(&replaced)?;
        fs::write(replaced, "replaced by the fix\n")?;
    }
    Ok(0)
}
