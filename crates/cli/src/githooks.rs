//! `codebase githooks`: installs Codebase's dispatchers for the `pre-commit` and `commit-msg`
//! git hooks, keeping a hook that is already there and chaining it (decision CB-178), and
//! removes them. What is planned is `codebase-githooks`'s; this module reads git's
//! configuration and the hooks folder, and applies the plan to the files. It is not
//! [`hooks`](codebase_runtime::hooks), the hooks of an intention.
//!
//! `codebase githooks run <hook>` is what a dispatcher calls: the step of the hook (CB-90). At
//! `pre-commit` it is `codebase secrets --staged`, at `commit-msg` it is `codebase commit-msg
//! FILE`, with the file git gives. The step is the wiring of two intentions that depend on
//! neither this crate nor each other (decision CB-175); what each says, and its exit code, is
//! theirs. A hook that cannot run its check refuses the commit: every exit code but 0 does, and
//! both commands give 2 when they have no result (a program they need is missing, did not end,
//! printed what cannot be read), so nothing here maps an error to an acceptance.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use codebase_githooks::{
    Hook, HookPlan, Observed, Outcome, Plan, PlanError, Slot, Step, Warning, hooks_dir,
    plan_install, plan_uninstall,
};

use crate::{commit_msg, secrets};
use codebase_runtime::repository;
use codebase_runtime::runner::{self, Limits};

const USAGE: &str = "usage: codebase githooks install | uninstall | run <pre-commit|commit-msg>";

/// What a dispatcher is read up to: past it, a file cannot be one of Codebase's.
const DISPATCHER_BYTES: u64 = 64 * 1024;

/// What a git query may take: they read configuration, nothing more.
const GIT_LIMITS: Limits = Limits {
    timeout: Duration::from_secs(30),
    output_bytes: 1024 * 1024,
};

/// Why a command could not do what it was asked.
#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("{USAGE}")]
    Usage,
    #[error("`{0}` is not a hook Codebase installs: {USAGE}")]
    UnknownHook(String),
    #[error("not in a git working tree: {0}")]
    NotAWorkTree(String),
    #[error("git {command} failed: {reason}")]
    Git {
        command: &'static str,
        reason: String,
    },
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("{0}")]
    Plan(#[from] PlanError),
}

/// Runs `codebase githooks` with the arguments after its name.
pub fn run(args: &[String]) -> ExitCode {
    let result = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["install"] => change(plan_install),
        ["uninstall"] => change(|dir, observed| Ok(plan_uninstall(dir, observed))),
        ["run", name, rest @ ..] => return step(name, rest),
        _ => Err(Error::Usage),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("codebase: {error}");
            ExitCode::from(2)
        }
    }
}

/// The step of a hook, called by its dispatcher with the arguments git gave the hook: none at
/// `pre-commit`, the message file at `commit-msg`. Anything else is not git's call, and gives no
/// acceptance. It says that the commit is refused whenever the check did not end with 0, so that
/// a person reading git's output knows why the commit did not happen.
fn step(name: &str, args: &[&str]) -> ExitCode {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let code = match (Hook::parse(name), args.as_slice()) {
        (Some(Hook::PreCommit), []) => secrets::run(&["--staged".to_owned()]),
        (Some(Hook::CommitMsg), [_]) => commit_msg::run(&args),
        (Some(hook), _) => {
            eprintln!(
                "codebase: the {} hook takes {}: {USAGE}",
                hook.name(),
                match hook {
                    Hook::PreCommit => "no argument",
                    Hook::CommitMsg => "one argument, the message file",
                }
            );
            ExitCode::from(2)
        }
        (None, _) => {
            eprintln!("codebase: {}", Error::UnknownHook(name.to_string()));
            ExitCode::from(2)
        }
    };
    if code != ExitCode::SUCCESS {
        eprintln!("codebase: {name} hook: the commit is refused");
    }
    code
}

/// An install or an uninstall: read where git looks for hooks and what is there, plan, apply,
/// and say what was done for each hook.
fn change(plan: impl FnOnce(&Path, &[Observed]) -> Result<Plan, PlanError>) -> Result<(), Error> {
    let (dir, shared_by) = locate()?;
    let observed = Hook::ALL
        .into_iter()
        .map(|hook| observe(&dir, hook))
        .collect::<Result<Vec<_>, _>>()?;
    let plan = plan(&dir, &observed)?;
    for entry in &plan.hooks {
        apply(entry)?;
    }
    report(&dir, &plan);
    if let Some(scope) = shared_by {
        println!(
            "core.hooksPath comes from the {scope} git configuration: that hooks folder is shared \
             by every repository that uses it, and a repository where `codebase` is not on the \
             PATH has every commit refused"
        );
    }
    Ok(())
}

/// Runs git in the current folder.
fn git(command: &'static str, args: &[&str]) -> Result<runner::Finished, Error> {
    // The current folder, through the one git command of the runtime: no pager, no fsmonitor
    // program the repository chose, and no variable of the caller that points git elsewhere
    // (pitfall P3).
    let mut git = repository::git(Path::new("."));
    git.args(args);
    runner::run(git, GIT_LIMITS).map_err(|error| Error::Git {
        command,
        reason: error.to_string(),
    })
}

fn text(command: &'static str, bytes: &[u8]) -> Result<String, Error> {
    String::from_utf8(bytes.to_vec()).map_err(|_| Error::Git {
        command,
        reason: "a path it printed is not UTF-8".to_string(),
    })
}

/// The folder git reads hooks from, for the repository of the current folder.
fn locate() -> Result<(PathBuf, Option<String>), Error> {
    let top = git(
        "rev-parse",
        &[
            "rev-parse",
            "--path-format=absolute",
            "--show-toplevel",
            "--git-common-dir",
        ],
    )?;
    if top.code != Some(0) {
        let first = String::from_utf8_lossy(&top.stderr);
        return Err(Error::NotAWorkTree(
            first.lines().next().unwrap_or_default().to_string(),
        ));
    }
    let printed = text("rev-parse", &top.stdout)?;
    let mut lines = printed.lines();
    let (Some(work_tree), Some(common_dir)) = (lines.next(), lines.next()) else {
        return Err(Error::Git {
            command: "rev-parse",
            reason: "it printed fewer paths than asked".to_string(),
        });
    };
    // `--type=path` expands a leading `~`; the exit code 1 is an unset key.
    let configured = git(
        "config",
        &[
            "config",
            "--show-scope",
            "--get",
            "--type=path",
            "core.hooksPath",
        ],
    )?;
    let configured = match configured.code {
        Some(0) => Some(text("config", &configured.stdout)?),
        Some(1) => None,
        Some(_) | None => {
            return Err(Error::Git {
                command: "config",
                reason: String::from_utf8_lossy(&configured.stderr)
                    .trim()
                    .to_string(),
            });
        }
    };
    // `--show-scope` prints the scope, a tab, then the value.
    let configured = configured
        .as_deref()
        .map(|value| value.strip_suffix('\n').unwrap_or(value))
        .map(|line| line.split_once('\t').unwrap_or(("", line)));
    // A value from the global or system configuration is every repository's.
    let shared_by = configured
        .map(|(scope, _)| scope)
        .filter(|scope| matches!(*scope, "global" | "system"))
        .map(str::to_owned);
    Ok((
        hooks_dir(
            Path::new(work_tree),
            Path::new(common_dir),
            configured.map(|(_, value)| Path::new(value)),
        ),
        shared_by,
    ))
}

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// What is at `path`, without following a link.
fn slot(path: &Path) -> Result<Slot, Error> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Slot::Missing),
        Err(error) => return Err(io_error(path)(error)),
    };
    if metadata.is_symlink() {
        return Ok(Slot::Symlink);
    }
    if !metadata.is_file() {
        return Ok(Slot::Other);
    }
    let text = if metadata.len() > DISPATCHER_BYTES {
        None
    } else {
        String::from_utf8(fs::read(path).map_err(io_error(path))?).ok()
    };
    Ok(Slot::File { text })
}

fn observe(dir: &Path, hook: Hook) -> Result<Observed, Error> {
    let chained = slot(&dir.join(hook.chained_name()))?;
    Ok(Observed {
        hook,
        slot: slot(&dir.join(hook.name()))?,
        chained_present: chained != Slot::Missing,
        chained_other: chained == Slot::Other,
    })
}

/// Applies the steps of one hook. A move that was made is undone when a later step fails, so
/// that a hook is never left moved aside with nothing running it.
fn apply(entry: &HookPlan) -> Result<(), Error> {
    // (from, to, linked): a move made by linking leaves `from` in place, and is undone by
    // removing `to`.
    let mut moved: Vec<(&Path, &Path, bool)> = Vec::new();
    for (index, step) in entry.steps.iter().enumerate() {
        // A hook that a dispatcher replaces at once is linked to its new name, not renamed: the
        // dispatcher is then written over the hook's path by a rename, so that the hook is never
        // missing from the folder, whatever stops the install in between. Where the file system
        // cannot link, the hook is renamed as before.
        let replaced_next = matches!(
            (step, entry.steps.get(index + 1)),
            (Step::Move { from, .. }, Some(Step::Write { path, .. })) if from == path
        );
        let result = match step {
            Step::Move { from, to } if replaced_next && link(from, to).is_ok() => {
                moved.push((from, to, true));
                continue;
            }
            Step::Move { .. }
            | Step::Write { .. }
            | Step::Restore { .. }
            | Step::RemoveDispatcher { .. } => apply_step(step),
        };
        if let Err(error) = result {
            for (from, to, linked) in moved.into_iter().rev() {
                if linked {
                    // The hook is still in place: only the extra name goes.
                    drop(fs::remove_file(to));
                } else if fs::symlink_metadata(from).is_err() {
                    // Best effort: the error that matters is the one of the step.
                    drop(fs::rename(to, from));
                }
            }
            return Err(error);
        }
        if let Step::Move { from, to } = step {
            moved.push((from, to, false));
        }
    }
    Ok(())
}

/// A second name for the file at `from`, at a path where nothing is. A link is a link of its
/// own, never of what it points to.
fn link(from: &Path, to: &Path) -> io::Result<()> {
    if fs::symlink_metadata(to).is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::hard_link(from, to)
}

fn apply_step(step: &Step) -> Result<(), Error> {
    match step {
        Step::Move { from, to } => {
            // The plan checked that nothing is there; a rename would silently replace it.
            if fs::symlink_metadata(to).is_ok() {
                return Err(io_error(to)(io::ErrorKind::AlreadyExists.into()));
            }
            fs::rename(from, to).map_err(io_error(from))
        }
        Step::Restore { from, to } => fs::rename(from, to).map_err(io_error(from)),
        Step::RemoveDispatcher { path } => fs::remove_file(path).map_err(io_error(path)),
        Step::Write { path, text } => write_executable(path, text),
    }
}

/// Writes `text` to a new file beside `path`, makes it executable, then renames it over `path`:
/// a hook is never seen half written, and the rename replaces a link instead of writing through
/// it.
fn write_executable(path: &Path, text: &str) -> Result<(), Error> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(io_error(parent))?;
    }
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temporary = path.with_file_name(format!(".{name}.codebase-new-{}", std::process::id()));
    let written = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .and_then(|()| make_executable(&temporary))
        .and_then(|()| fs::rename(&temporary, path));
    if let Err(error) = written {
        drop(fs::remove_file(&temporary));
        return Err(io_error(path)(error));
    }
    Ok(())
}

#[cfg(unix)]
fn make_executable(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> io::Result<()> {
    Ok(())
}

fn report(dir: &Path, plan: &Plan) {
    println!("hooks folder: {}", dir.display());
    for entry in &plan.hooks {
        let name = entry.hook.name();
        let chained = entry.hook.chained_name();
        let said = match entry.outcome {
            Outcome::Installed => "installed".to_string(),
            Outcome::Chained => format!(
                "installed; the hook that was there is kept as {chained} and runs after Codebase's step"
            ),
            Outcome::Updated => "dispatcher updated".to_string(),
            Outcome::Unchanged => "unchanged".to_string(),
            Outcome::Restored => "removed; the hook that was there is back in place".to_string(),
            Outcome::Removed => "removed".to_string(),
            Outcome::NotInstalled => "not installed by Codebase, left as it is".to_string(),
            Outcome::Left => format!(
                "a hook that is not Codebase's is in place; it and {chained} are left as they are"
            ),
        };
        println!("{name}: {said}");
        match entry.warning {
            Some(Warning::NewName) => println!(
                "  {chained} is not a shell script: it runs as the file it is, under its new name"
            ),
            Some(Warning::Bash) => println!(
                "  {chained} is a bash script: it runs through `sh -c`, so BASH_SOURCE is unset \
                 and $0 is the dispatcher's path"
            ),
            None => {}
        }
    }
}
