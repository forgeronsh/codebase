//! `codebase lint --fix` and `--unsafe-fixes` end to end, on a stand-in linter that can fix
//! (`examples/standin_fix.rs`): its `safe` findings are fixed at its safe level, its `unsafe`
//! ones only with the tool's own `--unsafe`, and a `steps` finding takes two passes. The binary
//! runs in a git repository made under `CARGO_TARGET_TMPDIR`, so a run leaves the clone
//! untouched. The real clippy is tested in `lint_rust.rs`.

// The helpers are test code too: the lints that allow unwrap in tests see them through this.
#![cfg(test)]

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

const GIT_LOCATION: [&str; 5] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
];

/// The adapter of the stand-in for files: it fixes the files it is given, and has an unsafe
/// level.
const FILES_ADAPTER: &str = r#"
name = "fixer"
provider = "fixer"
executable = "standin_fix"

[intentions.lint]
output = "codebase-lines"
capabilities = ["check", "fix", "files", "position"]
scope = "files"
check = ["--check", "--", "{files}"]
fix = ["--fix", "--"]
unsafe-fix = ["--unsafe"]
languages = ["rust"]
"#;

/// The same tool as a workspace tool: no file list, so it can reach every file.
const WORKSPACE_ADAPTER: &str = r#"
name = "fixer"
provider = "fixer"
executable = "standin_fix"

[intentions.lint]
output = "codebase-lines"
capabilities = ["check", "fix", "position"]
check = ["--check"]
fix = ["--fix"]
unsafe-fix = ["--unsafe"]
languages = ["rust"]
"#;

fn standins() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let folder = exe
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .join("examples");
    let probe = folder.join(format!("standin_fix{}", std::env::consts::EXE_SUFFIX));
    assert!(
        probe.is_file(),
        "{} is missing: the stand-in providers are examples, built by `cargo test`",
        probe.display()
    );
    folder
}

#[derive(Debug)]
struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

struct Repo {
    root: PathBuf,
    env: Vec<(&'static str, OsString)>,
}

impl Repo {
    /// A git repository with the adapter, routing the Rust files to it.
    fn new(test: &str, adapter: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("lint-fix")
            .join(test);
        if root.exists() {
            fs::remove_dir_all(&root).unwrap();
        }
        fs::create_dir_all(root.join(".codebase/adapters")).unwrap();
        fs::write(
            root.join(".codebase/config.toml"),
            "[intentions.lint.default]\nrust = \"fixer\"\n",
        )
        .unwrap();
        fs::write(root.join(".codebase/adapters/fixer.toml"), adapter).unwrap();
        let mut git = Command::new("git");
        git.args(["init", "-q"]).current_dir(&root);
        for name in GIT_LOCATION {
            git.env_remove(name);
        }
        assert!(git.status().unwrap().success());
        Self {
            root,
            env: Vec::new(),
        }
    }

    fn write(&self, path: &str, text: &str) {
        let file = self.root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.root.join(path)).unwrap()
    }

    fn set(&mut self, name: &'static str, value: impl Into<OsString>) {
        self.env.push((name, value.into()));
    }

    fn lint(&self, args: &[&str]) -> Run {
        let mut path = vec![standins()];
        if let Some(rest) = std::env::var_os("PATH") {
            path.extend(std::env::split_paths(&rest));
        }
        let mut command = Command::new(env!("CARGO_BIN_EXE_codebase"));
        command
            .arg("lint")
            .args(args)
            .current_dir(&self.root)
            .env("PATH", std::env::join_paths(path).unwrap())
            .env("NO_COLOR", "1");
        for name in GIT_LOCATION {
            command.env_remove(name);
        }
        for (name, value) in &self.env {
            command.env(name, value);
        }
        let output = command.output().unwrap();
        Run {
            code: output.status.code(),
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
        }
    }
}

fn document(run: &Run) -> Value {
    serde_json::from_str(&run.stdout).unwrap_or_else(|error| panic!("not JSON ({error}): {run:?}"))
}

#[test]
fn fix_applies_the_safe_fixes_and_leaves_a_file_with_an_unsafe_one_byte_identical() {
    let repo = Repo::new("safe-only", FILES_ADAPTER);
    repo.write("src/safe.rs", "let a = SAFE;\n");
    repo.write("src/risky.rs", "let b = UNSAFE;\n");
    let run = repo.lint(&["--fix"]);
    assert_eq!(repo.read("src/safe.rs"), "let a = fixed;\n", "{run:?}");
    assert_eq!(repo.read("src/risky.rs"), "let b = UNSAFE;\n", "{run:?}");
    // The check that follows says what remains: the unsafe finding, so exit 1.
    assert_eq!(run.code, Some(1), "{run:?}");
}

#[test]
fn unsafe_fixes_applies_the_unsafe_ones_too_and_the_run_is_then_clean() {
    let repo = Repo::new("unsafe-too", FILES_ADAPTER);
    repo.write("src/safe.rs", "let a = SAFE;\n");
    repo.write("src/risky.rs", "let b = UNSAFE;\n");
    let run = repo.lint(&["--fix", "--unsafe-fixes"]);
    assert_eq!(repo.read("src/safe.rs"), "let a = fixed;\n", "{run:?}");
    assert_eq!(repo.read("src/risky.rs"), "let b = risky;\n", "{run:?}");
    assert_eq!(run.code, Some(0), "{run:?}");
}

#[test]
fn unsafe_fixes_alone_is_refused_and_writes_nothing() {
    let repo = Repo::new("unsafe-alone", FILES_ADAPTER);
    repo.write("src/risky.rs", "let b = UNSAFE;\n");
    let run = repo.lint(&["--unsafe-fixes"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stderr.contains("--fix"), "{run:?}");
    assert_eq!(repo.read("src/risky.rs"), "let b = UNSAFE;\n");
}

#[test]
fn an_adapter_with_no_unsafe_level_refuses_unsafe_fixes_before_writing_anything() {
    let without = FILES_ADAPTER.replace("unsafe-fix = [\"--unsafe\"]\n", "");
    let repo = Repo::new("no-unsafe-level", &without);
    repo.write("src/safe.rs", "let a = SAFE;\n");
    repo.write("src/risky.rs", "let b = UNSAFE;\n");
    let run = repo.lint(&["--fix", "--unsafe-fixes"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stderr.contains("fixer"), "{run:?}");
    assert_eq!(repo.read("src/safe.rs"), "let a = SAFE;\n", "{run:?}");
    assert_eq!(repo.read("src/risky.rs"), "let b = UNSAFE;\n", "{run:?}");
}

#[test]
fn the_fix_is_repeated_while_a_pass_changes_files_and_the_run_says_how_many() {
    let repo = Repo::new("passes", FILES_ADAPTER);
    repo.write("src/steps.rs", "let c = STEP2;\n");
    let run = repo.lint(&["--fix", "--json"]);
    // Pass 1: STEP2 to STEP1, pass 2: STEP1 to done, pass 3: nothing changes.
    assert_eq!(repo.read("src/steps.rs"), "let c = done;\n", "{run:?}");
    let document = document(&run);
    assert_eq!(document["fix_passes"], 3, "{run:?}");
    assert_eq!(run.code, Some(0), "{run:?}");
}

#[test]
fn a_run_with_no_fix_says_no_passes() {
    let repo = Repo::new("no-passes", FILES_ADAPTER);
    repo.write("src/safe.rs", "let a = SAFE;\n");
    let run = repo.lint(&["--json"]);
    assert_eq!(document(&run)["fix_passes"], 0, "{run:?}");
    assert_eq!(repo.read("src/safe.rs"), "let a = SAFE;\n");
}

#[test]
fn a_file_outside_the_selection_is_byte_identical_and_the_tool_that_changed_it_is_reported() {
    let mut repo = Repo::new("outside", WORKSPACE_ADAPTER);
    repo.write("src/inside.rs", "let a = SAFE;\n");
    repo.write("other/outside.rs", "let b = SAFE;\n");
    // A `before` hook narrows the selection to `src/`: `other/outside.rs` is listed by git and
    // left out, and the workspace tool would fix it too.
    let hook = repo.root.join(".codebase/hooks");
    fs::create_dir_all(&hook).unwrap();
    let suffix = std::env::consts::EXE_SUFFIX;
    fs::copy(
        standins().join(format!("standin_hook{suffix}")),
        hook.join(format!("lint.before{suffix}")),
    )
    .unwrap();
    repo.set("STANDIN_HOOK_BEFORE", "subset:src/");
    let record = repo.root.parent().unwrap().join("outside-hook-record");
    fs::create_dir_all(&record).unwrap();
    repo.set("STANDIN_HOOK_DIR", record.as_os_str());
    let run = repo.lint(&["--fix"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stderr.contains("other/outside.rs"), "{run:?}");
    assert_eq!(repo.read("other/outside.rs"), "let b = SAFE;\n", "{run:?}");
}

#[test]
fn a_workspace_tool_that_writes_a_file_outside_the_selection_is_undone() {
    let mut repo = Repo::new("touch-outside", WORKSPACE_ADAPTER);
    repo.write("src/inside.rs", "let a = SAFE;\n");
    repo.write("notes/keep.rs", "kept\n");
    let hook = repo.root.join(".codebase/hooks");
    fs::create_dir_all(&hook).unwrap();
    let suffix = std::env::consts::EXE_SUFFIX;
    fs::copy(
        standins().join(format!("standin_hook{suffix}")),
        hook.join(format!("lint.before{suffix}")),
    )
    .unwrap();
    repo.set("STANDIN_HOOK_BEFORE", "subset:src/");
    let record = repo.root.parent().unwrap().join("touch-hook-record");
    fs::create_dir_all(&record).unwrap();
    repo.set("STANDIN_HOOK_DIR", record.as_os_str());
    repo.set("STANDIN_TOUCH", "notes/keep.rs");
    let run = repo.lint(&["--fix"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stderr.contains("notes/keep.rs"), "{run:?}");
    assert_eq!(repo.read("notes/keep.rs"), "kept\n", "{run:?}");
}

#[test]
fn a_workspace_tool_fixes_the_selection_in_one_run() {
    let repo = Repo::new("workspace", WORKSPACE_ADAPTER);
    repo.write("src/safe.rs", "let a = SAFE;\n");
    repo.write("src/risky.rs", "let b = UNSAFE;\n");
    let run = repo.lint(&["--fix"]);
    assert_eq!(repo.read("src/safe.rs"), "let a = fixed;\n", "{run:?}");
    assert_eq!(repo.read("src/risky.rs"), "let b = UNSAFE;\n", "{run:?}");
    assert_eq!(run.code, Some(1), "{run:?}");
}

/// A repository with the workspace adapter, a selected file and a folder git ignores, where a
/// generated file of the same language lives: git lists neither the folder nor what is in it.
fn with_ignored_folder(test: &str) -> Repo {
    let repo = Repo::new(test, WORKSPACE_ADAPTER);
    repo.write(".gitignore", "gen/\n");
    repo.write("src/inside.rs", "let a = SAFE;\n");
    repo.write("gen/gen.rs", "let g = SAFE;\n");
    repo
}

#[test]
fn a_gitignored_file_the_workspace_tool_fixes_is_put_back_and_reported() {
    let repo = with_ignored_folder("ignored");
    let run = repo.lint(&["--fix"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stderr.contains("gen/gen.rs"), "{run:?}");
    assert_eq!(repo.read("gen/gen.rs"), "let g = SAFE;\n", "{run:?}");
}

#[test]
fn a_file_the_workspace_tool_creates_outside_the_selection_is_removed_and_reported() {
    let mut repo = with_ignored_folder("created");
    repo.set("STANDIN_TOUCH", "gen/created.rs");
    let run = repo.lint(&["--fix"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stderr.contains("gen/created.rs"), "{run:?}");
    assert!(!repo.root.join("gen/created.rs").exists(), "{run:?}");
}

#[cfg(unix)]
#[test]
fn a_link_the_workspace_tool_replaces_with_a_file_is_put_back_as_the_link() {
    let mut repo = with_ignored_folder("link");
    let link = repo.root.join("gen/link.rs");
    std::os::unix::fs::symlink("gen.rs", &link).unwrap();
    repo.set("STANDIN_REPLACE", "gen/link.rs");
    let run = repo.lint(&["--fix"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stderr.contains("gen/link.rs"), "{run:?}");
    assert_eq!(
        fs::read_link(&link).unwrap(),
        Path::new("gen.rs"),
        "{run:?}"
    );
}

/// B2 of the second review round of CB-92: when the workspace tool also reached a file outside
/// the selection, the guard put it back and took the files of the selection for creations of
/// the tool, which it removed. A file the caller selected is never removed.
#[test]
fn a_selected_file_survives_when_the_workspace_tool_reaches_a_gitignored_one() {
    let repo = with_ignored_folder("selected-survives");
    let run = repo.lint(&["--fix"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stderr.contains("gen/gen.rs"), "{run:?}");
    // The file of the selection is still there, and is the one the tool fixed.
    assert!(repo.root.join("src/inside.rs").exists(), "{run:?}");
    assert_eq!(repo.read("src/inside.rs"), "let a = fixed;\n", "{run:?}");
    // The message names only what the tool touched outside the selection.
    assert!(!run.stderr.contains("src/inside.rs"), "{run:?}");
}

/// Every file of the selection survives, however many there are and whatever their folders.
#[test]
fn every_selected_file_survives_the_guard() {
    let repo = with_ignored_folder("all-selected-survive");
    repo.write("src/a.rs", "let a = SAFE;\n");
    repo.write("src/deep/b.rs", "let b = UNSAFE;\n");
    repo.write("c.rs", "let c = SAFE;\n");
    let run = repo.lint(&["--fix"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    for file in ["src/inside.rs", "src/a.rs", "src/deep/b.rs", "c.rs"] {
        assert!(repo.root.join(file).exists(), "{file}: {run:?}");
    }
    assert_eq!(repo.read("src/deep/b.rs"), "let b = UNSAFE;\n", "{run:?}");
}

/// A file that was there before is not a creation of the tool, whatever its folder: the tool
/// that rewrites a file of a folder the selection leaves out has it put back, never removed.
#[test]
fn a_file_that_was_there_before_is_never_removed_as_a_creation() {
    let repo = with_ignored_folder("there-before");
    repo.write("gen/other.rs", "let o = plain;\n");
    let run = repo.lint(&["--fix"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert_eq!(repo.read("gen/other.rs"), "let o = plain;\n", "{run:?}");
    assert_eq!(repo.read("gen/gen.rs"), "let g = SAFE;\n", "{run:?}");
}
