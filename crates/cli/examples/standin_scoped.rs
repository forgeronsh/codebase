//! A stand-in provider of lint with a tool scope, the fixture of the tests of several providers
//! in one run. It prints the `codebase-lines` dialect, and is not a linter.
//!
//! `--check --workspace` checks every `.rs` file under the folder it runs in and takes no file
//! list, as `cargo clippy --workspace` does: one warning per file. `--check --files -- <file>...`
//! checks the files it is given, as oxlint does: one error per file.
//!
//! Each run appends one line to the file named by `STANDIN_LOG`: the mode, then the files it
//! received, tab-separated, so that a test counts the runs and reads what each got.
//! `STANDIN_STRAY_WORKSPACE` and `STANDIN_STRAY_FILES` name, comma-separated, files on which that
//! mode also reports a finding, whether or not they were routed to it: a provider's output is not
//! to be trusted. `STANDIN_CRASH=workspace` or `files` makes that mode abort,
//! `STANDIN_EXIT_THREE` makes it exit with code 3 after printing its result, and `STANDIN_HANG`
//! makes it never end (for the timeout).

use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Workspace,
    Files,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::Workspace => "workspace",
            Self::Files => "files",
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((mode, files)) = parse(&args) else {
        eprintln!("usage: --check --workspace | --check --files -- <file>...");
        return ExitCode::from(2);
    };
    match run(mode, &files) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("stand-in: {error}");
            ExitCode::from(2)
        }
    }
}

fn parse(args: &[String]) -> Option<(Mode, Vec<String>)> {
    let rest = args.strip_prefix(&["--check".to_owned()])?;
    match rest {
        [flag] if flag == "--workspace" => Some((Mode::Workspace, Vec::new())),
        [flag, end, files @ ..] if flag == "--files" && end == "--" => {
            Some((Mode::Files, files.to_vec()))
        }
        _ => None,
    }
}

fn run(mode: Mode, files: &[String]) -> io::Result<ExitCode> {
    if let Some(log) = std::env::var_os("STANDIN_LOG") {
        let mut line = mode.name().to_owned();
        for file in files {
            line.push('\t');
            line.push_str(file);
        }
        line.push('\n');
        let mut log = fs::OpenOptions::new().create(true).append(true).open(log)?;
        log.write_all(line.as_bytes())?;
    }
    if std::env::var("STANDIN_CRASH").is_ok_and(|crash| crash == mode.name()) {
        eprintln!("stand-in: internal error, aborting");
        std::process::abort();
    }
    if std::env::var("STANDIN_HANG").is_ok_and(|hang| hang == mode.name()) {
        loop {
            std::thread::sleep(std::time::Duration::from_secs(60));
        }
    }
    let (checked, severity, rule) = match mode {
        Mode::Workspace => {
            let mut found = Vec::new();
            collect(Path::new("."), "", &mut found)?;
            found.sort();
            (found, "warning", "workspace-rule")
        }
        Mode::Files => (files.to_vec(), "error", "file-rule"),
    };
    let strays =
        std::env::var(format!("STANDIN_STRAY_{}", mode.name().to_uppercase())).unwrap_or_default();
    let mut text = String::new();
    let mut count = 0;
    for path in &checked {
        text.push_str(&format!(
            "finding\t{path}\t1\t1\t2\t{severity}\t{rule}\tchecked by the {} stand-in\n",
            mode.name()
        ));
        count += 1;
    }
    for path in strays.split(',').filter(|path| !path.is_empty()) {
        text.push_str(&format!(
            "finding\t{path}\t1\t1\t2\terror\tstray\tnot a file this run was asked about\n"
        ));
        count += 1;
    }
    text.push_str(&format!("checked\t{}\t{count}\n", checked.len()));
    io::stdout().lock().write_all(text.as_bytes())?;
    if std::env::var("STANDIN_EXIT_THREE").is_ok_and(|exit| exit == mode.name()) {
        return Ok(ExitCode::from(3));
    }
    Ok(ExitCode::from(u8::from(count > 0)))
}

/// The `.rs` files under `folder`, hidden folders and `target` left out.
fn collect(folder: &Path, prefix: &str, found: &mut Vec<String>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name == "target" || name == "node_modules" {
            continue;
        }
        let relative = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        if entry.file_type()?.is_dir() {
            collect(&entry.path(), &relative, found)?;
        } else if name.ends_with(".rs") {
            found.push(relative);
        }
    }
    Ok(())
}
