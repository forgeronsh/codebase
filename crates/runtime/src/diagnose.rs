//! The run of an intention that returns diagnostics (`codebase lint`, `codebase format --check`):
//! runs the providers of the repository's adapters for it and gives what they found, in one
//! result. The command line prints the result and picks the exit code.
//!
//! An intention that names one adapter alone (`adapter = "name"`) with no default or folder
//! exception, and whose adapter is workspace-scoped, runs that adapter once, as it always did.
//! Any other intention is routed: the selection (the files git lists, narrowed by the `before`
//! hook) goes through [`codebase_core::routing::route`], and each adapter that got files runs
//! once, in name order: a workspace-scoped one at the root with no file list, a file-scoped one
//! with all its files in one invocation, or, when that command line would pass the budget of the
//! system, in as few batches as fit (decision CB-65). A provider's findings count only on
//! the files routed to it, whatever it printed. The files no adapter covers go into the
//! result's list of uncovered files, by type; a file whose name has no known type is listed
//! with the type `unknown`. The files discovery leaves out (a link, a path that is not UTF-8, a
//! path with a part that is not a plain name) go into the result's list of skipped files, with
//! the reason (decision CB-70); they are not uncovered.
//!
//! A routed provider that gives no result (it cannot be found or started, did not end normally,
//! passed the timeout or the output limit of `[limits]`, or printed what cannot be read in full)
//! is recorded in the result's list of failed providers, and the other providers still run and
//! report (decision CB-64). A run whose only adapter is not routed has no other provider to
//! report: its failure gives no result, as an error.
//!
//! `codebase format --fix` is the same run behind a step that writes (see [`fix`]): the providers
//! are asked to fix the selected files, then the check runs again and is the result.
//!
//! A run has a [`Scope`]: the whole selection, or only the files staged in git, on their staged
//! content (see [`crate::staged`]). The staged scope sets the unstaged part of staged files aside
//! before anything reads a file, and puts it back at the end or on any error, so every provider
//! and hook of the run sees the staged content; a provider that cannot be limited to files is
//! refused there.
//!
//! `codebase format --check` is this run on the `format` intention, as `codebase lint` is on `lint`:
//! the intention crates give the [`Kind`] and what is their own.
//!
//! Exit codes of the command, whatever the provider: 0 when the result passes (no finding, or warnings only,
//! decision CB-35), 1 when it holds an error, 2 when Codebase could not give the full result: a
//! provider failed (stdout then holds the others' result, with the failure listed), or there is
//! no result to give (a usage or configuration error, an adapter that does not declare `check`,
//! a hook of `.codebase/hooks` that blocked the run, could not run, or gave an answer that is
//! refused, decision CB-41, or the one provider of an unrouted run failing). With no result,
//! stdout is empty and the error is on stderr.
//!
//! Every run in a git repository has a selection: the files discovery lists (decision CB-72).
//! The `before` hook may narrow it, the findings of files outside it never reach the result, and
//! the `after` hook may change the findings, which are checked as the provider's are. The
//! summary, `ok` and the exit code are computed from what is left, never taken from a hook, and a
//! hook cannot clear a failed provider: the `after` hook receives the result with its `failed`
//! list, and the failures stay in what it answers. Outside a git repository, a run of one
//! unrouted adapter with no hook has no selection and nothing is filtered; routing or a hook
//! there fails, because git cannot list the files.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use codebase_core::adapter::{Adapter, Capability, OutputFormat, RequestError, Scope as Tool};
use codebase_core::config::{
    ADAPTER_EXTENSION, ADAPTERS_FOLDER, CONFIG_FILE, Codebase, FOLDER, Limits,
};
use codebase_core::diagnostics::Diagnostic;
use codebase_core::diagnostics::json::to_json;
use codebase_core::diagnostics::report::{FailedProvider, Report, Skipped, reason, skip};
use codebase_core::diagnostics::rule_map::RuleMap;
use codebase_core::filetype::FileType;
use codebase_core::hook;
use codebase_core::output::{self, Asked, OutputError, Status};
use codebase_core::routing::{RouteError, route};

use crate::batches;
use crate::hooks::{HookError, Hooks};
use crate::interrupt;
use crate::repository::{self, LoadError};
use crate::runner::{self, RunError};
use crate::staged::{Aside, StagedError};
use crate::stderr::stderr_excerpt;

/// A command that returns diagnostics: the intention whose adapters it runs, and how it is typed.
#[derive(Debug, Clone, Copy)]
pub struct Kind {
    /// The intention of `.codebase/`.
    pub intention: &'static str,
    /// The command line, for a message.
    pub command: &'static str,
    /// Whether the findings get the central rule of the rule map, beside the provider's own.
    pub central_rules: bool,
    /// Whether the command can print its result as a SARIF log (`--sarif`).
    pub sarif: bool,
    /// Whether the command takes `--changed` and `--base REF`, which keep the files changed
    /// since a base.
    pub changed: bool,
    /// Whether a fix can be asked to apply the tool's unsafe fixes too (`--unsafe-fixes`).
    pub unsafe_fixes: bool,
    /// Whether a fix may use a tool that takes no file list (a workspace tool): what it changes
    /// outside the selection is put back and reported.
    pub workspace_fix: bool,
    /// The most passes a fix makes: it is repeated while a pass changes files.
    pub max_passes: u32,
}

/// The most passes a fix makes: it is repeated while a pass changes files, so that a tool whose
/// first pass uncovers what a second removes ends clean, and a tool that never settles does not
/// run for ever.
pub const MAX_FIX_PASSES: u32 = 5;

/// The type given to an uncovered file whose name has no known type.
const UNKNOWN_TYPE: &str = "unknown";

/// Why a run gives no result.
#[derive(Debug, thiserror::Error)]
pub enum DiagnoseError {
    #[error("unknown option `{option}`: run `{command}`, or `{command} --json` for an agent")]
    Usage { option: String, command: String },
    #[error(
        "`--json` and `--sarif` are two formats of one result: run `{command} --json` or `{command} --sarif`, not both"
    )]
    TwoFormats { command: String },
    #[error("`--base` needs a base to compare with: `--base REF`")]
    BaseValue,
    #[error("`--base REF` names the base of `--changed`: add `--changed`, or drop `--base`")]
    BaseAlone,
    #[error("`--unsafe-fixes` goes with `--fix`: run `{command} --fix --unsafe-fixes`")]
    UnsafeWithoutFix { command: String },
    #[error(
        "adapter `{adapter}` declares no unsafe level (`unsafe-fix`), so `--unsafe-fixes` has \
         nothing to add to its fix: nothing was written; run `--fix` for the fixes the tool \
         applies by itself"
    )]
    NoUnsafeLevel { adapter: String },
    #[error(
        "adapter `{adapter}`: its fix also changed `{file}`, which is not in the selection: \
         put back (or removed, if the tool created it), but the files of the selection may have been fixed; run the command \
         again without `--fix` to see what remains"
    )]
    FixReached { adapter: String, file: String },
    #[error("the current folder cannot be read: {0}")]
    CurrentDir(std::io::Error),
    #[error(transparent)]
    Load(#[from] LoadError),
    #[error(
        "no adapter serves `{intention}`: add [intentions.{intention}] with adapter = \"name\", \
         or [intentions.{intention}.default] with an adapter per language, to {}",
        Path::new(FOLDER).join(CONFIG_FILE).display()
    )]
    NoAdapter { intention: String },
    #[error(
        "adapter `{adapter}` is the only one for `{intention}` and takes a list of files, but it \
         declares no `languages` for it, so no file is routed to it: add `languages` to {}",
        adapter_file(adapter).display()
    )]
    NoLanguages { adapter: String, intention: String },
    #[error("a file path cannot be routed: {0}")]
    Route(#[from] RouteError),
    #[error("the adapter `{0}` is routed files but was not loaded")]
    NotLoaded(String),
    #[error(transparent)]
    Request(#[from] RequestError),
    /// A provider that gave no result. A routed run records it and goes on; an unrouted one
    /// ends with it.
    #[error("adapter `{}`: `{}` {}", .0.adapter, .0.command, .0.message)]
    Provider(FailedProvider),
    #[error(
        "adapter `{adapter}` cannot fix only the selected files: its scope for `{intention}` is \
         `workspace`, so its fix would rewrite files the selection leaves out; give it \
         `scope = \"files\"` in {}",
        adapter_file(adapter).display()
    )]
    FixNotLimited { adapter: String, intention: String },
    #[error(
        "adapter `{adapter}`: the `fix` of a file-scoped adapter must end with `--`, since the \
         files follow it and a file named like an option must not be read as one: add it to {}",
        adapter_file(adapter).display()
    )]
    FixArguments { adapter: String },
    #[error(
        "adapter `{adapter}`: its fix would also change `{file}`, which is not in the selection \
         (a file the selection leaves out, declared by a selected file): nothing was written; \
         format that file on its own, or put it in the selection"
    )]
    FixOutside { adapter: String, file: String },
    #[error(
        "adapter `{adapter}` cannot be limited to the staged files: its scope for `{intention}`          is `workspace`, so it would check what is not staged too; give it `scope = \"files\"`          in {}, or run the command without `--staged`",
        adapter_file(adapter).display()
    )]
    StagedNotLimited { adapter: String, intention: String },
    #[error(transparent)]
    Staged(#[from] StagedError),
    #[error("Codebase was interrupted: the run was stopped, and what it set aside was put back")]
    Interrupted,
    #[error(transparent)]
    Hook(#[from] HookError),
    #[error("the result cannot be written as JSON: {0}")]
    Json(String),
}

/// What a run gives: the result, and whether the command was asked for JSON.
#[derive(Debug)]
pub struct Diagnosed {
    pub report: Report,
    pub json: bool,
    /// Whether the command was asked for a SARIF log.
    pub sarif: bool,
}

/// The files a run is about, before the `before` hook narrows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// The files git lists and does not ignore: the selection of every run.
    Repository,
    /// Only those among them that are staged in git's index, and run on the staged content: the
    /// unstaged part of a staged file is set aside meanwhile (see [`crate::staged`]).
    Staged,
}

/// What a run does before it reads the providers' findings.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Nothing: the providers check.
    Check,
    /// The providers first fix the selected files, then check them again.
    Fix,
}

/// Runs the command `kind` on the files of `scope` with its arguments (`--json` only: a command
/// takes its own options out first). `version` is the version of codebase that the result names.
///
/// # Errors
/// Why there is no result to give.
pub fn run(
    kind: Kind,
    scope: Scope,
    args: &[String],
    version: &str,
) -> Result<Diagnosed, DiagnoseError> {
    run_mode(kind, scope, args, version, Mode::Check)
}

/// Like [`run`], but the providers first fix the files routed to them, and the result is the
/// check that follows: what is still not right after the fix, so that the exit code says
/// whether the repository is now clean. Nothing outside the selection is written: see [`fix`].
///
/// # Errors
/// Why there is no result to give, which includes an adapter that cannot fix only the selected
/// files; in that case nothing was written.
pub fn fix(
    kind: Kind,
    scope: Scope,
    args: &[String],
    version: &str,
) -> Result<Diagnosed, DiagnoseError> {
    run_mode(kind, scope, args, version, Mode::Fix)
}

fn run_mode(
    kind: Kind,
    scope: Scope,
    args: &[String],
    version: &str,
    mode: Mode,
) -> Result<Diagnosed, DiagnoseError> {
    let intention = kind.intention;
    let mut json = false;
    let mut sarif = false;
    let mut changed = false;
    let mut base: Option<&str> = None;
    let mut unsafe_fixes = false;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--sarif" if kind.sarif => sarif = true,
            "--unsafe-fixes" if kind.unsafe_fixes => unsafe_fixes = true,
            "--changed" if kind.changed => changed = true,
            "--base" if kind.changed => {
                base = Some(rest.next().ok_or(DiagnoseError::BaseValue)?.as_str());
            }
            other => {
                return Err(DiagnoseError::Usage {
                    option: other.to_owned(),
                    command: kind.command.to_owned(),
                });
            }
        }
    }
    if unsafe_fixes && mode != Mode::Fix {
        return Err(DiagnoseError::UnsafeWithoutFix {
            command: kind.command.to_owned(),
        });
    }
    if json && sarif {
        return Err(DiagnoseError::TwoFormats {
            command: kind.command.to_owned(),
        });
    }
    if base.is_some() && !changed {
        return Err(DiagnoseError::BaseAlone);
    }
    let start = std::env::current_dir().map_err(DiagnoseError::CurrentDir)?;
    let loaded = repository::load(&start)?;
    let plan = plan(&loaded.codebase, intention)?;
    let limits = loaded.codebase.config().limits();
    let hooks = Hooks::find(&loaded.root, intention)?;
    // Every run in a git repository has the selection, the files git lists (CB-72). A routed run
    // or a run with a hook cannot do without it, and fails when git cannot list the files. A run
    // of one unrouted adapter and no hook has no use for it outside a repository: there is no
    // selection, and nothing is filtered.
    let needs_selection =
        hooks.any() || matches!(plan, Plan::Routed) || mode == Mode::Fix || changed;
    let listed = match scope {
        Scope::Repository => repository::list(&loaded.root),
        Scope::Staged => repository::list_staged(&loaded.root),
    };
    let (mut selection, mut skipped) = match listed {
        Ok(listing) => (Some(listing.files), listing.skipped),
        Err(LoadError::Git { .. }) if !needs_selection && scope == Scope::Repository => {
            (None, Vec::new())
        }
        Err(error) => return Err(error.into()),
    };
    if scope == Scope::Staged {
        limited_to_selection(&loaded.codebase, intention, &plan, selection.as_deref())?;
    }
    // What git lists, before a hook narrows it: the files a fix must not change are those of
    // this list that the selection leaves out.
    let listed: Vec<String> = selection.clone().unwrap_or_default();
    // What `.codebase/ignore.toml` leaves out of this intention is not selected, and is said.
    if let Some(files) = &mut selection {
        let ignored = repository::left_out(&loaded.root, intention, files)?;
        if !ignored.is_empty() {
            files.retain(|file| !ignored.contains(file));
            skipped.extend(ignored.into_iter().map(|path| Skipped {
                path,
                reason: skip::IGNORED,
            }));
            skipped.sort();
        }
    }
    // `--changed` keeps the files changed since the base, among those the selection holds: a
    // file git ignores, or one the change deleted, is not in it, and no provider gets it.
    if changed {
        let changed = repository::changed(&loaded.root, base)?;
        if let Some(files) = &mut selection {
            files.retain(|file| changed.contains(file));
        }
        skipped.retain(|left_out| changed.contains(&left_out.path));
    }
    // From here on the run sees the staged content only. Whatever ends the run before the end of
    // this function drops `aside`, which puts the unstaged part back and stages nothing.
    let aside = match scope {
        Scope::Repository => None,
        Scope::Staged => Aside::begin(&loaded.root, selection.as_deref().unwrap_or_default())?,
    };
    if let (Some(before), Some(files)) = (&hooks.before, &mut selection) {
        let request = hook::before_request(intention, files)
            .map_err(|error| DiagnoseError::Json(error.to_string()))?;
        let answer = before.run(&loaded.root, request, limits)?;
        *files = hook::read_before(files, &answer).map_err(|error| before.refused(error))?;
    }
    let mut fix_passes = 0;
    let fix_failed = match (mode, &plan) {
        (Mode::Check, _) => Vec::new(),
        // The one adapter of an unrouted run has the scope `workspace`: it gets no file list.
        (Mode::Fix, Plan::Single(adapter)) => {
            // The capability first, as a routed run looks at it: an adapter that does not
            // declare `fix` is refused for that, not for its scope.
            adapter.require(intention, &[Capability::Check, Capability::Fix])?;
            return Err(DiagnoseError::FixNotLimited {
                adapter: adapter.name().to_owned(),
                intention: intention.to_owned(),
            });
        }
        (Mode::Fix, Plan::Routed) => {
            let files = selection.as_deref().unwrap_or_default();
            let kept: BTreeSet<&str> = files.iter().map(String::as_str).collect();
            let left_out: Vec<String> = listed
                .iter()
                .filter(|file| !kept.contains(file.as_str()))
                .cloned()
                .collect();
            let fixed = fixes::run(
                &loaded.root,
                &loaded.codebase,
                intention,
                fixes::Selection {
                    files,
                    left_out: &left_out,
                },
                fixes::Level {
                    unsafe_fixes,
                    workspace_tools: kind.workspace_fix,
                    max_passes: kind.max_passes,
                },
                limits,
                batches::budget(),
            )?;
            fix_passes = fixed.passes;
            fixed.failed
        }
    };
    let mut provided = match plan {
        Plan::Single(adapter) => check(
            &loaded.root,
            adapter,
            intention,
            &[],
            limits,
            batches::budget(),
        )?,
        Plan::Routed => run_routed(
            &loaded.root,
            &loaded.codebase,
            intention,
            selection.as_deref().unwrap_or_default(),
            limits,
            batches::budget(),
        )?,
    };
    let fix_ended_normally = fix_failed.is_empty();
    provided.failed.splice(0..0, fix_failed);
    let selected: Option<BTreeSet<String>> = selection.map(|files| files.into_iter().collect());
    if let Some(selected) = &selected {
        provided.diagnostics = hook::within(provided.diagnostics, selected);
    }
    let mut report = provided.into_report();
    // The hook receives this document, so the version is set before it.
    report.tool_version = version.to_owned();
    // What discovery left out is the result's to say, whatever a hook does to the findings.
    report.skipped = skipped;
    report.fix_passes = fix_passes;
    // The central rules come from the map shipped with Codebase and from nowhere else. They are
    // given before the `after` hook so that it sees them, and again after it so that it cannot
    // set one.
    let versions = if kind.central_rules {
        let providers = report
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.provider.clone())
            .collect();
        versions::read(&loaded.root, &loaded.codebase, &providers, limits)
    } else {
        BTreeMap::new()
    };
    let rule_map = RuleMap::shipped();
    if kind.central_rules {
        report = report.central_rules(&rule_map, &versions);
    }
    if let (Some(after), Some(selected)) = (&hooks.after, &selected) {
        let document = to_json(&report).map_err(|error| DiagnoseError::Json(error.to_string()))?;
        let answer = after.run(&loaded.root, document, limits)?;
        let changed = hook::read_after(&answer).map_err(|error| after.refused(error))?;
        report.diagnostics = hook::within(changed, selected);
        if kind.central_rules {
            report = report.central_rules(&rule_map, &versions);
        }
    }
    let report = with_sources(report, &loaded.root);
    if let Some(aside) = aside {
        // An interrupt that arrived between two provider runs is a failure of the run too.
        if interrupt::requested() {
            return Err(DiagnoseError::Interrupted);
        }
        // A fix that did not end normally is not staged: what it wrote may be half of its work.
        aside.finish(mode == Mode::Fix && fix_ended_normally)?;
    }
    Ok(Diagnosed {
        report,
        json,
        sarif,
    })
}

/// Refuses a staged run whose providers cannot be limited to the files it is about: a
/// workspace-scoped provider reads and checks everything, the unstaged and the untracked too.
fn limited_to_selection(
    codebase: &Codebase,
    intention: &str,
    plan: &Plan<'_>,
    selection: Option<&[String]>,
) -> Result<(), DiagnoseError> {
    let refused = |adapter: &Adapter| DiagnoseError::StagedNotLimited {
        adapter: adapter.name().to_owned(),
        intention: intention.to_owned(),
    };
    match plan {
        Plan::Single(adapter) => Err(refused(adapter)),
        Plan::Routed => {
            let routing = route(codebase, intention, selection.unwrap_or_default())?;
            for routed in routing.routes() {
                let adapter = codebase
                    .adapter(routed.adapter())
                    .ok_or_else(|| DiagnoseError::NotLoaded(routed.adapter().to_owned()))?;
                if scope_of(adapter, intention) != Some(Tool::Files) {
                    return Err(refused(adapter));
                }
            }
            Ok(())
        }
    }
}

mod fixes;
mod versions;

/// How the intention runs.
enum Plan<'a> {
    /// The one adapter the intention names alone, run once with no file list.
    Single(&'a Adapter),
    /// The selection is routed by file type, and each adapter that got files runs once.
    Routed,
}

/// Whether the intention is routed: it has a default or an exception, or the adapter it names
/// alone needs a file list, which only the selection can give.
fn plan<'a>(codebase: &'a Codebase, intention: &str) -> Result<Plan<'a>, DiagnoseError> {
    let config = codebase.config();
    let routes = config.defaults(intention).next().is_some()
        || config.exceptions(intention).next().is_some();
    match codebase.adapter_for(intention) {
        Some(adapter) if !routes && scope_of(adapter, intention) == Some(Tool::Workspace) => {
            Ok(Plan::Single(adapter))
        }
        // Named alone, it covers only the languages it declares: with none, nothing would run
        // and the run would pass.
        Some(adapter)
            if !routes
                && adapter
                    .intention(intention)
                    .is_some_and(|served| served.languages().next().is_none()) =>
        {
            Err(DiagnoseError::NoLanguages {
                adapter: adapter.name().to_owned(),
                intention: intention.to_owned(),
            })
        }
        Some(_) => Ok(Plan::Routed),
        None if routes => Ok(Plan::Routed),
        None => Err(DiagnoseError::NoAdapter {
            intention: intention.to_owned(),
        }),
    }
}

fn scope_of(adapter: &Adapter, intention: &str) -> Option<Tool> {
    adapter.intention(intention).map(|served| served.scope())
}

/// What the providers found, before a hook may change it.
struct Provided {
    diagnostics: Vec<Diagnostic>,
    files_checked: u32,
    /// Whether a workspace-scoped provider ran and gave no count of files.
    files_unknown: bool,
    duration_ms: u64,
    /// The files no adapter covered, with their types.
    uncovered: Vec<(String, String)>,
    /// The providers that gave no result.
    failed: Vec<FailedProvider>,
    /// The providers that ran in several batches, with how many.
    batched: Vec<(String, u32)>,
}

impl Provided {
    fn into_report(self) -> Report {
        let report = Report::new(env!("CARGO_PKG_VERSION"), self.diagnostics)
            .files_checked(self.files_checked)
            .duration_ms(self.duration_ms);
        let report = if self.files_unknown {
            report.files_checked_unknown()
        } else {
            report
        };
        let report = self
            .uncovered
            .into_iter()
            .fold(report, |report, (path, file_type)| {
                report.uncovered(path, file_type)
            });
        let report = self
            .batched
            .into_iter()
            .fold(report, |report, (adapter, batches)| {
                report.batched(adapter, batches)
            });
        self.failed
            .into_iter()
            .fold(report, |report, failed| report.failed(failed))
    }
}

/// Routes the `files`, runs each adapter that got files once, in name order, and merges what
/// they found. A finding is kept only on a file routed to the adapter that reported it: what a
/// provider prints is not trusted to name its own files. A provider that gives no result is
/// recorded in the result and the next one runs (CB-64); any other error ends the run.
fn run_routed(
    root: &Path,
    codebase: &Codebase,
    intention: &str,
    files: &[String],
    limits: Limits,
    budget: usize,
) -> Result<Provided, DiagnoseError> {
    let routing = route(codebase, intention, files)?;
    let started = Instant::now();
    let mut merged = Provided {
        diagnostics: Vec::new(),
        files_checked: 0,
        files_unknown: false,
        duration_ms: 0,
        uncovered: routing
            .uncovered()
            .iter()
            .map(|path| {
                let file_type = FileType::of_path(path).map_or(UNKNOWN_TYPE, FileType::as_str);
                (path.clone(), file_type.to_owned())
            })
            .collect(),
        failed: Vec::new(),
        batched: Vec::new(),
    };
    for routed in routing.routes() {
        let adapter = codebase
            .adapter(routed.adapter())
            .ok_or_else(|| DiagnoseError::NotLoaded(routed.adapter().to_owned()))?;
        let provided = match check(root, adapter, intention, routed.files(), limits, budget) {
            Ok(provided) => provided,
            Err(DiagnoseError::Provider(failed)) => {
                // The next providers run: their findings do not depend on this one.
                eprintln!(
                    "codebase: {intention}: {}",
                    DiagnoseError::Provider(failed.clone())
                );
                merged.failed.push(failed);
                continue;
            }
            Err(error) => return Err(error),
        };
        let own: BTreeSet<String> = routed.files().iter().cloned().collect();
        // A finding with no file is kept, as for a hook: it is on no file a route could exclude.
        merged
            .diagnostics
            .extend(hook::within(provided.diagnostics, &own));
        merged.files_checked = merged.files_checked.saturating_add(provided.files_checked);
        merged.files_unknown |= provided.files_unknown;
        merged.batched.extend(provided.batched);
    }
    merged.duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    Ok(merged)
}

/// Runs the provider on `files` and reads what it printed. A workspace-scoped provider runs
/// once and gets no file list. A file-scoped one runs once with every file while its command
/// line fits the `budget`, and past it once per batch, one after the other (decision CB-65):
/// the batches' findings and `files_checked` are merged. A batch that fails is the failure of the
/// provider, and so is a file that alone passes the budget.
fn check(
    root: &Path,
    adapter: &Adapter,
    intention: &str,
    files: &[String],
    limits: Limits,
    budget: usize,
) -> Result<Provided, DiagnoseError> {
    if scope_of(adapter, intention) != Some(Tool::Files) {
        return check_once(root, adapter, intention, files, limits);
    }
    let granted = adapter.require(intention, &[Capability::Check])?;
    // Without files the placeholder is gone: what is left is the part of the line that every
    // batch pays.
    let fixed_args = granted.check_args_for(&[]).unwrap_or_default();
    let fixed = batches::fixed_cost(adapter.executable(), &fixed_args);
    let batches = batches::split(fixed, files, budget).map_err(|too_long| {
        DiagnoseError::Provider(FailedProvider {
            adapter: adapter.name().to_owned(),
            command: command_line(adapter.executable(), &fixed_args),
            reason: reason::START,
            message: format!(
                "cannot be started: the path `{}` alone makes a command line of {} bytes, past \
                 the budget of {budget} bytes, so no batch of files can hold it",
                too_long.file, too_long.cost
            ),
        })
    })?;
    let count = batches.len();
    let mut provided = Provided {
        diagnostics: Vec::new(),
        files_checked: 0,
        files_unknown: false,
        duration_ms: 0,
        uncovered: Vec::new(),
        failed: Vec::new(),
        batched: Vec::new(),
    };
    // A provider that follows what a file declares (rustfmt prints a module with its parent)
    // can report one file in several batches: it is one finding, as the id of a finding says.
    // Only a finding that an earlier batch reported is dropped; all the findings of one output
    // are kept, even two of one rule at one place, which the provider printed on purpose.
    // A format finding is one per file, whatever line it gives: a file printed under two
    // configurations is one (CB-191).
    let by_file = granted.output() == OutputFormat::RustfmtDiff;
    let mut seen: HashSet<String> = HashSet::new();
    for batch in batches {
        let batch: Vec<String> = batch.into_iter().map(str::to_owned).collect();
        let next = check_once(root, adapter, intention, &batch, limits)?;
        let new: Vec<Diagnostic> = next
            .diagnostics
            .into_iter()
            .filter(|diagnostic| !seen.contains(&identity(diagnostic, by_file)))
            .collect();
        seen.extend(new.iter().map(|diagnostic| identity(diagnostic, by_file)));
        provided.diagnostics.extend(new);
        provided.files_checked = provided.files_checked.saturating_add(next.files_checked);
        provided.files_unknown |= next.files_unknown;
        provided.duration_ms = provided.duration_ms.saturating_add(next.duration_ms);
    }
    if count > 1 {
        provided.batched.push((
            adapter.name().to_owned(),
            u32::try_from(count).unwrap_or(u32::MAX),
        ));
    }
    Ok(provided)
}

/// What the id of a finding in the JSON document is made of: the provider, the rule and the
/// place. Two findings with the same identity are one. A finding with no location has nothing
/// to tell it from another of its rule but its message, which then takes part; a format finding
/// (`by_file`) is one per file, so its line does not.
fn identity(diagnostic: &Diagnostic, by_file: bool) -> String {
    let mut key = format!("{}\0{}", diagnostic.provider, diagnostic.rule);
    if let Some(location) = &diagnostic.location {
        key.push('\0');
        key.push_str(&location.path);
        if let (Some(region), false) = (location.region, by_file) {
            let column = region.start_column.map_or(0, NonZeroU32::get);
            key.push_str(&format!("\0{}:{column}", region.start_line));
        }
    } else {
        key.push('\0');
        key.push_str(&diagnostic.message);
    }
    key
}

/// A provider run that gave no result, as the error of the run.
fn provider_failure(
    adapter: &Adapter,
    command: &str,
    reason: &'static str,
    message: String,
) -> DiagnoseError {
    DiagnoseError::Provider(FailedProvider {
        adapter: adapter.name().to_owned(),
        command: command.to_owned(),
        reason,
        message,
    })
}

/// Runs the provider of `adapter` with `args` at the root, within the limits, or says why it gave
/// no result: it cannot be found or started, passed the timeout or the output limit.
fn start(
    root: &Path,
    adapter: &Adapter,
    args: &[String],
    command: &str,
    limits: Limits,
) -> Result<runner::Finished, DiagnoseError> {
    let mut provider = Command::new(adapter.executable());
    provider.args(args).current_dir(root);
    let bounds = runner::Limits {
        timeout: limits.timeout(),
        output_bytes: usize::try_from(limits.output_bytes()).unwrap_or(usize::MAX),
    };
    let failure =
        |reason: &'static str, message: String| provider_failure(adapter, command, reason, message);
    runner::run(provider, bounds).map_err(|error| match error {
        RunError::Start(source) if source.kind() == std::io::ErrorKind::NotFound => failure(
            reason::NOT_FOUND,
            format!(
                "cannot be found: install `{}` or put it on the PATH, or change `executable` in {}",
                adapter.executable(),
                adapter_file(adapter.name()).display()
            ),
        ),
        RunError::Start(source) => failure(reason::START, format!("cannot be started: {source}")),
        RunError::TimedOut { exited } => failure(
            reason::TIMEOUT,
            format!(
                "{}; it was stopped: raise `limits.timeout_seconds` in {} if it needs longer",
                if exited {
                    format!(
                        "exited, but a process it started kept its output open past the timeout \
                         of {} s",
                        limits.timeout_seconds()
                    )
                } else {
                    format!(
                        "did not end within the timeout of {} s",
                        limits.timeout_seconds()
                    )
                },
                config_file().display()
            ),
        ),
        RunError::OutputLimit => failure(
            reason::OUTPUT_LIMIT,
            format!(
                "printed more than the output limit of {} MiB on stdout; it was stopped: raise \
                 `limits.output_mib` in {}",
                limits.output_mib(),
                config_file().display()
            ),
        ),
        RunError::Io(source) => {
            failure(reason::UNREADABLE, format!("cannot be followed: {source}"))
        }
        RunError::Interrupted => DiagnoseError::Interrupted,
    })
}

/// Runs the provider once with the `check` arguments for `files` within the limits and reads
/// what it printed.
fn check_once(
    root: &Path,
    adapter: &Adapter,
    intention: &str,
    files: &[String],
    limits: Limits,
) -> Result<Provided, DiagnoseError> {
    let granted = adapter.require(intention, &[Capability::Check])?;
    // `require` granted `check`, so its arguments are there; an empty list would be refused
    // by the adapter's parser.
    let args = granted.check_args_for(files).unwrap_or_default();
    let command = command_line(adapter.executable(), &args);
    let started = Instant::now();
    let failure = |reason: &'static str, message: String| {
        provider_failure(adapter, &command, reason, message)
    };
    let output = start(root, adapter, &args, &command, limits)?;
    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let status = output.code.map_or(Status::Killed, Status::Exited);
    // A provider may print paths in full (rustfmt does, links resolved): the reader judges them
    // against the root as the provider sees it.
    let resolved = std::fs::canonicalize(root)
        .map_err(|error| error.to_string())
        .and_then(|resolved| {
            resolved
                .to_str()
                .map(str::to_owned)
                .ok_or_else(|| "its path is not UTF-8".to_owned())
        })
        .map_err(|why| {
            failure(
                reason::UNREADABLE,
                format!("the root cannot be resolved: {why}"),
            )
        })?;
    let asked = Asked {
        root: &resolved,
        files,
    };
    let findings = output::read(
        granted.output(),
        adapter.provider(),
        status,
        &output.stdout,
        &asked,
    )
    .map_err(|source| {
        let reason = match source {
            OutputError::Failed(_) => reason::EXIT_CODE,
            OutputError::FindingsMissing
            | OutputError::Empty
            | OutputError::NotUtf8 { .. }
            | OutputError::Malformed { .. } => reason::UNREADABLE,
        };
        failure(
            reason,
            format!("{source}{}", stderr_excerpt(&output.stderr)),
        )
    })?;
    Ok(Provided {
        diagnostics: findings.diagnostics,
        files_checked: findings.files_checked,
        files_unknown: findings.files_checked == 0
            && scope_of(adapter, intention) == Some(Tool::Workspace),
        duration_ms,
        uncovered: Vec::new(),
        failed: Vec::new(),
        batched: Vec::new(),
    })
}

/// The result with the text of the files its findings point to. A path that resolves outside the
/// root (a link) is not read: the report notes the refusal instead.
fn with_sources(mut report: Report, root: &Path) -> Report {
    let paths: BTreeSet<String> = report
        .diagnostics
        .iter()
        .filter_map(|diagnostic| diagnostic.location.as_ref())
        .map(|location| location.path.clone())
        .collect();
    let canonical_root = std::fs::canonicalize(root).ok();
    for path in paths {
        // The paths were checked, whoever gave them (`output::read` or `hook::read_after`
        // refuse any that is absolute or has a `..` segment, whatever the format), but a link
        // under the root can still point out of it, so the file is read through its resolved
        // path, which must be under the root. A file that cannot be read is shown without its
        // excerpt.
        let Ok(resolved) = std::fs::canonicalize(root.join(&path)) else {
            continue;
        };
        if !canonical_root
            .as_ref()
            .is_some_and(|root| resolved.starts_with(root))
        {
            report = report.refused_source(path);
        } else if let Ok(text) = std::fs::read_to_string(&resolved) {
            report = report.source(path, text);
        }
    }
    report
}

/// How many arguments an error message shows: a file-scoped provider gets every file of the
/// run on its command line, which would fill the terminal with paths.
const SHOWN_ARGUMENTS: usize = 8;

/// The command as a person would type it, an argument with white space quoted, cut after the
/// first [`SHOWN_ARGUMENTS`] arguments with a count of those left out.
fn command_line(executable: &str, args: &[String]) -> String {
    let shown = args.iter().take(SHOWN_ARGUMENTS).map(String::as_str);
    let mut line = std::iter::once(executable)
        .chain(shown)
        .map(|word| {
            if word.chars().any(char::is_whitespace) {
                format!("\"{word}\"")
            } else {
                word.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    let left_out = args.len().saturating_sub(SHOWN_ARGUMENTS);
    if left_out > 0 {
        line.push_str(&format!(" ... ({left_out} more arguments)"));
    }
    line
}

fn config_file() -> PathBuf {
    Path::new(FOLDER).join(CONFIG_FILE)
}

fn adapter_file(name: &str) -> PathBuf {
    Path::new(FOLDER)
        .join(ADAPTERS_FOLDER)
        .join(format!("{name}.{ADAPTER_EXTENSION}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use codebase_core::diagnostics::{Location, Region, Severity};

    /// `codebase lint`, as the lint crate gives it: the runtime knows no intention.
    const LINT: Kind = Kind {
        intention: "lint",
        changed: false,
        command: "codebase lint",
        central_rules: true,
        sarif: true,
        unsafe_fixes: true,
        workspace_fix: true,
        max_passes: MAX_FIX_PASSES,
    };

    /// The runner stops and reaps every child of the process that its run did not start (it is a
    /// subreaper), so unit tests that start providers must not overlap: one would reap the
    /// provider of another ("No child processes"). Each takes this lock first.
    fn serial() -> std::sync::MutexGuard<'static, ()> {
        static SPAWNING: std::sync::Mutex<()> = std::sync::Mutex::new(());
        SPAWNING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The file-scoped stand-in provider, an example that `cargo test` builds.
    fn standin() -> PathBuf {
        let exe = std::env::current_exe().unwrap();
        let path = exe
            .parent()
            .and_then(Path::parent)
            .unwrap()
            .join("examples")
            .join(format!("standin_scoped{}", std::env::consts::EXE_SUFFIX));
        assert!(
            path.is_file(),
            "{} is missing: the stand-ins are examples, built by `cargo test`",
            path.display()
        );
        path
    }

    fn files_adapter() -> Adapter {
        Adapter::parse(&format!(
            "name = \"ts-files\"\nprovider = \"standin-files\"\nexecutable = '{}'\n\n\
             [intentions.lint]\noutput = \"codebase-lines\"\n\
             capabilities = [\"check\", \"files\", \"position\", \"rule\"]\n\
             scope = \"files\"\ncheck = [\"--check\", \"--files\", \"--\", \"{{files}}\"]\n\
             languages = [\"typescript\"]\n",
            standin().display()
        ))
        .unwrap()
    }

    fn names(count: usize) -> Vec<String> {
        (0..count).map(|n| format!("src/file{n:02}.ts")).collect()
    }

    /// The budget that holds the line of this adapter with `count` files of `names`.
    fn budget_for(adapter: &Adapter, count: usize) -> usize {
        let granted = adapter
            .require(LINT.intention, &[Capability::Check])
            .unwrap();
        let fixed =
            batches::fixed_cost(adapter.executable(), &granted.check_args_for(&[]).unwrap());
        fixed + count * batches::fixed_cost("", &names(1))
    }

    fn found(provided: &Provided) -> Vec<String> {
        let mut paths: Vec<String> = provided
            .diagnostics
            .iter()
            .filter_map(|diagnostic| diagnostic.location.as_ref())
            .map(|location| location.path.clone())
            .collect();
        paths.sort();
        paths
    }

    #[test]
    fn a_list_that_fits_the_budget_is_one_run_and_is_not_reported_as_batched() {
        let _serial = serial();
        let adapter = files_adapter();
        let files = names(5);
        let provided = check(
            Path::new("."),
            &adapter,
            LINT.intention,
            &files,
            Limits::default(),
            budget_for(&adapter, 5),
        )
        .unwrap();
        assert_eq!(provided.files_checked, 5);
        assert_eq!(found(&provided), files);
        assert!(provided.batched.is_empty());
    }

    #[test]
    fn a_list_past_the_budget_runs_in_batches_whose_results_are_merged() {
        let _serial = serial();
        let adapter = files_adapter();
        let files = names(5);
        let provided = check(
            Path::new("."),
            &adapter,
            LINT.intention,
            &files,
            Limits::default(),
            budget_for(&adapter, 2),
        )
        .unwrap();
        // Every file was checked once, whichever batch it was in.
        assert_eq!(provided.files_checked, 5);
        assert_eq!(found(&provided), files);
        assert_eq!(provided.batched, vec![("ts-files".to_owned(), 3)]);
    }

    #[test]
    fn a_file_that_alone_passes_the_budget_fails_the_provider_and_is_named() {
        let _serial = serial();
        let adapter = files_adapter();
        let files = names(3);
        let Err(DiagnoseError::Provider(failed)) = check(
            Path::new("."),
            &adapter,
            LINT.intention,
            &files,
            Limits::default(),
            budget_for(&adapter, 0),
        ) else {
            panic!("the run should have failed");
        };
        assert_eq!(failed.adapter, "ts-files");
        assert_eq!(failed.reason, reason::START);
        assert!(
            failed.message.contains("src/file00.ts"),
            "{}",
            failed.message
        );
        // The command shown is the fixed part: it does not echo the list.
        assert!(!failed.command.contains("file01"), "{}", failed.command);
    }

    /// The stand-in that prints two findings of one rule at one place with different messages.
    fn dup_adapter() -> Adapter {
        let exe = std::env::current_exe().unwrap();
        let path = exe
            .parent()
            .and_then(Path::parent)
            .unwrap()
            .join("examples")
            .join(format!("standin_dup{}", std::env::consts::EXE_SUFFIX));
        assert!(
            path.is_file(),
            "{} is missing: the stand-ins are examples, built by `cargo test`",
            path.display()
        );
        Adapter::parse(&format!(
            "name = \"dup\"\nprovider = \"standin-dup\"\nexecutable = '{}'\n\n\
             [intentions.lint]\noutput = \"codebase-json\"\n\
             capabilities = [\"check\", \"files\", \"position\", \"rule\"]\n\
             scope = \"files\"\ncheck = [\"--\", \"{{files}}\"]\nlanguages = [\"typescript\"]\n",
            path.display()
        ))
        .unwrap()
    }

    fn messages(provided: &Provided) -> Vec<&str> {
        provided
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.message.as_str())
            .collect()
    }

    #[test]
    fn two_findings_of_one_output_at_one_place_are_both_kept() {
        let _serial = serial();
        let adapter = dup_adapter();
        let files = vec!["src/x.ts".to_owned()];
        let provided = check(
            Path::new("."),
            &adapter,
            LINT.intention,
            &files,
            Limits::default(),
            batches::budget(),
        )
        .unwrap_or_else(|error| panic!("the stand-in failed: {error}"));
        assert_eq!(
            messages(&provided),
            ["first problem", "second, different problem"]
        );
    }

    #[test]
    fn a_finding_an_earlier_batch_reported_is_dropped_and_the_findings_of_one_output_are_not() {
        let _serial = serial();
        // Each batch prints the same two findings, as a file printed in two batches would: the
        // second batch adds nothing, and the first keeps both of its own.
        let adapter = dup_adapter();
        let files = vec!["src/x.ts".to_owned(), "src/y.ts".to_owned()];
        let granted = adapter
            .require(LINT.intention, &[Capability::Check])
            .unwrap();
        let fixed =
            batches::fixed_cost(adapter.executable(), &granted.check_args_for(&[]).unwrap());
        let budget = fixed + batches::fixed_cost("", &files[..1]);
        let provided = check(
            Path::new("."),
            &adapter,
            LINT.intention,
            &files,
            Limits::default(),
            budget,
        )
        .unwrap_or_else(|error| panic!("the stand-in failed: {error}"));
        assert_eq!(provided.batched, vec![("dup".to_owned(), 2)]);
        assert_eq!(
            messages(&provided),
            ["first problem", "second, different problem"]
        );
    }

    /// A copy of a two-file crate under the target folder of the clone, so that rustup finds the
    /// clone's `rust-toolchain.toml`: `src/a.rs` is formatted and declares `src/c.rs`, which is
    /// not.
    fn module_crate(name: &str) -> PathBuf {
        let exe = std::env::current_exe().unwrap();
        let root = exe
            .ancestors()
            .nth(3)
            .unwrap()
            .join("tmp")
            .join("lint-batches")
            .join(name);
        if root.exists() {
            std::fs::remove_dir_all(&root).unwrap();
        }
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("rustfmt.toml"), "edition = \"2024\"\n").unwrap();
        std::fs::write(root.join("src/a.rs"), "mod c;\n").unwrap();
        std::fs::write(root.join("src/c.rs"), "pub fn  c( ){ }\n").unwrap();
        root
    }

    fn rustfmt_adapter() -> Adapter {
        Adapter::parse(
            "name = \"rustfmt\"\nprovider = \"rustfmt\"\nexecutable = \"rustfmt\"\n\n\
             [intentions.format]\noutput = \"rustfmt-diff\"\n\
             capabilities = [\"check\", \"files\", \"position\"]\nscope = \"files\"\n\
             check = [\"--check\", \"-v\", \"--color\", \"never\", \"--\", \"{files}\"]\n\
             languages = [\"rust\"]\n",
        )
        .unwrap()
    }

    #[test]
    fn a_file_printed_in_two_batches_is_one_finding() {
        let _serial = serial();
        // The first batch holds `a.rs`, and rustfmt prints its module `c.rs`; the second holds
        // `c.rs`, which it prints as a file of its own: the same file twice.
        let root = module_crate("module-in-two-batches");
        let adapter = rustfmt_adapter();
        let files = vec!["src/a.rs".to_owned(), "src/c.rs".to_owned()];
        let granted = adapter.require("format", &[Capability::Check]).unwrap();
        let fixed =
            batches::fixed_cost(adapter.executable(), &granted.check_args_for(&[]).unwrap());
        let budget = fixed + batches::fixed_cost("", &files[..1]);
        let provided = check(&root, &adapter, "format", &files, Limits::default(), budget)
            .unwrap_or_else(|_| panic!("rustfmt failed"));
        assert_eq!(provided.batched, vec![("rustfmt".to_owned(), 2)]);
        assert_eq!(found(&provided), vec!["src/c.rs".to_owned()]);
        let report = provided.into_report();
        assert_eq!(report.summary().errors, 1);
        let ids: BTreeSet<String> = report
            .diagnostics
            .iter()
            .map(|diagnostic| format!("{:?}", diagnostic.location))
            .collect();
        assert_eq!(ids.len(), 1);
    }

    #[test]
    fn a_file_printed_in_two_batches_under_two_configurations_is_one_finding() {
        let _serial = serial();
        // `a.rs` declares `sub/m.rs`, which has a `rustfmt.toml` of its own: batch one prints it
        // under the root's configuration (first change on line 1), batch two under its own
        // (first change on line 2). One file, one finding, whichever line each batch gives.
        let root = module_crate("module-two-configurations");
        std::fs::write(root.join("rustfmt.toml"), "tab_spaces = 2\n").unwrap();
        std::fs::create_dir_all(root.join("src/sub")).unwrap();
        std::fs::write(
            root.join("src/sub/rustfmt.toml"),
            "tab_spaces = 4\nmax_width = 40\n",
        )
        .unwrap();
        std::fs::write(root.join("src/a.rs"), "#[path = \"sub/m.rs\"]\nmod m;\n").unwrap();
        std::fs::write(
            root.join("src/sub/m.rs"),
            "pub fn ok() -> i32 {\n    0\n}\n\npub const LONG: [i32; 3] = [1000000, 2000000, 3000000];\n",
        )
        .unwrap();
        std::fs::remove_file(root.join("src/c.rs")).unwrap();
        let adapter = rustfmt_adapter();
        let files = vec!["src/a.rs".to_owned(), "src/sub/m.rs".to_owned()];
        let granted = adapter.require("format", &[Capability::Check]).unwrap();
        let fixed =
            batches::fixed_cost(adapter.executable(), &granted.check_args_for(&[]).unwrap());
        // The budget holds the longest path alone, never the two together: two batches.
        let budget = fixed + batches::fixed_cost("", &files[1..]);
        let provided = check(&root, &adapter, "format", &files, Limits::default(), budget)
            .unwrap_or_else(|error| panic!("rustfmt failed: {error}"));
        assert_eq!(provided.batched, vec![("rustfmt".to_owned(), 2)]);
        assert_eq!(found(&provided), vec!["src/sub/m.rs".to_owned()]);
    }

    fn located(rule: &str, message: &str, path: Option<&str>, line: u32) -> Diagnostic {
        let diagnostic = Diagnostic::new("p", rule, Severity::Warning, message);
        match path {
            Some(path) => diagnostic
                .at(Location::file(path).region(Region::line(NonZeroU32::new(line).unwrap()))),
            None => diagnostic,
        }
    }

    #[test]
    fn two_findings_with_no_location_and_two_messages_are_two_findings() {
        // A finding with no location (cargo-json makes them) is told from another of its rule
        // by its message: a later batch printing a different one adds it.
        let first = located("cfg", "unexpected cfg `a`", None, 0);
        let other = located("cfg", "unexpected cfg `b`", None, 0);
        assert_ne!(identity(&first, false), identity(&other, false));
        // The same finding printed again is still one, and a located one is still told by its place.
        assert_eq!(identity(&first, false), identity(&first.clone(), false));
        let at_one = located("r", "m", Some("a.rs"), 1);
        let at_two = located("r", "other message", Some("a.rs"), 1);
        assert_eq!(identity(&at_one, false), identity(&at_two, false));
        assert_ne!(
            identity(&at_one, false),
            identity(&located("r", "m", Some("a.rs"), 2), false)
        );
        // A format finding is one per file: its line does not tell two apart.
        assert_eq!(
            identity(&located("r", "m", Some("a.rs"), 1), true),
            identity(&located("r", "m", Some("a.rs"), 9), true)
        );
    }

    #[test]
    fn a_long_command_line_is_cut_and_counted() {
        let args: Vec<String> = (0..20_000).map(|n| format!("src/file{n}.rs")).collect();
        let line = command_line("tool", &args);
        assert!(line.len() < 200, "{} bytes", line.len());
        assert!(line.starts_with("tool src/file0.rs "), "{line}");
        assert!(line.ends_with("(19992 more arguments)"), "{line}");
        assert!(!line.contains("src/file8.rs"), "{line}");
    }

    #[test]
    fn a_short_command_line_is_shown_whole() {
        let args = vec!["check".to_owned(), "a b.rs".to_owned()];
        assert_eq!(command_line("tool", &args), "tool check \"a b.rs\"");
    }
}
