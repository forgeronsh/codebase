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

/// The projects `codebase config` prints for the polyglot fixture, by folder.
fn polyglot_projects() -> BTreeMap<String, Vec<String>> {
    [
        (".", vec!["javascript"]),
        ("apps/web", vec!["typescript"]),
        ("crates/core", vec!["rust"]),
        ("crates/core-node", vec!["rust", "typescript"]),
        ("packages/ui", vec!["typescript"]),
    ]
    .into_iter()
    .map(|(folder, languages)| {
        (
            folder.to_owned(),
            languages.into_iter().map(str::to_owned).collect(),
        )
    })
    .collect()
}

#[cfg(unix)]
#[test]
fn a_program_the_repository_config_names_as_fsmonitor_never_runs() {
    use std::os::unix::fs::PermissionsExt;

    let root = polyglot("fsmonitor");
    // The hook and its marker live outside the repository, so that git does not list them.
    let outside = scratch("fsmonitor-hook");
    fs::create_dir_all(&outside).unwrap();
    let marker = outside.join("ran");
    let hook = outside.join("fsmonitor.sh");
    fs::write(
        &hook,
        format!("#!/bin/sh\necho ran >> '{}'\n", marker.display()),
    )
    .unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    let status = command("git", &root)
        .args(["config", "core.fsmonitor"])
        .arg(&hook)
        .status()
        .unwrap();
    assert!(status.success(), "git config in {}", root.display());

    let output = config(&root);
    let stdout = text(&output.stdout);
    assert!(output.status.success(), "{stdout}{}", text(&output.stderr));
    assert_eq!(projects(&stdout), polyglot_projects(), "{stdout}");
    assert!(
        !marker.exists(),
        "codebase config ran the fsmonitor hook of {}",
        root.display()
    );

    // The same listing without the override runs the hook: the fixture does test something.
    let status = command("git", &root)
        .args(["ls-files", "--cached", "--others", "--exclude-standard"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    assert!(
        marker.exists(),
        "git never ran the hook in {}",
        root.display()
    );
}

#[test]
fn a_git_location_set_by_the_caller_does_not_list_another_repository() {
    let root = polyglot("caller-location");
    // Another repository that ignores everything: listing it instead shows no project.
    let other = scratch("caller-location-other");
    fs::create_dir_all(&other).unwrap();
    let status = command("git", &other)
        .args(["init", "-q"])
        .status()
        .unwrap();
    assert!(status.success(), "git init in {}", other.display());
    fs::write(other.join(".git/info/exclude"), "*\n").unwrap();

    for (name, value) in [
        ("GIT_DIR", other.join(".git")),
        ("GIT_WORK_TREE", other.clone()),
    ] {
        let output = command(env!("CARGO_BIN_EXE_codebase"), &root)
            .arg("config")
            .env(name, &value)
            .output()
            .unwrap();
        let stdout = text(&output.stdout);
        assert!(
            output.status.success(),
            "{name}: {stdout}{}",
            text(&output.stderr)
        );
        assert_eq!(projects(&stdout), polyglot_projects(), "{name}: {stdout}");
    }
}

/// The lines `codebase config` prints for an intention's routing, in order.
fn routing_lines(stdout: &str) -> Vec<&str> {
    stdout
        .lines()
        .filter(|line| line.starts_with("lint default ") || line.starts_with("lint exception "))
        .collect()
}

#[test]
fn shows_the_defaults_and_the_exceptions_of_an_intention() {
    let root = polyglot("routing");
    let output = config(&root);
    let stdout = text(&output.stdout);
    assert!(output.status.success(), "{stdout}{}", text(&output.stderr));
    assert_eq!(
        routing_lines(&stdout),
        [
            "lint default rust: clippy (clippy)",
            "lint default typescript: oxlint (oxlint)",
            "lint exception packages/ui typescript: biome (biome)",
        ],
        "{stdout}"
    );
    // The projects are still listed.
    assert_eq!(projects(&stdout), polyglot_projects(), "{stdout}");
}

#[test]
fn an_intention_named_with_an_adapter_alone_prints_as_before() {
    let root = polyglot("routing-alone");
    fs::write(
        root.join(".codebase/config.toml"),
        "[intentions.lint]\nadapter = \"biome\"\n",
    )
    .unwrap();
    let output = config(&root);
    let stdout = text(&output.stdout);
    assert!(output.status.success(), "{stdout}{}", text(&output.stderr));
    assert!(stdout.contains("\nlint: biome (biome)\n"), "{stdout}");
    assert!(routing_lines(&stdout).is_empty(), "{stdout}");
}

#[test]
fn a_language_the_adapter_does_not_declare_fails_with_the_config_file_and_line() {
    let root = polyglot("routing-undeclared");
    fs::write(
        root.join(".codebase/config.toml"),
        "[intentions.lint.default]\nrust = \"clippy\"\ntypescript = \"clippy\"\n",
    )
    .unwrap();
    let output = config(&root);
    let stderr = text(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(output.stdout.is_empty(), "{}", text(&output.stdout));
    let path = root.join(".codebase").join("config.toml");
    assert!(
        stderr.contains(&format!("{}:3: ", path.display())),
        "{stderr} does not name {}:3",
        path.display()
    );
    assert!(stderr.contains("`typescript`"), "{stderr}");
    assert!(!stderr.contains("panicked"), "{stderr}");
}
