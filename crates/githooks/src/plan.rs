use std::path::{Path, PathBuf};

use crate::{Hook, dispatcher, is_dispatcher};

/// What is at a path of the hooks folder, as the caller read it without following links.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Slot {
    /// Nothing is there.
    Missing,
    /// A regular file; `text` is its content when it is small and valid UTF-8, `None` otherwise.
    File {
        /// The content, when it can be a dispatcher.
        text: Option<String>,
    },
    /// A symbolic link, whatever it points to.
    Symlink,
    /// Anything else: a folder, a device.
    Other,
}

/// What the caller found for one hook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observed {
    /// The hook.
    pub hook: Hook,
    /// What is at the hook's own path.
    pub slot: Slot,
    /// Whether anything is at the path an existing hook is moved to.
    pub chained_present: bool,
    /// Whether what is there is neither a file nor a link (a folder, a device): the dispatcher
    /// would test it executable and run it, and git would refuse every commit.
    pub chained_other: bool,
}

/// One change to the hooks folder. A step never deletes anything but a dispatcher that Codebase
/// wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Moves a file, with its content and mode, to a path where nothing is.
    Move {
        /// Where it is.
        from: PathBuf,
        /// Where it goes.
        to: PathBuf,
    },
    /// Writes a dispatcher: an executable file, replacing one of Codebase's own if it is there.
    Write {
        /// The hook's path.
        path: PathBuf,
        /// The text of the dispatcher.
        text: String,
    },
    /// Moves the chained hook back over the dispatcher that stands in its place.
    Restore {
        /// The chained hook.
        from: PathBuf,
        /// The hook's path, holding Codebase's dispatcher.
        to: PathBuf,
    },
    /// Removes a dispatcher that Codebase wrote.
    RemoveDispatcher {
        /// The hook's path.
        path: PathBuf,
    },
}

/// What a plan does about one hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// A dispatcher is written where there was no hook.
    Installed,
    /// The hook there is kept beside a new dispatcher, which runs it.
    Chained,
    /// Codebase's dispatcher is rewritten: another version of it was there.
    Updated,
    /// The dispatcher is there already.
    Unchanged,
    /// The hook that was chained is back in place.
    Restored,
    /// The dispatcher is removed; there was no hook to give back.
    Removed,
    /// Codebase installed nothing for this hook.
    NotInstalled,
    /// A hook that is not Codebase's stands where the dispatcher was, and a chained hook is
    /// beside it: both stay as they are.
    Left,
}

/// The plan for one hook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookPlan {
    /// The hook.
    pub hook: Hook,
    /// What the plan does about it.
    pub outcome: Outcome,
    /// The steps, in order.
    pub steps: Vec<Step>,
    /// A limit of how the hook that is chained runs, when there is one to say.
    pub warning: Option<Warning>,
}

/// The plan for every hook: all of it is applied, or none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// One entry per hook, in the order of [`Hook::ALL`].
    pub hooks: Vec<HookPlan>,
}

/// Why no plan can be made: the folder holds something an install would have to overwrite or
/// cannot move.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PlanError {
    /// A hook that is not Codebase's is there, and so is the file it would be moved to.
    #[error(
        "{hook} is a hook that is not Codebase's and {chained} already exists: moving the hook \
         there would overwrite it; move one of them away and run the install again"
    )]
    ChainedInTheWay {
        /// The hook's path.
        hook: PathBuf,
        /// The path it would be moved to.
        chained: PathBuf,
    },
    /// What is at the hook's path is not a file or a link: git would not run it, and it cannot
    /// be chained.
    #[error("{0} is not a file: it is not touched")]
    NotAFile(PathBuf),
}

/// A limit of how a chained hook runs, said by the install when it applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Warning {
    /// The hook is not a shell script (Python, Node, no shebang): it runs as the file it is,
    /// under its new name `<hook>.codebase-chained`.
    NewName,
    /// The hook is a bash script: it runs through `sh -c`, so `BASH_SOURCE` is unset and `$0`
    /// is the dispatcher's path, not the hook's own file.
    Bash,
}

/// How the chained hook runs, from the text of a hook that is a small UTF-8 file: `None` for a
/// script that runs as it did before (a shell other than bash), and for what the text cannot
/// tell (a link, a binary, a file too large to be read).
fn warning_of(slot: &Slot) -> Option<Warning> {
    let Slot::File { text: Some(text) } = slot else {
        return None;
    };
    let first = text.lines().next().unwrap_or_default();
    let Some(shebang) = first.strip_prefix("#!") else {
        return Some(Warning::NewName);
    };
    let mut words = shebang.split_whitespace();
    let program = words.next().unwrap_or_default();
    let program = program.rsplit('/').next().unwrap_or_default();
    let interpreter = if program == "env" {
        words.next().unwrap_or_default()
    } else {
        program
    };
    match interpreter {
        "bash" => Some(Warning::Bash),
        "sh" | "dash" | "ash" | "zsh" | "ksh" | "mksh" => None,
        _ => Some(Warning::NewName),
    }
}

/// The plan of an install into `dir`, from what is there.
///
/// # Errors
///
/// A [`PlanError`] when a hook cannot be kept without overwriting something; nothing is planned
/// for any hook then.
pub fn plan_install(dir: &Path, observed: &[Observed]) -> Result<Plan, PlanError> {
    let hooks = observed
        .iter()
        .map(|seen| install_hook(dir, seen))
        .collect::<Result<_, _>>()?;
    Ok(Plan { hooks })
}

/// The plan of an uninstall from `dir`, from what is there. It never fails: what it does not
/// know is left where it is.
#[must_use]
pub fn plan_uninstall(dir: &Path, observed: &[Observed]) -> Plan {
    Plan {
        hooks: observed
            .iter()
            .map(|seen| uninstall_hook(dir, seen))
            .collect(),
    }
}

/// Whether the slot holds a dispatcher Codebase wrote: a regular file, never a link, since a
/// write through a link would overwrite the file it points to.
fn is_ours(slot: &Slot) -> bool {
    matches!(slot, Slot::File { text: Some(text) } if is_dispatcher(text))
}

fn install_hook(dir: &Path, seen: &Observed) -> Result<HookPlan, PlanError> {
    let hook = seen.hook;
    let path = dir.join(hook.name());
    let chained = dir.join(hook.chained_name());
    if seen.chained_other {
        return Err(PlanError::NotAFile(chained));
    }
    let text = dispatcher(hook);
    let write = Step::Write {
        path: path.clone(),
        text: text.clone(),
    };
    let (outcome, steps) = if is_ours(&seen.slot) {
        if seen.slot == (Slot::File { text: Some(text) }) {
            (Outcome::Unchanged, Vec::new())
        } else {
            (Outcome::Updated, vec![write])
        }
    } else {
        match seen.slot {
            Slot::Missing => (Outcome::Installed, vec![write]),
            Slot::Other => return Err(PlanError::NotAFile(path)),
            Slot::File { .. } | Slot::Symlink if seen.chained_present => {
                return Err(PlanError::ChainedInTheWay {
                    hook: path,
                    chained,
                });
            }
            Slot::File { .. } | Slot::Symlink => (
                Outcome::Chained,
                vec![
                    Step::Move {
                        from: path,
                        to: chained,
                    },
                    write,
                ],
            ),
        }
    };
    let warning = (outcome == Outcome::Chained)
        .then(|| warning_of(&seen.slot))
        .flatten();
    Ok(HookPlan {
        hook,
        outcome,
        steps,
        warning,
    })
}

fn uninstall_hook(dir: &Path, seen: &Observed) -> HookPlan {
    let hook = seen.hook;
    let path = dir.join(hook.name());
    let chained = dir.join(hook.chained_name());
    let (outcome, steps) = if is_ours(&seen.slot) {
        if seen.chained_present {
            (
                Outcome::Restored,
                vec![Step::Restore {
                    from: chained,
                    to: path,
                }],
            )
        } else {
            (Outcome::Removed, vec![Step::RemoveDispatcher { path }])
        }
    } else if seen.chained_present {
        match seen.slot {
            Slot::Missing => (
                Outcome::Restored,
                vec![Step::Move {
                    from: chained,
                    to: path,
                }],
            ),
            Slot::File { .. } | Slot::Symlink | Slot::Other => (Outcome::Left, Vec::new()),
        }
    } else {
        (Outcome::NotInstalled, Vec::new())
    };
    HookPlan {
        hook,
        outcome,
        steps,
        warning: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIR: &str = "/repo/.git/hooks";

    fn path(name: &str) -> PathBuf {
        Path::new(DIR).join(name)
    }

    fn file(text: &str) -> Slot {
        Slot::File {
            text: Some(text.to_string()),
        }
    }

    fn seen(hook: Hook, slot: Slot, chained_present: bool) -> Observed {
        Observed {
            hook,
            slot,
            chained_present,
            chained_other: false,
        }
    }

    /// Both hooks as `slot` and `chained_present` say.
    fn both(slot: &Slot, chained_present: bool) -> Vec<Observed> {
        Hook::ALL
            .into_iter()
            .map(|hook| seen(hook, slot.clone(), chained_present))
            .collect()
    }

    fn outcomes(plan: &Plan) -> Vec<Outcome> {
        plan.hooks.iter().map(|hook| hook.outcome).collect()
    }

    #[test]
    fn a_dispatcher_is_recognised_and_other_text_is_not() {
        for hook in Hook::ALL {
            let text = dispatcher(hook);
            assert!(text.starts_with("#!/bin/sh\n"));
            assert!(is_dispatcher(&text));
            assert!(text.contains(&hook.chained_name()));
        }
        assert!(!is_dispatcher("#!/bin/sh\necho hi\n"));
        assert!(!is_dispatcher(
            "# codebase githooks dispatcher: pre-commit\n"
        ));
        assert!(!is_dispatcher(""));
    }

    #[test]
    fn with_no_hook_the_install_writes_both_dispatchers() {
        let plan = plan_install(Path::new(DIR), &both(&Slot::Missing, false)).unwrap();
        assert_eq!(outcomes(&plan), [Outcome::Installed, Outcome::Installed]);
        for (entry, hook) in plan.hooks.iter().zip(Hook::ALL) {
            assert_eq!(
                entry.steps,
                [Step::Write {
                    path: path(hook.name()),
                    text: dispatcher(hook)
                }]
            );
        }
    }

    #[test]
    fn an_existing_hook_is_moved_aside_before_the_dispatcher_takes_its_place() {
        let foreign = file("#!/bin/sh\necho mine\n");
        let plan = plan_install(Path::new(DIR), &both(&foreign, false)).unwrap();
        assert_eq!(outcomes(&plan), [Outcome::Chained, Outcome::Chained]);
        for (entry, hook) in plan.hooks.iter().zip(Hook::ALL) {
            assert_eq!(
                entry.steps,
                [
                    Step::Move {
                        from: path(hook.name()),
                        to: path(&hook.chained_name())
                    },
                    Step::Write {
                        path: path(hook.name()),
                        text: dispatcher(hook)
                    }
                ]
            );
        }
    }

    #[test]
    fn a_link_or_a_binary_hook_is_chained_like_a_script() {
        for slot in [Slot::Symlink, Slot::File { text: None }] {
            let plan = plan_install(Path::new(DIR), &both(&slot, false)).unwrap();
            assert_eq!(outcomes(&plan), [Outcome::Chained, Outcome::Chained]);
        }
    }

    #[test]
    fn installing_again_changes_nothing() {
        for chained in [false, true] {
            let ours = |hook| file(&dispatcher(hook));
            let observed: Vec<Observed> = Hook::ALL
                .into_iter()
                .map(|hook| seen(hook, ours(hook), chained))
                .collect();
            let plan = plan_install(Path::new(DIR), &observed).unwrap();
            assert_eq!(outcomes(&plan), [Outcome::Unchanged, Outcome::Unchanged]);
            assert!(plan.hooks.iter().all(|entry| entry.steps.is_empty()));
        }
    }

    #[test]
    fn another_version_of_the_dispatcher_is_rewritten_and_the_chained_hook_stays() {
        let old = "#!/bin/sh\n# codebase githooks dispatcher: pre-commit\nexit 0\n";
        let observed = [seen(Hook::PreCommit, file(old), true)];
        let plan = plan_install(Path::new(DIR), &observed).unwrap();
        assert_eq!(outcomes(&plan), [Outcome::Updated]);
        assert_eq!(
            plan.hooks.first().map(|entry| entry.steps.clone()),
            Some(vec![Step::Write {
                path: path("pre-commit"),
                text: dispatcher(Hook::PreCommit)
            }])
        );
    }

    #[test]
    fn a_dispatcher_that_is_a_link_is_not_ours_to_overwrite() {
        // Writing through a link would overwrite the file it points to.
        let plan = plan_install(
            Path::new(DIR),
            &[seen(Hook::PreCommit, Slot::Symlink, false)],
        )
        .unwrap();
        assert_eq!(outcomes(&plan), [Outcome::Chained]);
    }

    #[test]
    fn a_chained_hook_with_no_hook_in_place_is_chained_again() {
        let plan = plan_install(Path::new(DIR), &both(&Slot::Missing, true)).unwrap();
        assert_eq!(outcomes(&plan), [Outcome::Installed, Outcome::Installed]);
        assert!(plan.hooks.iter().all(|entry| {
            entry
                .steps
                .iter()
                .all(|step| matches!(step, Step::Write { .. }))
        }));
    }

    #[test]
    fn a_hook_that_cannot_be_moved_without_overwriting_stops_the_whole_install() {
        let observed = [
            seen(Hook::PreCommit, Slot::Missing, false),
            seen(Hook::CommitMsg, file("#!/bin/sh\necho mine\n"), true),
        ];
        let error = plan_install(Path::new(DIR), &observed).unwrap_err();
        assert_eq!(
            error,
            PlanError::ChainedInTheWay {
                hook: path("commit-msg"),
                chained: path("commit-msg.codebase-chained")
            }
        );
    }

    #[test]
    fn a_folder_where_a_hook_should_be_is_refused() {
        let observed = [seen(Hook::PreCommit, Slot::Other, false)];
        assert_eq!(
            plan_install(Path::new(DIR), &observed).unwrap_err(),
            PlanError::NotAFile(path("pre-commit"))
        );
    }

    #[test]
    fn uninstalling_gives_the_chained_hook_back() {
        let ours = |hook| file(&dispatcher(hook));
        let observed: Vec<Observed> = Hook::ALL
            .into_iter()
            .map(|hook| seen(hook, ours(hook), true))
            .collect();
        let plan = plan_uninstall(Path::new(DIR), &observed);
        assert_eq!(outcomes(&plan), [Outcome::Restored, Outcome::Restored]);
        for (entry, hook) in plan.hooks.iter().zip(Hook::ALL) {
            assert_eq!(
                entry.steps,
                [Step::Restore {
                    from: path(&hook.chained_name()),
                    to: path(hook.name())
                }]
            );
        }
    }

    #[test]
    fn uninstalling_removes_only_a_dispatcher_with_nothing_chained() {
        let observed = [
            seen(Hook::PreCommit, file(&dispatcher(Hook::PreCommit)), false),
            seen(Hook::CommitMsg, file("#!/bin/sh\necho mine\n"), false),
        ];
        let plan = plan_uninstall(Path::new(DIR), &observed);
        assert_eq!(outcomes(&plan), [Outcome::Removed, Outcome::NotInstalled]);
        assert_eq!(
            plan.hooks.first().map(|entry| entry.steps.clone()),
            Some(vec![Step::RemoveDispatcher {
                path: path("pre-commit")
            }])
        );
        assert!(
            plan.hooks
                .get(1)
                .is_some_and(|entry| entry.steps.is_empty())
        );
    }

    #[test]
    fn uninstalling_with_the_dispatcher_gone_still_gives_the_chained_hook_back() {
        let plan = plan_uninstall(
            Path::new(DIR),
            &[seen(Hook::PreCommit, Slot::Missing, true)],
        );
        assert_eq!(outcomes(&plan), [Outcome::Restored]);
        assert_eq!(
            plan.hooks.first().map(|entry| entry.steps.clone()),
            Some(vec![Step::Move {
                from: path("pre-commit.codebase-chained"),
                to: path("pre-commit")
            }])
        );
    }

    #[test]
    fn uninstalling_leaves_a_foreign_hook_and_the_chained_one_beside_it() {
        let observed = [seen(
            Hook::PreCommit,
            file("#!/bin/sh\necho theirs\n"),
            true,
        )];
        let plan = plan_uninstall(Path::new(DIR), &observed);
        assert_eq!(outcomes(&plan), [Outcome::Left]);
        assert!(plan.hooks.iter().all(|entry| entry.steps.is_empty()));
    }

    #[test]
    fn uninstalling_what_was_never_installed_does_nothing() {
        for slot in [
            Slot::Missing,
            Slot::Symlink,
            Slot::Other,
            file("#!/bin/sh\n"),
        ] {
            let plan = plan_uninstall(Path::new(DIR), &both(&slot, false));
            assert_eq!(
                outcomes(&plan),
                [Outcome::NotInstalled, Outcome::NotInstalled]
            );
            assert!(plan.hooks.iter().all(|entry| entry.steps.is_empty()));
        }
    }
}
