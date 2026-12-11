//! The hooks of an intention: the executables `.codebase/hooks/<intention>.before` and
//! `.codebase/hooks/<intention>.after` (decision CB-41).
//!
//! A hook runs directly, never through a shell, with no argument, in the repository's root,
//! and exchanges JSON: what it receives is on its stdin, its answer on its stdout. It runs
//! through the runner, so under the same time and output limits as a provider, and its whole
//! process group is stopped at the timeout. Whatever it answers is checked by the core
//! ([`codebase_core::hook`]) before anything uses it.

use std::path::{Path, PathBuf};
use std::process::Command;

use codebase_core::config::{CONFIG_FILE, FOLDER, Limits};
use codebase_core::hook::{AFTER_EXTENSION, AnswerError, BEFORE_EXTENSION, FOLDER as HOOKS};

use crate::runner::{self, RunError};
use crate::stderr::stderr_excerpt;

/// One hook file of an intention.
#[derive(Debug, Clone)]
pub struct Hook {
    /// Where to run it from: under the root.
    path: PathBuf,
    /// The file as an error names it: relative to the root.
    shown: String,
}

/// The hooks of one intention that the repository has.
#[derive(Debug, Default)]
pub struct Hooks {
    /// The hook that runs before the intention, and may narrow its selection.
    pub before: Option<Hook>,
    /// The hook that runs after it, and may change its findings.
    pub after: Option<Hook>,
}

impl Hooks {
    /// Looks for the two hook files of `intention` under `root`. A name that is not there is no
    /// hook; a name that is there and is no file (a folder, a link to nothing) is an error,
    /// since a hook that may block a run must not be skipped in silence.
    ///
    /// # Errors
    ///
    /// A [`HookError`] naming the hook's file when it cannot be looked at, is no file, or
    /// resolves outside `root`.
    pub fn find(root: &Path, intention: &str) -> Result<Self, HookError> {
        let hook = |extension: &str| {
            let name = format!("{intention}.{extension}{}", std::env::consts::EXE_SUFFIX);
            let relative = Path::new(FOLDER).join(HOOKS).join(name);
            let path = root.join(&relative);
            let shown = relative.display().to_string();
            let refused = |why: &str| HookError::NotAFile {
                file: shown.clone(),
                why: why.to_owned(),
            };
            match std::fs::metadata(&path) {
                Ok(meta) if meta.is_file() => {
                    // One rule for every path Codebase reads or runs: it resolves under the
                    // root (decision CB-67). A link that stays under it is followed.
                    let inside = std::fs::canonicalize(&path)
                        .and_then(|resolved| {
                            std::fs::canonicalize(root).map(|root| resolved.starts_with(root))
                        })
                        .map_err(|source| HookError::Follow {
                            file: shown.clone(),
                            source,
                        })?;
                    if inside {
                        Ok(Some(Hook { path, shown }))
                    } else {
                        Err(HookError::LeavesRoot { file: shown })
                    }
                }
                Ok(_) => Err(refused("it is a folder or another kind of file")),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    match std::fs::symlink_metadata(&path) {
                        Ok(_) => Err(refused("it is a link to nothing")),
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
                        Err(source) => Err(HookError::Follow {
                            file: shown.clone(),
                            source,
                        }),
                    }
                }
                Err(source) => Err(HookError::Follow {
                    file: shown.clone(),
                    source,
                }),
            }
        };
        Ok(Self {
            before: hook(BEFORE_EXTENSION)?,
            after: hook(AFTER_EXTENSION)?,
        })
    }

    /// Whether there is any hook.
    #[must_use]
    pub const fn any(&self) -> bool {
        self.before.is_some() || self.after.is_some()
    }
}

/// Why a hook gives no answer. Each names the hook's file.
#[derive(Debug, thiserror::Error)]
pub enum HookError {
    #[error("hook `{file}` cannot be started: {source}{}", not_executable(source))]
    Start {
        file: String,
        source: std::io::Error,
    },
    #[error(
        "hook `{file}` {}; it was stopped: raise `limits.timeout_seconds` in {} if it needs longer",
        if *exited {
            format!(
                "exited, but a process it started kept its output open past the timeout of \
                 {seconds} s"
            )
        } else {
            format!("did not end within the timeout of {seconds} s")
        },
        config_file().display()
    )]
    Timeout {
        file: String,
        seconds: u64,
        exited: bool,
    },
    #[error(
        "hook `{file}` printed more than the output limit of {mib} MiB on stdout; it was \
         stopped: raise `limits.output_mib` in {}",
        config_file().display()
    )]
    OutputLimit { file: String, mib: u64 },
    #[error("hook `{file}` is not a file: {why}; remove it, or make it the hook's executable")]
    NotAFile { file: String, why: String },
    #[error(
        "hook `{file}` is a link that leaves the root; a hook must resolve under the repository root: \
         move the file into the repository"
    )]
    LeavesRoot { file: String },
    #[error("hook `{file}` was stopped: Codebase was interrupted")]
    Interrupted { file: String },
    #[error("hook `{file}` cannot be followed: {source}")]
    Follow {
        file: String,
        source: std::io::Error,
    },
    /// It exited with a code other than 0: it blocks the run.
    #[error("hook `{file}` blocked the run: it {status}{stderr}")]
    Blocked {
        file: String,
        status: String,
        /// What it said on stderr, ready to append, or empty.
        stderr: String,
    },
    #[error("hook `{file}` gave an answer that is refused: {source}")]
    Answer { file: String, source: AnswerError },
}

fn not_executable(source: &std::io::Error) -> &'static str {
    if source.kind() == std::io::ErrorKind::PermissionDenied {
        ": is the file executable?"
    } else {
        ""
    }
}

fn config_file() -> PathBuf {
    Path::new(FOLDER).join(CONFIG_FILE)
}

impl Hook {
    /// Runs the hook from `root` with `input` on stdin, and gives what it printed on stdout.
    ///
    /// # Errors
    ///
    /// A [`HookError`] when it cannot start, passes a limit, or exits with a code other than 0.
    pub fn run(&self, root: &Path, input: String, limits: Limits) -> Result<Vec<u8>, HookError> {
        let mut command = Command::new(&self.path);
        command.current_dir(root);
        let bounds = runner::Limits {
            timeout: limits.timeout(),
            output_bytes: usize::try_from(limits.output_bytes()).unwrap_or(usize::MAX),
        };
        let file = || self.shown.clone();
        let finished =
            runner::run_with_input(command, Some(input.into_bytes()), bounds).map_err(|error| {
                match error {
                    RunError::Start(source) => HookError::Start {
                        file: file(),
                        source,
                    },
                    RunError::TimedOut { exited } => HookError::Timeout {
                        file: file(),
                        seconds: limits.timeout_seconds(),
                        exited,
                    },
                    RunError::OutputLimit => HookError::OutputLimit {
                        file: file(),
                        mib: limits.output_mib(),
                    },
                    RunError::Io(source) => HookError::Follow {
                        file: file(),
                        source,
                    },
                    RunError::Interrupted => HookError::Interrupted { file: file() },
                }
            })?;
        if finished.code == Some(0) {
            return Ok(finished.stdout);
        }
        Err(HookError::Blocked {
            file: file(),
            status: finished.code.map_or_else(
                || "was stopped by a signal".to_owned(),
                |code| format!("exited with code {code}"),
            ),
            stderr: stderr_excerpt(&finished.stderr),
        })
    }

    /// An answer that is refused, named after this hook.
    #[must_use]
    pub fn refused(&self, source: AnswerError) -> HookError {
        HookError::Answer {
            file: self.shown.clone(),
            source,
        }
    }
}
