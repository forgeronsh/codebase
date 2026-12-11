//! `codebase lint` with several providers end to end: the polyglot fixture (a napi-rs shaped
//! repository), routed to two stand-in providers that run (`examples/standin_scoped.rs`): one
//! scoped to the workspace for rust, one scoped to files for typescript. Each stand-in logs its
//! runs to a file outside the copy, so that the tests count them and read what each received.
//!
//! The repositories are copied under `CARGO_TARGET_TMPDIR`, so a run leaves the clone untouched.

// The helpers are test code too: the lints that allow unwrap in tests see them through this.
#![cfg(test)]

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

/// The variables with which git finds a repository: a hook that runs the tests sets some of
/// them, which would point git at the clone instead of the copy.
const GIT_LOCATION: [&str; 5] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
];

/// The rust files of the fixture, which the workspace stand-in finds by itself.
const RUST_FILES: [&str; 2] = ["crates/core-node/src/lib.rs", "crates/core/src/lib.rs"];

/// The typescript files of the fixture, in three projects.
const TYPESCRIPT_FILES: [&str; 3] = [
    "apps/web/src/main.ts",
    "crates/core-node/src/binding.ts",
    "packages/ui/src/index.ts",
];

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn standins() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let folder = exe
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .join("examples");
    let probe = folder.join(format!("standin_scoped{}", std::env::consts::EXE_SUFFIX));
    assert!(
        probe.is_file(),
        "{} is missing: the stand-in providers are examples, built by `cargo test` \
         (or `cargo build -p codebase-cli --examples`)",
        probe.display()
    );
    folder
}

struct Repo {
    root: PathBuf,
    log: PathBuf,
    env: Vec<(&'static str, String)>,
}

impl Repo {
    /// A copy of the polyglot fixture routed to the two stand-ins, a git repository whose
    /// files are not yet added.
    fn new(test: &str) -> Self {
        let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join("multi");
        let root = base.join(test);
        let log = base.join(format!("{test}.log"));
        if root.exists() {
            fs::remove_dir_all(&root).unwrap();
        }
        if log.exists() {
            fs::remove_file(&log).unwrap();
        }
        copy_tree(&fixtures().join("polyglot"), &root);
        fs::remove_dir_all(root.join(".codebase")).unwrap();
        copy_tree(
            &fixtures().join("polyglot-standins"),
            &root.join(".codebase"),
        );
        let mut git = Command::new("git");
        git.args(["init", "-q"]).current_dir(&root);
        for name in GIT_LOCATION {
            git.env_remove(name);
        }
        assert!(git.status().unwrap().success());
        Self {
            root,
            log,
            env: Vec::new(),
        }
    }

    fn set(&mut self, name: &'static str, value: &str) {
        self.env.push((name, value.to_owned()));
    }

    fn lint(&self, args: &[&str]) -> Run {
        let mut all = vec![standins()];
        if let Some(rest) = std::env::var_os("PATH") {
            all.extend(std::env::split_paths(&rest));
        }
        let path: OsString = std::env::join_paths(all).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_codebase"));
        command
            .arg("lint")
            .args(args)
            .current_dir(&self.root)
            .env("PATH", path)
            .env("NO_COLOR", "1")
            .env_remove("FORCE_COLOR")
            .env_remove("CLICOLOR_FORCE")
            .env("STANDIN_LOG", &self.log);
        for (name, value) in &self.env {
            command.env(name, value);
        }
        Run::from(command.output().unwrap())
    }

    /// One entry per run of a stand-in: its mode, then the files it received.
    fn runs(&self) -> Vec<Vec<String>> {
        fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .map(|line| line.split('\t').map(str::to_owned).collect())
            .collect()
    }
}

#[derive(Debug)]
struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl From<Output> for Run {
    fn from(output: Output) -> Self {
        Self {
            code: output.status.code(),
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
        }
    }
}

impl Run {
    fn document(&self) -> Value {
        serde_json::from_str(&self.stdout)
            .unwrap_or_else(|error| panic!("not JSON ({error}): {self:?}"))
    }
}

/// The findings of a document as `(provider, rule, path)`, in the document's order.
fn findings(document: &Value) -> Vec<(String, String, String)> {
    document["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|diagnostic| {
            let text = |value: &Value| value.as_str().unwrap().to_owned();
            (
                text(&diagnostic["provider"]),
                text(&diagnostic["rule"]),
                text(&diagnostic["location"]["path"]),
            )
        })
        .collect()
}

fn strings(files: &[&str]) -> Vec<String> {
    files.iter().map(|file| (*file).to_owned()).collect()
}

#[test]
fn one_document_holds_the_findings_of_both_providers_and_each_ran_once() {
    let repo = Repo::new("once");
    let run = repo.lint(&["--json"]);
    // The file-scoped stand-in reports errors.
    assert_eq!(run.code, Some(1), "{run:?}");
    let document = run.document();
    let found = findings(&document);
    let by = |provider: &str| -> BTreeSet<String> {
        found
            .iter()
            .filter(|(name, _, _)| name == provider)
            .map(|(_, _, path)| path.clone())
            .collect()
    };
    assert_eq!(
        by("standin-workspace"),
        strings(&RUST_FILES).into_iter().collect()
    );
    assert_eq!(
        by("standin-files"),
        strings(&TYPESCRIPT_FILES).into_iter().collect()
    );
    assert_eq!(
        found.len(),
        RUST_FILES.len() + TYPESCRIPT_FILES.len(),
        "{found:?}"
    );
    // Two rust crates and three typescript projects, and two runs.
    let runs = repo.runs();
    assert_eq!(runs.len(), 2, "{runs:?}");
    for mode in ["workspace", "files"] {
        let count = runs.iter().filter(|run| run[0] == mode).count();
        assert_eq!(count, 1, "{mode} ran {count} times: {runs:?}");
    }
    let providers: Vec<&str> = document["summary"]["providers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|provider| provider["name"].as_str().unwrap())
        .collect();
    assert_eq!(providers, ["standin-files", "standin-workspace"]);
}

#[test]
fn the_file_scoped_provider_gets_its_files_in_one_run_and_the_other_none() {
    let repo = Repo::new("files");
    let run = repo.lint(&["--json"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    let runs = repo.runs();
    let files = runs.iter().find(|run| run[0] == "files").unwrap();
    assert_eq!(&files[1..], strings(&TYPESCRIPT_FILES), "{runs:?}");
    // Nothing but the mode: no file list for the workspace-scoped provider.
    let workspace = runs.iter().find(|run| run[0] == "workspace").unwrap();
    assert_eq!(workspace.len(), 1, "{runs:?}");
}

#[test]
fn a_finding_on_a_file_not_routed_to_the_provider_is_not_reported() {
    let mut repo = Repo::new("strays");
    // The workspace stand-in reports on a typescript file, a markdown file, a file the
    // selection does not hold and one that does but belongs to the other provider's type; the
    // file-scoped one on a rust file and on the same missing file.
    repo.set(
        "STANDIN_STRAY_WORKSPACE",
        "apps/web/src/main.ts,README.md,ghost.rs",
    );
    repo.set("STANDIN_STRAY_FILES", "crates/core/src/lib.rs,ghost.ts");
    let run = repo.lint(&["--json"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    let found = findings(&run.document());
    assert!(
        found.iter().all(|(_, rule, _)| rule != "stray"),
        "a stray finding reached the result: {found:?}"
    );
    assert_eq!(
        found.len(),
        RUST_FILES.len() + TYPESCRIPT_FILES.len(),
        "{found:?}"
    );
}

#[test]
fn a_finding_on_a_file_the_provider_is_routed_is_kept_even_when_it_is_a_stray_name() {
    let mut repo = Repo::new("kept");
    repo.set("STANDIN_STRAY_WORKSPACE", "crates/core/src/lib.rs");
    let run = repo.lint(&["--json"]);
    let found = findings(&run.document());
    let own = found
        .iter()
        .filter(|(provider, rule, path)| {
            provider == "standin-workspace" && rule == "stray" && path == "crates/core/src/lib.rs"
        })
        .count();
    assert_eq!(own, 1, "{found:?}");
}

#[test]
fn the_document_and_the_terminal_list_the_uncovered_files_by_type() {
    let repo = Repo::new("uncovered");
    let document = repo.lint(&["--json"]).document();
    let uncovered: Vec<(String, String)> = document["uncovered"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| {
            (
                file["file_type"].as_str().unwrap().to_owned(),
                file["path"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    let of = |file_type: &str| -> Vec<&str> {
        uncovered
            .iter()
            .filter(|(kind, _)| kind == file_type)
            .map(|(_, path)| path.as_str())
            .collect()
    };
    assert_eq!(of("markdown"), ["README.md"]);
    assert_eq!(of("dockerfile"), ["Dockerfile"]);
    assert_eq!(
        of("json"),
        [
            "apps/web/package.json",
            "crates/core-node/package.json",
            "crates/core-node/tsconfig.json",
            "package.json",
            "packages/ui/package.json",
            "packages/ui/tsconfig.json",
            "apps/web/tsconfig.json",
        ]
        .iter()
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>()
    );
    // A file whose name has no known type is listed too, not skipped in silence.
    assert_eq!(of("unknown"), [".gitignore"]);
    // Nothing a provider covers is listed.
    assert!(
        uncovered
            .iter()
            .all(|(kind, _)| kind != "rust" && kind != "typescript"),
        "{uncovered:?}"
    );

    let view = repo.lint(&[]);
    assert_eq!(view.code, Some(1), "{view:?}");
    for line in [
        "no provider for markdown: 1 file",
        "no provider for dockerfile: 1 file",
        "no provider for json: 7 files",
        "no provider for unknown: 1 file",
    ] {
        assert!(view.stdout.contains(line), "{line} not in {view:?}");
    }
}

/// The `failed` entries of a document as `(adapter, reason)`, in the document's order.
fn failed(document: &Value) -> Vec<(String, String)> {
    document["failed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry["adapter"].as_str().unwrap().to_owned(),
                entry["reason"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

impl Repo {
    /// Routes the json files to a third adapter whose executable does not exist.
    fn add_missing_provider(&self) {
        let config = self.root.join(".codebase/config.toml");
        let mut text = fs::read_to_string(&config).unwrap();
        text.push_str("json = \"json-missing\"\n");
        fs::write(&config, text).unwrap();
        fs::write(
            self.root.join(".codebase/adapters/json-missing.toml"),
            "name = \"json-missing\"\nprovider = \"standin-missing\"\n\
             executable = \"standin_does_not_exist\"\n\n[intentions.lint]\n\
             output = \"codebase-lines\"\ncapabilities = [\"check\", \"position\", \"rule\"]\n\
             check = [\"--check\", \"--workspace\"]\nlanguages = [\"json\"]\n",
        )
        .unwrap();
    }

    /// Installs the stand-in hook as the `after` hook, doing `what`, and records what it got.
    fn after_hook(&mut self, what: &str) -> PathBuf {
        let record = self.root.parent().unwrap().join(format!(
            "{}-record",
            self.root.file_name().unwrap().to_string_lossy()
        ));
        fs::create_dir_all(&record).unwrap();
        let folder = self.root.join(".codebase/hooks");
        fs::create_dir_all(&folder).unwrap();
        let name = format!("lint.after{}", std::env::consts::EXE_SUFFIX);
        let standin = format!("standin_hook{}", std::env::consts::EXE_SUFFIX);
        fs::copy(standins().join(standin), folder.join(name)).unwrap();
        self.set("STANDIN_HOOK_AFTER", what);
        self.set("STANDIN_HOOK_DIR", &record.display().to_string());
        record
    }
}

#[test]
fn a_provider_that_fails_is_listed_and_the_others_still_report() {
    let mut repo = Repo::new("failed-two");
    repo.add_missing_provider();
    repo.set("STANDIN_EXIT_THREE", "files");
    let run = repo.lint(&["--json"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    let document = run.document();
    assert_eq!(document["ok"], false);
    assert_eq!(document["exit"], 2);
    // The workspace provider's findings are there; the two that failed have none.
    let found = findings(&document);
    assert_eq!(found.len(), RUST_FILES.len(), "{found:?}");
    assert!(
        found
            .iter()
            .all(|(provider, _, _)| provider == "standin-workspace")
    );
    // Ordered by adapter name, each with its command and a message.
    assert_eq!(
        failed(&document),
        [
            ("json-missing".to_owned(), "not_found".to_owned()),
            ("ts-files".to_owned(), "exit_code".to_owned()),
        ]
    );
    let entries = document["failed"].as_array().unwrap();
    assert!(
        entries[0]["command"]
            .as_str()
            .unwrap()
            .starts_with("standin_does_not_exist --check --workspace"),
        "{entries:?}"
    );
    assert!(
        entries[1]["command"]
            .as_str()
            .unwrap()
            .starts_with("standin_scoped --check --files -- ")
    );
    assert!(
        entries[1]["message"]
            .as_str()
            .unwrap()
            .contains("exited with code 3")
    );
    // stderr still names each failed adapter and its command.
    for adapter in ["json-missing", "ts-files"] {
        assert!(
            run.stderr.contains(&format!("adapter `{adapter}`")),
            "{run:?}"
        );
    }
    // Every provider was tried: a failure does not stop the next one.
    assert!(repo.runs().iter().any(|run| run[0] == "workspace"));
}

#[test]
fn the_terminal_view_prints_the_findings_then_a_line_per_failed_provider() {
    let mut repo = Repo::new("failed-view");
    repo.add_missing_provider();
    repo.set("STANDIN_EXIT_THREE", "files");
    let run = repo.lint(&[]);
    assert_eq!(run.code, Some(2), "{run:?}");
    let last = run.stdout.lines().rev().take(2).collect::<Vec<_>>();
    assert!(
        last[0].contains("ts-files gave no result (exit_code)"),
        "{run:?}"
    );
    assert!(
        last[1].contains("json-missing gave no result (not_found)"),
        "{run:?}"
    );
    let at = |needle: &str| run.stdout.find(needle).unwrap();
    assert!(
        at("workspace-rule") < at("json-missing gave no result"),
        "{run:?}"
    );
}

#[test]
fn a_provider_that_runs_past_the_timeout_is_listed_and_the_others_still_report() {
    let mut repo = Repo::new("failed-timeout");
    repo.set("STANDIN_HANG", "workspace");
    let config = repo.root.join(".codebase/config.toml");
    let mut text = fs::read_to_string(&config).unwrap();
    text.push_str("\n[limits]\ntimeout_seconds = 1\n");
    fs::write(&config, text).unwrap();
    let run = repo.lint(&["--json"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    let document = run.document();
    assert_eq!(
        failed(&document),
        [("rust-workspace".to_owned(), "timeout".to_owned())]
    );
    let found = findings(&document);
    assert_eq!(found.len(), TYPESCRIPT_FILES.len(), "{found:?}");
    assert!(run.stderr.contains("timeout of 1 s"), "{run:?}");
}

#[test]
fn a_run_with_no_failure_has_an_empty_failed_list_and_keeps_its_exit_code() {
    let repo = Repo::new("failed-none");
    let run = repo.lint(&["--json"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    let document = run.document();
    assert_eq!(document["failed"], serde_json::json!([]));
    assert_eq!(document["ok"], false);
    assert_eq!(document["exit"], 1);
    assert!(run.stderr.is_empty(), "{run:?}");
}

#[test]
fn a_failed_provider_with_nothing_else_found_still_fails_the_run() {
    let repo = Repo::new("failed-alone");
    repo.add_missing_provider();
    let config = repo.root.join(".codebase/config.toml");
    fs::write(
        &config,
        "[intentions.lint.default]\njson = \"json-missing\"\n",
    )
    .unwrap();
    let run = repo.lint(&["--json"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    let document = run.document();
    assert_eq!(document["exit"], 2);
    assert_eq!(document["ok"], false);
    assert!(document["diagnostics"].as_array().unwrap().is_empty());
    assert_eq!(failed(&document).len(), 1);
    let view = repo.lint(&[]);
    assert_eq!(view.code, Some(2), "{view:?}");
    assert!(!view.stdout.contains("✓"), "{view:?}");
    assert!(
        view.stdout
            .contains("json-missing gave no result (not_found)"),
        "{view:?}"
    );
}

#[test]
fn a_usage_error_still_gives_nothing_on_stdout_when_providers_are_broken() {
    let repo = Repo::new("failed-usage");
    repo.add_missing_provider();
    let run = repo.lint(&["--nope"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");
}

#[test]
fn an_after_hook_receives_the_failed_providers_and_cannot_clear_them() {
    let mut repo = Repo::new("failed-hook");
    repo.add_missing_provider();
    let record = repo.after_hook("claim-ok");
    let run = repo.lint(&["--json"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    let received: Value =
        serde_json::from_str(&fs::read_to_string(record.join("after.json")).unwrap()).unwrap();
    assert_eq!(received["ok"], false);
    assert_eq!(received["exit"], 2);
    assert_eq!(
        failed(&received),
        [("json-missing".to_owned(), "not_found".to_owned())]
    );
    // The hook claimed success; the result is recomputed from what it answered and what failed.
    let document = run.document();
    assert_eq!(document["ok"], false);
    assert_eq!(document["exit"], 2);
    assert_eq!(failed(&document), failed(&received));
}

#[test]
fn an_intention_with_only_defaults_and_folders_runs() {
    // The configuration names no `adapter = "..."`: it routes by type alone.
    let repo = Repo::new("defaults-only");
    let config = fs::read_to_string(repo.root.join(".codebase/config.toml")).unwrap();
    assert!(!config.contains("adapter ="), "{config}");
    let run = repo.lint(&["--json"]);
    assert!(
        !run.stderr.contains("no adapter serves"),
        "the intention is routed: {run:?}"
    );
    assert_eq!(run.code, Some(1), "{run:?}");
}

#[test]
fn an_intention_with_nothing_to_run_says_what_would_serve_it() {
    let repo = Repo::new("nothing");
    // A configuration with no `lint` at all.
    fs::write(
        repo.root.join(".codebase/config.toml"),
        "[limits]\ntimeout_seconds = 30\n",
    )
    .unwrap();
    let run = repo.lint(&["--json"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");
    assert!(run.stderr.contains("no adapter serves `lint`"), "{run:?}");
    assert!(run.stderr.contains("[intentions.lint.default]"), "{run:?}");
}

#[test]
fn nothing_routed_runs_no_provider_and_lists_every_file() {
    let repo = Repo::new("none-routed");
    fs::write(
        repo.root.join(".codebase/config.toml"),
        "[intentions.lint.default]\nrust = \"rust-workspace\"\n",
    )
    .unwrap();
    fs::remove_dir_all(repo.root.join("crates")).unwrap();
    let run = repo.lint(&["--json"]);
    // No rust file left: the provider has nothing to check, so it does not run.
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(repo.runs().is_empty(), "{:?}", repo.runs());
    assert!(!run.document()["uncovered"].as_array().unwrap().is_empty());
}

#[test]
fn the_before_hook_narrows_what_is_routed_and_what_is_listed_uncovered() {
    let mut repo = Repo::new("hook");
    let folder = repo.root.join(".codebase/hooks");
    fs::create_dir_all(&folder).unwrap();
    let hook = standins().join(format!("standin_hook{}", std::env::consts::EXE_SUFFIX));
    fs::copy(
        hook,
        folder.join(format!("lint.before{}", std::env::consts::EXE_SUFFIX)),
    )
    .unwrap();
    repo.set("STANDIN_HOOK_BEFORE", "subset:packages/ui");
    let run = repo.lint(&["--json"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    let document = run.document();
    // Only a typescript file is left: the workspace-scoped provider got no file, so it did not
    // run, and the file-scoped one got that file alone.
    assert_eq!(
        repo.runs(),
        [vec![
            "files".to_owned(),
            "packages/ui/src/index.ts".to_owned()
        ]]
    );
    let found = findings(&document);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        document["uncovered"]
            .as_array()
            .unwrap()
            .iter()
            .all(|file| file["path"].as_str().unwrap().starts_with("packages/ui")),
        "{document}"
    );
}

#[test]
fn a_file_scoped_adapter_named_alone_is_routed_its_files() {
    let repo = Repo::new("alone");
    fs::write(
        repo.root.join(".codebase/config.toml"),
        "[intentions.lint]\nadapter = \"ts-files\"\n",
    )
    .unwrap();
    let run = repo.lint(&["--json"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    let runs = repo.runs();
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(&runs[0][1..], strings(&TYPESCRIPT_FILES), "{runs:?}");
}

#[test]
fn files_checked_is_the_sum_over_the_providers() {
    let repo = Repo::new("sum");
    let document = repo.lint(&["--json"]).document();
    // The workspace stand-in checks the two rust files, the file-scoped one its three.
    assert_eq!(document["summary"]["files_checked"], 5, "{document}");
}

#[test]
fn providers_run_in_adapter_name_order_not_in_configuration_order() {
    let repo = Repo::new("order");
    let adapters = repo.root.join(".codebase/adapters");
    let renamed = fs::read_to_string(adapters.join("ts-files.toml"))
        .unwrap()
        .replace("name = \"ts-files\"", "name = \"aaa-files\"");
    fs::remove_file(adapters.join("ts-files.toml")).unwrap();
    fs::write(adapters.join("aaa-files.toml"), renamed).unwrap();
    fs::write(
        repo.root.join(".codebase/config.toml"),
        "[intentions.lint.default]\nrust = \"rust-workspace\"\ntypescript = \"aaa-files\"\n",
    )
    .unwrap();
    let run = repo.lint(&["--json"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    let modes: Vec<String> = repo.runs().into_iter().map(|run| run[0].clone()).collect();
    assert_eq!(modes, ["files", "workspace"]);
}

#[test]
fn files_named_like_options_reach_the_provider_as_files() {
    let repo = Repo::new("options");
    for name in ["-rf.ts", "--fix.ts", "--files.ts"] {
        fs::write(repo.root.join(name), "export {};\n").unwrap();
    }
    let run = repo.lint(&["--json"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    let runs = repo.runs();
    let files = runs.iter().find(|run| run[0] == "files").unwrap();
    for name in ["-rf.ts", "--fix.ts", "--files.ts"] {
        assert!(files[1..].contains(&name.to_owned()), "{name} in {runs:?}");
    }
    assert_eq!(runs.len(), 2, "{runs:?}");
    let found = findings(&run.document());
    for name in ["-rf.ts", "--fix.ts", "--files.ts"] {
        assert!(found.iter().any(|(_, _, path)| path == name), "{found:?}");
    }
}

#[test]
fn a_file_scoped_adapter_named_alone_without_languages_is_refused() {
    let repo = Repo::new("alone-no-languages");
    fs::write(
        repo.root.join(".codebase/config.toml"),
        "[intentions.lint]\nadapter = \"ts-files\"\n",
    )
    .unwrap();
    let path = repo.root.join(".codebase/adapters/ts-files.toml");
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, text.replace("languages = [\"typescript\"]\n", "")).unwrap();
    let run = repo.lint(&["--json"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");
    assert!(run.stderr.contains("`ts-files`"), "{run:?}");
    assert!(run.stderr.contains("languages"), "{run:?}");
    assert!(repo.runs().is_empty());
}

#[test]
fn an_after_hook_finding_on_an_uncovered_file_is_kept_and_the_file_stays_uncovered() {
    let mut repo = Repo::new("hook-on-uncovered");
    repo.after_hook("add:README.md");
    let document = repo.lint(&["--json"]).document();
    // Routes do not apply to hooks (decision CB-71): the finding on the markdown file is kept
    // although no provider covers markdown...
    let found = findings(&document);
    assert!(
        found.iter().any(|(_, _, path)| path == "README.md"),
        "{found:?}"
    );
    // ...and both facts are true, so the file is still listed.
    assert!(
        document["uncovered"]
            .as_array()
            .unwrap()
            .iter()
            .any(|file| file["path"] == "README.md" && file["file_type"] == "markdown"),
        "{document}"
    );
}

#[cfg(unix)]
#[test]
fn the_files_discovery_leaves_out_are_listed_with_their_reason_and_change_nothing_else() {
    let repo = Repo::new("skipped");
    let before = repo.lint(&["--json"]);
    assert_eq!(before.document()["skipped"], serde_json::json!([]));
    std::os::unix::fs::symlink("README.md", repo.root.join("readme-link.md")).unwrap();
    fs::write(repo.root.join("notes:today.md"), "x").unwrap();
    let after = repo.lint(&["--json"]);
    let document = after.document();
    assert_eq!(
        document["skipped"],
        serde_json::json!([
            { "path": "notes:today.md", "reason": "invalid_part" },
            { "path": "readme-link.md", "reason": "link" },
        ])
    );
    // They are not uncovered either: that list says a type has no provider.
    let uncovered = document["uncovered"].to_string();
    assert!(!uncovered.contains("readme-link"), "{uncovered}");
    assert!(!uncovered.contains("notes:today"), "{uncovered}");
    assert_eq!(after.code, before.code);
    assert_eq!(document["ok"], before.document()["ok"]);
    assert_eq!(document["exit"], before.document()["exit"]);

    let view = repo.lint(&[]);
    for line in ["skipped, invalid_part: 1 file", "skipped, link: 1 file"] {
        assert!(view.stdout.contains(line), "{line} not in {view:?}");
    }
}
