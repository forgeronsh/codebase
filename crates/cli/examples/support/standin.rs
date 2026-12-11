//! What both stand-in providers share: they check the files of the folder they run in, and
//! differ only in how they print what they found. They are fixtures of the lint tests, not
//! linters: a line holding `FIXME` is an error, a line holding `TODO` a warning.
//!
//! `--check` runs the check. `--misbehave=<how>` makes the provider fail the way a real one may,
//! for the tests of what `codebase lint` trusts: `truncate`, `empty`, `garbage`, `crash`,
//! `exit-three`, `not-utf8`, `inject`, and for the limits of a run: `hang` never ends, `flood`
//! prints without end, `linger` prints its result and exits but leaves a child of its own that
//! holds stdout open (its process id in `.linger.pid`), `escape` leaves such a child in its
//! process group, then moves itself into the group of its parent and never ends (its own process
//! id in `.escape.pid`; Unix only), `setsid` leaves a lingering child that moved to a session of
//! its own, out of reach of the group (its process id in `.linger.pid`; Unix only) and never
//! ends, `chatter` prints 1 MiB on stderr before its result. `--linger` is the lingering child,
//! `--linger-setsid` the one that leaves its session.

use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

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
    Hang,
    Flood,
    Linger,
    Escape,
    Setsid,
    Chatter,
}

/// Where the lingering child writes its process id, in the folder the stand-in runs in.
const LINGER_PID: &str = ".linger.pid";

/// Where `escape` writes its own process id, once it left its group.
const ESCAPE_PID: &str = ".escape.pid";

/// What `chatter` prints on stderr: past what a run keeps of it, and past a pipe's buffer.
const CHATTER_BYTES: usize = 1024 * 1024;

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
                "hang" => Behaviour::Hang,
                "flood" => Behaviour::Flood,
                "linger" => Behaviour::Linger,
                "escape" => Behaviour::Escape,
                "setsid" => Behaviour::Setsid,
                "chatter" => Behaviour::Chatter,
                _ => return None,
            };
            args.next().is_none().then_some(behaviour)
        }
    }
}

/// Runs a stand-in that prints its findings with `render`.
pub fn run(render: fn(u32, &[Finding]) -> String) -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--linger") => return linger(),
        Some("--linger-setsid") => return linger_in_own_session(),
        _ => {}
    }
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
        Behaviour::Hang => sleep_forever(),
        Behaviour::Flood => {
            let line = render(files, &findings);
            loop {
                if let Err(error) = print(line.as_bytes()) {
                    eprintln!("cannot print: {error}");
                    return ExitCode::from(2);
                }
            }
        }
        Behaviour::Linger => match spawn_lingering_child("--linger") {
            Ok(()) => print(render(files, &findings).as_bytes()),
            Err(error) => {
                eprintln!("cannot leave a child: {error}");
                return ExitCode::from(2);
            }
        },
        Behaviour::Escape => {
            let escaped = spawn_lingering_child("--linger").and_then(|()| escape());
            if let Err(error) = escaped {
                eprintln!("cannot escape: {error}");
                return ExitCode::from(2);
            }
            sleep_forever()
        }
        Behaviour::Setsid => {
            if let Err(error) = spawn_lingering_child("--linger-setsid") {
                eprintln!("cannot leave a child: {error}");
                return ExitCode::from(2);
            }
            sleep_forever()
        }
        Behaviour::Chatter => {
            let line = b"stand-in: a line of progress on stderr\n";
            let mut stderr = io::stderr().lock();
            let mut written = 0;
            while written < CHATTER_BYTES {
                // Stderr closed under it: nowhere left to say so but the exit code.
                if stderr.write_all(line).is_err() {
                    return ExitCode::from(2);
                }
                written += line.len();
            }
            drop(stderr);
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

fn sleep_forever() -> ! {
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

/// Starts this program again as `flag` (`--linger` or `--linger-setsid`), holding the same
/// stdout, and waits until it wrote its process id, so that a test always finds it.
fn spawn_lingering_child(flag: &str) -> io::Result<()> {
    Command::new(std::env::current_exe()?)
        .arg(flag)
        .stdin(Stdio::null())
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while !Path::new(LINGER_PID).exists() {
        if Instant::now() > deadline {
            return Err(io::Error::other("the child wrote no process id"));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

/// The lingering child: writes its process id, then sleeps with the stdout it inherited open.
fn linger() -> ExitCode {
    let partial = format!("{LINGER_PID}.partial");
    let written = fs::write(&partial, std::process::id().to_string())
        .and_then(|()| fs::rename(&partial, LINGER_PID));
    if let Err(error) = written {
        eprintln!("cannot write the process id: {error}");
        return ExitCode::from(2);
    }
    sleep_forever()
}

/// The lingering child that first leaves the session, and so the process group, of the stand-in:
/// nothing that stops a group reaches it, and when the stand-in ends it has no parent left.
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

/// Moves this process into the process group of its parent, leaving its own group to the child
/// it started, then writes its process id.
#[cfg(unix)]
fn escape() -> io::Result<()> {
    use rustix::process::{getpgid, getppid, setpgid};
    let parent = getppid().ok_or_else(|| io::Error::other("no parent"))?;
    let group = getpgid(Some(parent))?;
    setpgid(None, Some(group))?;
    let partial = format!("{ESCAPE_PID}.partial");
    fs::write(&partial, std::process::id().to_string())?;
    fs::rename(&partial, ESCAPE_PID)
}

#[cfg(not(unix))]
fn escape() -> io::Result<()> {
    Err(io::Error::other("process groups are Unix only"))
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
