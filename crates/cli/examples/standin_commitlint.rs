//! A stand-in for commitlint, the fixture of the `codebase commit-msg` tests: it replays the
//! output the test recorded, and keeps what it was given. No Node, no linting.
//!
//! It runs in the folder of the test and reads `COMMITLINT_STANDIN` (the folder of the replay):
//!
//! - `stdout` and `exit`: what it prints and the exit code it gives. Without `exit`, 0.
//! - `stdout-repo-config`: what it prints instead, with exit code 0, when it is not given
//!   `--config=`. That is what real commitlint 21.3.0 does: it then looks for the configuration of
//!   the repository, and the file the test lets it find accepts every message. A run that
//!   names Codebase's configuration never gives that output.
//! - `stdout-for-<slug>` and `exit-for-<slug>`: what it prints and the exit code it gives instead
//!   for the message whose first line, with every character that is not a letter or a digit
//!   changed to `_`, is `<slug>`: a run over several commits whose verdicts differ.
//! - `stderr`: what it prints on stderr, when there is a file.
//! - `mode`: `hang` (never ends), `flood` (prints without end) or `noise` (prints 1 MiB on
//!   stderr before its output).
//! - what it was given, written back for the test: `seen.args` (one argument per line),
//!   `seen.cwd`, and the content of the files that `--config=`, `--format=` and `--edit=` name, as
//!   `seen.config`, `seen.formatter` and `seen.message` (the last one), and every message it was
//!   given, in order, each after a line `---`, as `seen.messages`.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

fn main() -> ExitCode {
    let Some(folder) = std::env::var_os("COMMITLINT_STANDIN").map(PathBuf::from) else {
        eprintln!("stand-in: COMMITLINT_STANDIN names no folder");
        return ExitCode::from(2);
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |flag: &str| {
        args.iter()
            .find_map(|arg| arg.strip_prefix(flag))
            .map(str::to_owned)
    };
    let seen = |name: &str, bytes: &[u8]| {
        if let Err(error) = fs::write(folder.join(name), bytes) {
            eprintln!("stand-in: cannot write {name}: {error}");
        }
    };
    seen("seen.args", args.join("\n").as_bytes());
    seen(
        "seen.cwd",
        std::env::current_dir()
            .unwrap_or_default()
            .to_string_lossy()
            .as_bytes(),
    );
    for (flag, name) in [
        ("--config=", "seen.config"),
        ("--format=", "seen.formatter"),
        ("--edit=", "seen.message"),
    ] {
        if let Some(path) = value(flag) {
            seen(name, &fs::read(path).unwrap_or_default());
        }
    }
    let message = value("--edit=")
        .and_then(|path| fs::read_to_string(path).ok())
        .unwrap_or_default();
    if let Ok(mut log) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join("seen.messages"))
        && let Err(error) = writeln!(log, "---\n{message}")
    {
        eprintln!("stand-in: cannot write seen.messages: {error}");
    }
    let slug: String = message
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let mode = fs::read_to_string(folder.join("mode")).unwrap_or_default();
    match mode.trim() {
        "hang" => loop {
            std::thread::sleep(Duration::from_secs(3600));
        },
        "flood" => {
            let line = [b'x'; 4096];
            let mut stdout = io::stdout().lock();
            while stdout.write_all(&line).is_ok() {}
            return ExitCode::from(2);
        }
        "noise" => {
            let line = b"stand-in: a line on stderr\n";
            let mut stderr = io::stderr().lock();
            for _ in 0..(1024 * 1024 / line.len()) {
                if stderr.write_all(line).is_err() {
                    break;
                }
            }
        }
        _ => {}
    }
    if let Ok(text) = fs::read(folder.join("stderr")) {
        eprint!("{}", String::from_utf8_lossy(&text));
    }
    if value("--config=").is_none() {
        return print(&folder.join("stdout-repo-config"), 0);
    }
    let (stdout, exit) = if folder.join(format!("stdout-for-{slug}")).exists() {
        (format!("stdout-for-{slug}"), format!("exit-for-{slug}"))
    } else {
        ("stdout".to_owned(), "exit".to_owned())
    };
    let exit = fs::read_to_string(folder.join(exit))
        .ok()
        .and_then(|text| text.trim().parse::<u8>().ok())
        .unwrap_or(0);
    print(&folder.join(stdout), exit)
}

fn print(path: &Path, exit: u8) -> ExitCode {
    let bytes = fs::read(path).unwrap_or_default();
    let mut stdout = io::stdout().lock();
    if stdout
        .write_all(&bytes)
        .and_then(|()| stdout.flush())
        .is_err()
    {
        return ExitCode::from(2);
    }
    ExitCode::from(exit)
}
