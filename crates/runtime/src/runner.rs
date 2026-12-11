//! Running an external process under a timeout and an output limit: the one way the CLI runs a
//! provider, and the hooks after it (decision CB-41, point 5).
//!
//! On Unix the process starts in a process group of its own, and the whole group is stopped
//! when the run ends, whatever the end: a child it left behind holding stdout open neither
//! blocks the run nor outlives it. On Linux a process that left the group is stopped too, as an
//! orphan of Codebase, a child subreaper (decision CB-68). On Windows only the direct child is
//! stopped; a run still returns at its timeout, since nothing waits for the pipes past it.

use std::io::{self, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::interrupt;

#[cfg(target_os = "linux")]
mod orphans;

/// Where a process that left the run's group is not looked for: the group stop is all there is.
#[cfg(not(target_os = "linux"))]
mod orphans {
    use std::io;
    use std::process::{Child, Command};

    pub fn mark() {}
    pub fn spawn(command: &mut Command) -> io::Result<Child> {
        command.spawn()
    }
    pub fn untrack(_pid: u32) {}
    pub fn stop() {}
}

/// How often the run looks whether the process exited.
const POLL: Duration = Duration::from_millis(10);

/// The most bytes of stderr kept: enough for the lines an error repeats. The rest is read and
/// dropped, so that a process that writes much there does not block on a full pipe.
const STDERR_KEPT: usize = 64 * 1024;

/// The size of one read from a pipe.
const CHUNK: usize = 64 * 1024;

/// The limits of one run.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// How long the run may take.
    pub timeout: Duration,
    /// The most bytes the process may print on stdout.
    pub output_bytes: usize,
}

/// A run that ended within its limits.
#[derive(Debug)]
pub struct Finished {
    /// The exit code, or `None` when a signal ended the process.
    pub code: Option<i32>,
    /// All it printed on stdout.
    pub stdout: Vec<u8>,
    /// The start of what it printed on stderr.
    pub stderr: Vec<u8>,
}

/// Why a run gives nothing.
#[derive(Debug, thiserror::Error)]
pub enum RunError {
    /// The process could not be started.
    #[error("cannot be started: {0}")]
    Start(io::Error),
    /// The run passed its timeout; `exited` when the process had exited but something it
    /// started still held its output open.
    #[error("did not end within the timeout")]
    TimedOut {
        /// Whether the process itself had exited.
        exited: bool,
    },
    /// The process printed more than the output limit on stdout.
    #[error("printed more than the output limit")]
    OutputLimit,
    /// Its output or its end could not be read.
    #[error("cannot be followed: {0}")]
    Io(io::Error),
    /// The process running Codebase was interrupted, and the run was stopped for it
    /// ([`crate::interrupt`]).
    #[error("was stopped: Codebase was interrupted")]
    Interrupted,
}

/// What a pipe gave, up to a limit.
#[derive(Debug)]
pub struct Bounded {
    /// The bytes read, never more than the limit.
    pub bytes: Vec<u8>,
    /// Whether the pipe held more than the limit; reading stopped there.
    pub over: bool,
}

enum Event {
    Stdout(io::Result<Bounded>),
    Stderr(io::Result<Bounded>),
}

/// Runs `command` with no stdin, and reads its stdout and stderr until it exits and both
/// close, within `limits`. Every outcome stops the process, and on Unix its whole group,
/// before returning.
///
/// # Errors
///
/// A [`RunError`] when the process cannot start, passes a limit, or cannot be followed.
pub fn run(command: Command, limits: Limits) -> Result<Finished, RunError> {
    run_with_input(command, None, limits)
}

/// Like [`run`], with `input` on the process's stdin when there is some: it is written, then
/// stdin is closed. A process that reads none of it, or exits first, is not an error, and one
/// that never reads cannot block the run: the write is on a thread nothing waits for.
///
/// # Errors
///
/// A [`RunError`] when the process cannot start, passes a limit, or cannot be followed.
pub fn run_with_input(
    mut command: Command,
    input: Option<Vec<u8>>,
    limits: Limits,
) -> Result<Finished, RunError> {
    command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    if interrupt::requested() {
        return Err(RunError::Interrupted);
    }
    orphans::mark();
    let started = Instant::now();
    let mut child = orphans::spawn(&mut command).map_err(RunError::Start)?;
    let result = feed(&mut child, input).and_then(|()| follow(&mut child, started, limits));
    stop(&mut child);
    let waited = child.wait();
    orphans::untrack(child.id());
    // What the process left running outside its group became ours when its parent ended.
    orphans::stop();
    let code = waited.map_err(RunError::Io)?.code();
    let (stdout, stderr) = result?;
    Ok(Finished {
        code,
        stdout,
        stderr,
    })
}

/// Writes `input` to the process's stdin on a thread of its own, then closes it.
fn feed(child: &mut Child, input: Option<Vec<u8>>) -> Result<(), RunError> {
    let (Some(mut stdin), Some(input)) = (child.stdin.take(), input) else {
        return Ok(());
    };
    background(move || {
        if stdin.write_all(&input).is_err() {
            // The process exited, or closed its stdin, before it read everything: the write
            // fails, which says nothing about the run.
        }
        true
    })
}

/// Reads both pipes and watches the process until it exited and both pipes closed, a limit
/// is passed, or something cannot be read. Never reaps the process: [`stop`] needs its group.
fn follow(
    child: &mut Child,
    started: Instant,
    limits: Limits,
) -> Result<(Vec<u8>, Vec<u8>), RunError> {
    let (sender, events) = mpsc::channel();
    if let Some(pipe) = child.stdout.take() {
        let sender = sender.clone();
        background(move || {
            // A closed receiver means the run already ended: nothing waits for this.
            sender
                .send(Event::Stdout(read_bounded(pipe, limits.output_bytes)))
                .is_ok()
        })?;
    }
    if let Some(pipe) = child.stderr.take() {
        let sender = sender.clone();
        background(move || {
            sender
                .send(Event::Stderr(read_kept(pipe, STDERR_KEPT)))
                .is_ok()
        })?;
    }
    let deadline = started + limits.timeout;
    let mut stdout = None;
    let mut stderr = None;
    let mut exited = false;
    loop {
        if !exited {
            exited = has_exited(child).map_err(RunError::Io)?;
        }
        if exited && let (Some(_), Some(_)) = (&stdout, &stderr) {
            return Ok((stdout.unwrap_or_default(), stderr.unwrap_or_default()));
        }
        if interrupt::requested() {
            return Err(RunError::Interrupted);
        }
        let now = Instant::now();
        let Some(left) = deadline
            .checked_duration_since(now)
            .filter(|left| !left.is_zero())
        else {
            return Err(RunError::TimedOut { exited });
        };
        match events.recv_timeout(left.min(POLL)) {
            Ok(Event::Stdout(read)) => {
                let read = read.map_err(RunError::Io)?;
                if read.over {
                    return Err(RunError::OutputLimit);
                }
                stdout = Some(read.bytes);
            }
            Ok(Event::Stderr(read)) => stderr = Some(read.map_err(RunError::Io)?.bytes),
            // `sender` lives until the end of this function, so the channel never disconnects.
            Err(mpsc::RecvTimeoutError::Timeout | mpsc::RecvTimeoutError::Disconnected) => {}
        }
    }
}

/// Starts a thread that reads or writes a pipe. It is never joined: a pipe that a lingering process
/// holds open on Windows would block the join past the timeout.
fn background(work: impl FnOnce() -> bool + Send + 'static) -> Result<(), RunError> {
    std::thread::Builder::new()
        .spawn(work)
        .map(drop)
        .map_err(RunError::Io)
}

/// Reads up to `limit` bytes. Never holds more, nor reserves more: a reader without end costs
/// `limit` bytes and returns.
pub fn read_bounded(mut reader: impl Read, limit: usize) -> io::Result<Bounded> {
    let mut bytes = Vec::new();
    let mut chunk = vec![0; CHUNK];
    loop {
        let read = match reader.read(&mut chunk) {
            Ok(0) => return Ok(Bounded { bytes, over: false }),
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        let room = limit.saturating_sub(bytes.len());
        let take = read.min(room);
        if bytes.capacity() - bytes.len() < take {
            let wanted = bytes
                .capacity()
                .saturating_mul(2)
                .max(bytes.len() + take)
                .min(limit);
            bytes.reserve_exact(wanted - bytes.len());
        }
        bytes.extend_from_slice(chunk.get(..take).unwrap_or_default());
        if read > room {
            return Ok(Bounded { bytes, over: true });
        }
    }
}

/// Reads to the end, keeping the first `kept` bytes.
fn read_kept(mut reader: impl Read, kept: usize) -> io::Result<Bounded> {
    let read = read_bounded(&mut reader, kept)?;
    if read.over {
        io::copy(&mut reader, &mut io::sink())?;
    }
    Ok(read)
}

/// Whether the process exited. On Unix it is left a zombie, so that its process id, and the
/// id of its group, cannot be taken by another process before [`stop`].
#[cfg(unix)]
fn has_exited(child: &Child) -> io::Result<bool> {
    use rustix::process::{Pid, WaitId, WaitIdOptions, waitid};
    let pid = Pid::from_child(child);
    let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
    waitid(WaitId::Pid(pid), options)
        .map(|status| status.is_some())
        .map_err(io::Error::from)
}

#[cfg(not(unix))]
fn has_exited(child: &mut Child) -> io::Result<bool> {
    child.try_wait().map(|status| status.is_some())
}

/// Stops the process and, on Unix, every process of its group. Neither may have run still.
#[cfg(unix)]
fn stop(child: &mut Child) {
    use rustix::process::{Pid, Signal, kill_process_group};
    // The group is the process's own (`process_group(0)`), and the process is not reaped yet,
    // so the id still names that group.
    if kill_process_group(Pid::from_child(child), Signal::KILL).is_err() {
        // A group already empty answers "no such process": nothing of it is left to stop.
    }
    // The process itself too, whatever the group answered: it may have moved to another group
    // and left a child in its own, and `wait` would then block on it for ever.
    stop_child(child);
}

#[cfg(not(unix))]
fn stop(child: &mut Child) {
    stop_child(child);
}

fn stop_child(child: &mut Child) {
    // An error means the process already ended, which is the aim.
    if child.kill().is_err() {}
}

#[cfg(test)]
mod tests;
