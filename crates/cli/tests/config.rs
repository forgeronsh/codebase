//! `codebase config` end to end on the polyglot fixture: a repository in the shape of napi-rs,
//! copied under `CARGO_TARGET_TMPDIR` and made a git repository of its own, so that a run
//! leaves the clone untouched.

// The helpers are test code too: the lints that allow unwrap in tests see them through this.
#![cfg(test)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The variables with which git finds a repository: a hook that runs the tests sets some of
/// them, which would point git at the clone instead of the copy.
const GIT_LOCATION: [&str; 5] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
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

fn command(program: impl AsRef<std::ffi::OsStr>, root: &Path) -> Command {
    let mut command = Command::new(program);
    command.current_dir(root);
    for name in GIT_LOCATION {
        command.env_remove(name);
    }
    command
}

/// A fresh folder for `test` under `CARGO_TARGET_TMPDIR`.
fn scratch(test: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("config")
        .join(test);
    if root.exists() {
        fs::remove_dir_all(&root).unwrap();
    }
    root
}

/// A copy of the polyglot fixture, a git repository whose files are not yet added.
fn polyglot(test: &str) -> PathBuf {
    let root = scratch(test);
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/polyglot"),
        &root,
    );
    let status = command("git", &root).args(["init", "-q"]).status().unwrap();
    assert!(status.success(), "git init in {}", root.display());
    root
}

fn config(root: &Path) -> Output {
    command(env!("CARGO_BIN_EXE_codebase"), root)
        .arg("config")
        .output()
        .unwrap()
}

/// The languages of each project that `codebase config` prints, by folder.
fn projects(stdout: &str) -> BTreeMap<String, Vec<String>> {
    stdout
        .lines()
        .filter_map(|line| line.strip_prefix("project "))
        .map(|line| {
            let (folder, facets) = line.split_once(": ").unwrap();
            let languages = facets
                .split("), ")
                .map(|facet| facet.split_whitespace().next().unwrap().to_owned())
                .collect();
            (folder.to_owned(), languages)
        })
        .collect()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[test]
fn shows_each_project_of_the_polyglot_fixture_with_its_facets() {
    let root = polyglot("facets");
    let output = config(&root);
    let stdout = text(&output.stdout);
    assert!(output.status.success(), "{stdout}{}", text(&output.stderr));
    let found = projects(&stdout);
    for (folder, languages) in [
        ("crates/core-node", vec!["rust", "typescript"]),
        ("crates/core", vec!["rust"]),
        ("apps/web", vec!["typescript"]),
        ("packages/ui", vec!["typescript"]),
    ] {
        assert_eq!(
            found.get(folder),
            Some(&languages.iter().map(|l| (*l).to_owned()).collect()),
            "{folder} in {stdout}"
        );
    }
    // The root's package.json has no tsconfig.json beside it; its Cargo.toml is a workspace.
    assert_eq!(
        found.get("."),
        Some(&vec!["javascript".to_owned()]),
        "{stdout}"
    );
    assert!(
        stdout.contains(
            "project crates/core-node: rust (Cargo.toml, core-node), \
             typescript (package.json, @example/core-node)"
        ),
        "{stdout}"
    );
}

#[test]
fn a_malformed_manifest_fails_with_its_file_named_and_no_panic() {
    let root = polyglot("malformed");
    fs::write(
        root.join("crates/core/Cargo.toml"),
        "[package]\nname = \"core-lib\"\nversion = \n",
    )
    .unwrap();
    let output = config(&root);
    let stderr = text(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(output.stdout.is_empty(), "{}", text(&output.stdout));
    let path = root.join("crates").join("core").join("Cargo.toml");
    assert!(
        stderr.contains(&format!("{}:3: ", path.display())),
        "{stderr} does not name {}:3",
        path.display()
    );
    assert!(!stderr.contains("panicked"), "{stderr}");
}

#[test]
fn a_folder_outside_any_git_repository_fails_naming_git() {
    let root = scratch("no-git");
    fs::create_dir_all(root.join(".codebase")).unwrap();
    fs::write(root.join(".codebase/config.toml"), "").unwrap();
    let parent = root.parent().unwrap().to_owned();
    let output = command(env!("CARGO_BIN_EXE_codebase"), &root)
        .arg("config")
        // Keeps git from finding the clone above the copy.
        .env("GIT_CEILING_DIRECTORIES", &parent)
        .output()
        .unwrap();
    let stderr = text(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("git"), "{stderr}");
    assert!(!stderr.contains("panicked"), "{stderr}");
}
