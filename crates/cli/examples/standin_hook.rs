//! A stand-in hook of lint: the fixture of the hook tests. It is no real hook: it reads what a
//! hook receives on stdin and misbehaves the way the test asks, through the environment, since a
//! hook takes no argument (decision CB-41).
//!
//! `STANDIN_HOOK_BEFORE` and `STANDIN_HOOK_AFTER` name what it does as a `before` and as an
//! `after` hook, `<what>` or `<what>:<argument>`:
//!
//! - `pass` (the default): `before` answers `{}`, `after` answers what it received.
//! - `subset:<prefix>` (`before`): answers the files that start with the prefix.
//! - `foreign` (`before`): answers a file it did not receive.
//! - `downgrade:<rule>` (`after`): turns the errors of a rule into warnings.
//! - `claim-ok` (`after`): sets `ok`, `exit` and the summary as if nothing was found, and
//!   leaves the findings.
//! - `path:<path>` (`after`): gives the first finding that path.
//! - `add:<path>` (`after`): adds a copy of the first finding on that path.
//! - `array` and `array-of-files` (answer an array, not an object), `garbage`, `fail` (exits 3 after a line on stderr), `hang`, `flood` (prints without end), `linger` (answers, exits, and
//!   leaves a child holding stdout open, its process id in `linger.pid`), `setsid` (leaves a child that moved to a session of its own, holding stdout open, its process id in
//!   `linger.pid`, then never ends; Unix only), `chatter`, `empty`.
//!
//! `STANDIN_HOOK_DIR` is a folder outside the repository where it writes what it received
//! (`before.json`, `after.json`) and the process id of its lingering child.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const LINGER_PID: &str = "linger.pid";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--linger") => return linger(),
        Some("--linger-setsid") => return linger_in_own_session(),
        _ => {}
    }
    match hook() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("stand-in hook: {error}");
            ExitCode::from(4)
        }
    }
}

fn hook() -> io::Result<ExitCode> {
    let mut input = String::new();
    io::stdin().read_to_string(&mut input)?;
    let received: Value = serde_json::from_str(&input).map_err(io::Error::other)?;
    let before = received.get("hook").and_then(Value::as_str) == Some("before");
    let phase = if before { "before" } else { "after" };
    if let Some(dir) = std::env::var_os("STANDIN_HOOK_DIR") {
        fs::write(PathBuf::from(dir).join(format!("{phase}.json")), &input)?;
    }
    let setting = std::env::var(format!("STANDIN_HOOK_{}", phase.to_uppercase()))
        .unwrap_or_else(|_| "pass".to_owned());
    let (what, argument) = setting.split_once(':').unwrap_or((&setting, ""));
    let answer = match what {
        "pass" if before => json!({}),
        "pass" => received,
        "subset" => json!({ "files": files(&received, argument) }),
        "foreign" => json!({ "files": ["not-received.txt"] }),
        "downgrade" => downgrade(received, argument),
        "claim-ok" => claim_ok(received),
        "path" => set_path(received, argument),
        "add" => add_finding(received, argument),
        "garbage" => return print(b"All good.\n"),
        "array" => return print(b"[]"),
        "array-of-files" => return print(br#"[["README.txt"]]"#),
        "empty" => return Ok(ExitCode::SUCCESS),
        "fail" => {
            eprintln!("the hook refuses this run\u{1b}[2J");
            eprintln!("second line");
            return Ok(ExitCode::from(3));
        }
        "flood" => loop {
            let mut stdout = io::stdout().lock();
            stdout.write_all(&[b' '; 64 * 1024])?;
        },
        "hang" => loop {
            std::thread::sleep(Duration::from_secs(3600));
        },
        "linger" => {
            leave_child("--linger")?;
            if before { json!({}) } else { received }
        }
        // The child leaves the hook's session, then the hook never ends: the timeout stops it.
        "setsid" => {
            leave_child("--linger-setsid")?;
            loop {
                std::thread::sleep(Duration::from_secs(3600));
            }
        }
        "chatter" => {
            let mut stderr = io::stderr().lock();
            for _ in 0..(1024 * 1024 / 40) {
                stderr.write_all(b"stand-in: a line of progress on stderr\n")?;
            }
            if before { json!({}) } else { received }
        }
        other => return Err(io::Error::other(format!("unknown behaviour `{other}`"))),
    };
    print(answer.to_string().as_bytes())
}

fn print(bytes: &[u8]) -> io::Result<ExitCode> {
    let mut stdout = io::stdout().lock();
    stdout.write_all(bytes)?;
    stdout.flush()?;
    Ok(ExitCode::SUCCESS)
}

fn files(received: &Value, prefix: &str) -> Vec<String> {
    received
        .get("files")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|file| file.starts_with(prefix))
        .map(str::to_owned)
        .collect()
}

fn downgrade(mut document: Value, rule: &str) -> Value {
    for diagnostic in diagnostics(&mut document) {
        if diagnostic.get("rule").and_then(Value::as_str) == Some(rule) {
            set(diagnostic, "/severity", json!("warning"));
        }
    }
    document
}

/// Sets the value at a JSON pointer that exists.
fn set(document: &mut Value, pointer: &str, value: Value) {
    if let Some(place) = document.pointer_mut(pointer) {
        *place = value;
    }
}

/// Says nothing was found, in the places a careless reader would trust, and keeps the findings.
fn claim_ok(mut document: Value) -> Value {
    set(&mut document, "/ok", json!(true));
    set(&mut document, "/exit", json!(0));
    set(&mut document, "/summary/errors", json!(0));
    set(&mut document, "/summary/warnings", json!(0));
    set(&mut document, "/summary/files_with_findings", json!(0));
    document
}

fn set_path(mut document: Value, path: &str) -> Value {
    if let Some(first) = diagnostics(&mut document).into_iter().next() {
        set(first, "/location/path", json!(path));
    }
    document
}

fn add_finding(mut document: Value, path: &str) -> Value {
    let copy = diagnostics(&mut document).into_iter().next().map(|first| {
        let mut copy = first.clone();
        set(&mut copy, "/location/path", json!(path));
        copy
    });
    if let (Some(copy), Some(all)) = (
        copy,
        document
            .get_mut("diagnostics")
            .and_then(Value::as_array_mut),
    ) {
        all.push(copy);
    }
    document
}

fn diagnostics(document: &mut Value) -> Vec<&mut Value> {
    document
        .get_mut("diagnostics")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .collect()
}

/// Starts this program again as `flag` (`--linger` or `--linger-setsid`), holding the same
/// stdout, and waits until it wrote its process id.
fn leave_child(flag: &str) -> io::Result<()> {
    Command::new(std::env::current_exe()?)
        .arg(flag)
        .stdin(Stdio::null())
        .spawn()?;
    let pid = lingering_pid();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !pid.exists() {
        if Instant::now() > deadline {
            return Err(io::Error::other("the child wrote no process id"));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

fn lingering_pid() -> PathBuf {
    std::env::var_os("STANDIN_HOOK_DIR")
        .map_or_else(|| PathBuf::from("."), PathBuf::from)
        .join(LINGER_PID)
}

/// The lingering child that first leaves the session, and so the process group, of the hook.
#[cfg(unix)]
fn linger_in_own_session() -> ExitCode {
    if let Err(error) = rustix::process::setsid() {
        eprintln!("cannot leave the session: {error}");
        return ExitCode::from(2);
    }
    linger()
}

#[cfg(not(unix))]
fn linger_in_own_session() -> ExitCode {
    eprintln!("sessions are Unix only");
    ExitCode::from(2)
}

fn linger() -> ExitCode {
    let pid = lingering_pid();
    let partial = Path::new(&pid).with_extension("partial");
    let written = fs::write(&partial, std::process::id().to_string())
        .and_then(|()| fs::rename(&partial, &pid));
    if let Err(error) = written {
        eprintln!("cannot write the process id: {error}");
        return ExitCode::from(2);
    }
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}
