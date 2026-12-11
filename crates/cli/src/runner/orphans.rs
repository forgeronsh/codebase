//! Linux: what a run started and let go of is stopped with the run (decision CB-68).
//!
//! A process group is stopped at the end of a run, but a process that left it (`setsid`, a shell
//! with job control) outlives it. Codebase marks itself a child subreaper, so that when the parent
//! of such a process ends, the process becomes a child of Codebase instead of init's; at the end
//! of a run, what is a child of Codebase and no run's own process is stopped and reaped.

use std::collections::BTreeSet;
use std::io;
use std::process::{Child, Command};
use std::sync::{Mutex, Once, PoisonError};
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, WaitOptions, getpgrp, getpid, kill_process, waitpid};

/// How many times a run looks for orphans. Stopping one can orphan the processes it started,
/// which the next round finds: ten rounds follow a chain ten generations deep, far more than
/// background work of a hook needs, and a process that starts others as fast as they are stopped
/// cannot hold a run back for ever.
const ROUNDS: usize = 10;

/// How long one round waits for the processes it stopped to be gone. A SIGKILL ends a process at
/// once unless it sits in an uninterruptible call; waiting longer would hold the run for that.
const REAP_WAIT: Duration = Duration::from_millis(500);

/// The processes that are the direct children of runs in progress: no orphans, and not to be
/// stopped by another run.
static OWN: Mutex<BTreeSet<i32>> = Mutex::new(BTreeSet::new());

/// Marks Codebase a child subreaper, once. When the system refuses, nothing is orphaned to
/// Codebase and the process group stop is all there is, as on the other systems.
pub fn mark() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        if rustix::process::set_child_subreaper(Some(getpid())).is_err() {
            // The group stop stays; the README says what is then not stopped.
        }
    });
}

fn own() -> std::sync::MutexGuard<'static, BTreeSet<i32>> {
    // A set of numbers cannot be left inconsistent by a panic.
    OWN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Starts the direct child of a run and records it as one, in a single step under the lock that
/// [`stop`] takes to look: another run that ends meanwhile must not find it recorded nowhere,
/// take it for an orphan and reap it.
pub fn spawn(command: &mut Command) -> io::Result<Child> {
    let mut own = own();
    let child = command.spawn()?;
    if let Ok(pid) = i32::try_from(child.id()) {
        own.insert(pid);
    }
    Ok(child)
}

/// Forgets the direct child of a run, once it has been waited for.
pub fn untrack(pid: u32) {
    if let Ok(pid) = i32::try_from(pid) {
        own().remove(&pid);
    }
}

/// Stops and reaps every child of Codebase that no run owns, until none is left or [`ROUNDS`]
/// rounds have passed.
pub fn stop() {
    for _ in 0..ROUNDS {
        let orphans = orphans();
        if orphans.is_empty() {
            return;
        }
        for pid in &orphans {
            // A process that ended meanwhile is a zombie: nothing to stop, only to reap.
            if kill_process(*pid, Signal::KILL).is_err() {}
        }
        reap(orphans);
    }
}

/// The children of Codebase that no run owns and that are not in Codebase's own process group.
/// The second rule keeps off what Codebase starts without a group of its own, such as the
/// listing of git, which another thread may be waiting for; what a run started and left never
/// shares the group of Codebase unless it moved there on purpose. A child cannot lose its
/// process id before it is reaped, so a process id found here still names the same process when
/// it is stopped.
fn orphans() -> Vec<Pid> {
    let ours = getpid().as_raw_pid();
    let group = getpgrp().as_raw_pid();
    let own = own().clone();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse::<i32>().ok())
        .filter(|pid| !own.contains(pid))
        .filter(|pid| family_of(*pid).is_some_and(|(parent, pgrp)| parent == ours && pgrp != group))
        .filter_map(Pid::from_raw)
        .collect()
}

/// The parent and the process group of a process, from `/proc/<pid>/stat`:
/// `pid (name) state parent group …`, where the name may hold spaces and parentheses, so the
/// fields are counted from its last `)`.
fn family_of(pid: i32) -> Option<(i32, i32)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (_, after_name) = stat.rsplit_once(')')?;
    let mut fields = after_name.split_whitespace().skip(1);
    let parent = fields.next()?.parse().ok()?;
    let group = fields.next()?.parse().ok()?;
    Some((parent, group))
}

/// Waits for the processes to be gone, up to [`REAP_WAIT`].
fn reap(mut pending: Vec<Pid>) {
    let deadline = Instant::now() + REAP_WAIT;
    while !pending.is_empty() {
        // Still running: `Ok(None)`. Gone, or not our child any more: reaped or an error.
        pending.retain(|pid| matches!(waitpid(Some(*pid), WaitOptions::NOHANG), Ok(None)));
        if Instant::now() >= deadline {
            return;
        }
        if !pending.is_empty() {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
