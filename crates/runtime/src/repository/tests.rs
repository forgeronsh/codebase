use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use codebase_core::diagnostics::report::skip;

use super::{
    LoadError, Skipped, files, find_root, list, list_staged, load, projects, staged, unstaged,
};

/// A folder in the system's temporary directory, removed when dropped: tests never write into
/// the clone.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let path = std::env::temp_dir().join(format!(
            "codebase-test-{}-{}-{nanos}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        // The fixture is a repository of its own: the search stops here, whatever is above.
        fs::create_dir(path.join(".git")).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, relative: &[&str], contents: &str) -> PathBuf {
        let path = relative
            .iter()
            .fold(self.0.clone(), |path, part| path.join(part));
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, contents).unwrap();
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            eprintln!("could not remove {}: {error}", self.0.display());
        }
    }
}

const CONFIG: &str = r#"[intentions.lint]
adapter = "oxlint"

[intentions.format]
adapter = "oxfmt"
"#;

const OXLINT: &str = r#"name = "oxlint"
provider = "oxlint"
executable = "oxlint"

[intentions.lint]
output = "codebase-json"
capabilities = ["check", "position", "rule"]
check = ["--format=json"]
"#;

const OXFMT: &str = r#"name = "oxfmt"
provider = "oxfmt"
executable = "oxfmt"

[intentions.format]
output = "codebase-lines"
capabilities = ["check", "fix"]
check = ["--check"]
fix = ["--write"]
"#;

fn fixture() -> TempDir {
    let repo = TempDir::new();
    repo.write(&[".codebase", "config.toml"], CONFIG);
    repo.write(&[".codebase", "adapters", "oxlint.toml"], OXLINT);
    repo.write(&[".codebase", "adapters", "oxfmt.toml"], OXFMT);
    repo.write(&["src", "deep", "main.rs"], "fn main() {}\n");
    repo
}

fn load_err(start: &Path) -> LoadError {
    match load(start) {
        Ok(loaded) => panic!("expected a refusal, loaded {:?}", loaded.root),
        Err(error) => error,
    }
}

#[test]
fn loads_the_configuration_and_its_adapters_from_the_root_and_from_a_subfolder() {
    let repo = fixture();
    for start in [repo.path().to_owned(), repo.path().join("src").join("deep")] {
        let loaded = load(&start).unwrap();
        assert_eq!(
            fs::canonicalize(&loaded.root).unwrap(),
            fs::canonicalize(repo.path()).unwrap()
        );
        let lint = loaded.codebase.adapter_for("lint").unwrap();
        assert_eq!(lint.provider(), "oxlint");
        assert_eq!(
            lint.require("lint", &[]).unwrap().check_args(),
            Some(&["--format=json".to_owned()][..])
        );
        let format = loaded.codebase.adapter_for("format").unwrap();
        assert_eq!(format.provider(), "oxfmt");
    }
}

#[test]
fn finds_the_root_from_a_subfolder() {
    let repo = fixture();
    let root = find_root(&repo.path().join("src")).unwrap();
    assert_eq!(
        fs::canonicalize(root).unwrap(),
        fs::canonicalize(repo.path()).unwrap()
    );
}

#[test]
fn an_invalid_configuration_names_the_file_and_the_line() {
    let repo = fixture();
    let path = repo.write(
        &[".codebase", "config.toml"],
        "[intentions.lint]\nadapter = \"oxlint\"\nprovider = \"oxlint\"\n",
    );
    let message = load_err(&repo.path().join("src")).to_string();
    assert!(
        message.starts_with(&format!("{}:3: ", path.display())),
        "{message}"
    );
}

#[test]
fn a_configuration_naming_an_adapter_with_no_file_names_the_expected_path() {
    let repo = fixture();
    let config = repo.write(
        &[".codebase", "config.toml"],
        "[intentions.test]\nadapter = \"nextest\"\n",
    );
    let message = load_err(repo.path()).to_string();
    let expected = repo
        .path()
        .join(".codebase")
        .join("adapters")
        .join("nextest.toml");
    assert!(
        message.contains(&expected.display().to_string()),
        "{message}"
    );
    assert!(
        message.contains(&format!("{}:2", config.display())),
        "{message}"
    );
}

#[test]
fn an_invalid_adapter_names_its_file() {
    let repo = fixture();
    let path = repo.write(
        &[".codebase", "adapters", "oxlint.toml"],
        "name = \"oxlint\"\nprovider = \"oxlint\"\n",
    );
    let message = load_err(repo.path()).to_string();
    assert!(
        message.starts_with(&format!("{}: ", path.display())),
        "{message}"
    );
}

#[test]
fn a_repository_without_the_folder_says_how_to_create_it() {
    let repo = TempDir::new();
    repo.write(&["src", "main.rs"], "fn main() {}\n");
    let error = load_err(&repo.path().join("src"));
    assert!(matches!(error, LoadError::NoFolder { .. }), "{error:?}");
    let message = error.to_string();
    assert!(message.contains("create"), "{message}");
    assert!(message.contains(".codebase"), "{message}");
    assert!(message.contains("config.toml"), "{message}");
    assert!(message.contains("adapters"), "{message}");
    assert!(
        message.contains(&repo.path().display().to_string()),
        "{message}"
    );
}

#[test]
fn a_folder_without_its_configuration_says_how_to_create_it() {
    let repo = TempDir::new();
    fs::create_dir(repo.path().join(".codebase")).unwrap();
    let message = load_err(repo.path()).to_string();
    assert!(message.contains("config.toml"), "{message}");
    assert!(message.contains("create"), "{message}");
}

/// Runs git in `root`, away from any repository the test itself runs in: a hook that runs the
/// tests sets `GIT_DIR`, which would point git at the clone.
fn git(root: &Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .args(args)
        .current_dir(root)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_OBJECT_DIRECTORY")
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?} in {}", root.display());
}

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

/// A git repository holding a copy of the polyglot fixture, its files not yet added.
fn polyglot() -> TempDir {
    let dir = TempDir::new();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../cli/tests/fixtures/polyglot");
    copy_tree(&fixture, dir.path());
    git(dir.path(), &["init", "-q"]);
    dir
}

#[test]
fn lists_the_files_git_does_not_ignore_relative_to_the_root() {
    let repo = polyglot();
    let listed = files(repo.path()).unwrap();
    for expected in [
        ".codebase/config.toml",
        "Cargo.toml",
        "crates/core-node/package.json",
        "crates/core-node/src/lib.rs",
        "apps/web/src/main.ts",
    ] {
        assert!(
            listed.iter().any(|f| f == expected),
            "{expected} in {listed:?}"
        );
    }
    assert!(!listed.iter().any(|f| f.starts_with(".git/")), "{listed:?}");
}

#[test]
fn the_generated_files_of_the_binding_are_not_discovered() {
    let repo = polyglot();
    // What `napi build` writes beside the crate, ignored by the fixture's .gitignore.
    let generated = [
        "crates/core-node/index.js",
        "crates/core-node/index.d.ts",
        "crates/core-node/core-node.linux-x64-gnu.node",
    ];
    for path in generated {
        repo.write(&[path], "generated\n");
    }
    // An ignored folder that holds a manifest is not a project either.
    repo.write(
        &["apps/web/node_modules/left-pad/package.json"],
        r#"{ "name": "left-pad" }"#,
    );
    let listed = files(repo.path()).unwrap();
    for path in generated {
        assert!(!listed.iter().any(|f| f == path), "{path} in {listed:?}");
    }
    assert!(
        !listed.iter().any(|f| f.contains("node_modules")),
        "{listed:?}"
    );
    let found = projects(repo.path(), &listed).unwrap();
    assert!(
        found.iter().all(|p| !p.folder().contains("node_modules")),
        "{found:?}"
    );
}

#[test]
fn tracked_files_are_listed_too() {
    let repo = polyglot();
    git(repo.path(), &["add", "crates/core/Cargo.toml"]);
    let listed = files(repo.path()).unwrap();
    let count = listed
        .iter()
        .filter(|f| *f == "crates/core/Cargo.toml")
        .count();
    assert_eq!(count, 1, "{listed:?}");
}

#[test]
fn a_malformed_manifest_is_an_error_naming_its_file() {
    let repo = polyglot();
    let path = repo.write(&["packages", "ui", "package.json"], "{ \"name\": ");
    let listed = files(repo.path()).unwrap();
    let error = projects(repo.path(), &listed).unwrap_err();
    let shown = error.to_string();
    assert!(
        shown.starts_with(&path.display().to_string()),
        "{shown} does not start with {}",
        path.display()
    );
}

#[test]
fn a_manifest_over_the_size_limit_is_an_error_naming_its_file() {
    let repo = polyglot();
    let big = format!("{{ \"name\": \"{}\" }}", "x".repeat(1 << 20));
    let path = repo.write(&["packages", "ui", "package.json"], &big);
    let listed = files(repo.path()).unwrap();
    let error = projects(repo.path(), &listed).unwrap_err();
    let shown = error.to_string();
    assert!(
        shown.starts_with(&path.display().to_string()),
        "{shown} does not start with {}",
        path.display()
    );
    assert!(shown.contains("larger than"), "{shown}");
}

/// A name that is a separator or a drive on Windows is not read as one name anywhere. Only a Unix
/// file system can hold such a name, so only there can the test create them.
#[cfg(unix)]
#[test]
fn a_part_of_a_listed_path_that_is_not_a_plain_name_is_not_listed() {
    let repo = polyglot();
    for part in ["back\\slash", "C:", "C:evil", "stream:name"] {
        repo.write(&[part, "Cargo.toml"], "[package]\nname = \"x\"\n");
        repo.write(&["plain", part], "x");
    }
    repo.write(&["plain", "Cargo.toml"], "[package]\nname = \"plain\"\n");
    let listed = files(repo.path()).unwrap();
    assert!(listed.iter().any(|f| f == "plain/Cargo.toml"), "{listed:?}");
    for path in &listed {
        assert!(!path.contains(['\\', ':']), "{path} is listed: {listed:?}");
    }
}

#[cfg(unix)]
mod links {
    use std::fs;
    use std::os::unix::fs::symlink;

    use codebase_core::diagnostics::report::skip;

    use super::{TempDir, files, git, list, polyglot, projects, skipped};

    /// A crate outside the repository, that a link inside it points to.
    fn outside() -> TempDir {
        let dir = TempDir::new();
        dir.write(&["Cargo.toml"], "[package]\nname = \"outside\"\n");
        dir.write(&["package.json"], r#"{ "name": "outside" }"#);
        dir
    }

    fn folders(root: &std::path::Path) -> Vec<String> {
        let listed = files(root).unwrap();
        projects(root, &listed)
            .unwrap()
            .iter()
            .map(|p| p.folder().to_owned())
            .collect()
    }

    #[test]
    fn a_manifest_that_is_a_link_out_of_the_repository_is_not_read() {
        let repo = polyglot();
        let target = outside();
        fs::create_dir_all(repo.path().join("vendor/evil")).unwrap();
        symlink(
            target.path().join("Cargo.toml"),
            repo.path().join("vendor/evil/Cargo.toml"),
        )
        .unwrap();
        let found = folders(repo.path());
        assert!(!found.iter().any(|f| f == "vendor/evil"), "{found:?}");
    }

    #[test]
    fn a_folder_that_is_a_link_out_of_the_repository_is_not_followed() {
        let repo = polyglot();
        let target = outside();
        symlink(target.path(), repo.path().join("linked")).unwrap();
        let found = folders(repo.path());
        assert!(!found.iter().any(|f| f.starts_with("linked")), "{found:?}");
    }

    #[test]
    fn a_tracked_folder_replaced_by_a_link_out_of_the_repository_is_not_followed() {
        let repo = polyglot();
        // The index holds tools/Cargo.toml; then the folder becomes a link: git still lists
        // the path from its index, and reading it would leave the repository.
        repo.write(&["tools/Cargo.toml"], "[package]\nname = \"tools\"\n");
        git(repo.path(), &["add", "tools/Cargo.toml"]);
        fs::remove_dir_all(repo.path().join("tools")).unwrap();
        let target = outside();
        symlink(target.path(), repo.path().join("tools")).unwrap();
        let listed = files(repo.path()).unwrap();
        assert!(
            !listed.iter().any(|f| f.starts_with("tools/")),
            "{listed:?}"
        );
        let found = folders(repo.path());
        assert!(!found.iter().any(|f| f == "tools"), "{found:?}");
    }

    #[test]
    fn a_link_to_a_file_and_a_file_in_a_linked_folder_are_reported_as_links() {
        let repo = polyglot();
        let target = outside();
        symlink(
            target.path().join("Cargo.toml"),
            repo.path().join("file-link.toml"),
        )
        .unwrap();
        symlink(target.path(), repo.path().join("linked")).unwrap();
        let listing = list(repo.path()).unwrap();
        assert_eq!(
            listing.skipped,
            [
                skipped("file-link.toml", skip::LINK),
                skipped("linked", skip::LINK),
            ]
        );
        assert!(
            !listing
                .files
                .iter()
                .any(|f| f == "file-link.toml" || f.starts_with("linked"))
        );
    }

    #[test]
    fn a_tracked_file_under_a_folder_replaced_by_a_link_is_reported_as_a_link() {
        let repo = polyglot();
        repo.write(&["tools/Cargo.toml"], "[package]\nname = \"tools\"\n");
        git(repo.path(), &["add", "tools/Cargo.toml"]);
        fs::remove_dir_all(repo.path().join("tools")).unwrap();
        symlink(outside().path(), repo.path().join("tools")).unwrap();
        let listing = list(repo.path()).unwrap();
        // Git lists the link itself, untracked, and the tracked path under it.
        assert_eq!(
            listing.skipped,
            [
                skipped("tools", skip::LINK),
                skipped("tools/Cargo.toml", skip::LINK),
            ]
        );
    }
}

fn skipped(path: &str, reason: &'static str) -> Skipped {
    Skipped {
        path: path.to_owned(),
        reason,
    }
}

#[test]
fn a_repository_with_nothing_left_out_lists_no_skipped_file() {
    let repo = polyglot();
    let listing = list(repo.path()).unwrap();
    assert_eq!(listing.skipped, []);
    assert_eq!(listing.files, files(repo.path()).unwrap());
}

#[test]
fn a_deleted_tracked_file_is_neither_kept_nor_reported() {
    let repo = polyglot();
    repo.write(&["gone.txt"], "x");
    git(repo.path(), &["add", "gone.txt"]);
    fs::remove_file(repo.path().join("gone.txt")).unwrap();
    let listing = list(repo.path()).unwrap();
    assert!(!listing.files.iter().any(|f| f == "gone.txt"));
    assert_eq!(listing.skipped, []);
}

#[cfg(unix)]
#[test]
fn a_part_that_is_not_a_plain_name_is_reported_as_an_invalid_part() {
    let repo = polyglot();
    // The case CB-52 left silent: a Linux file named with a colon.
    repo.write(&["notes:today.md"], "x");
    repo.write(&["back\\slash", "a.md"], "x");
    repo.write(&["plain", "C:"], "x");
    let listing = list(repo.path()).unwrap();
    assert_eq!(
        listing.skipped,
        [
            skipped("back\\slash/a.md", skip::INVALID_PART),
            skipped("notes:today.md", skip::INVALID_PART),
            skipped("plain/C:", skip::INVALID_PART),
        ]
    );
    assert!(listing.files.iter().all(|f| !f.contains([':', '\\'])));
}

#[cfg(unix)]
#[test]
fn a_path_that_is_not_utf8_is_reported_with_each_invalid_byte_replaced() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let repo = polyglot();
    // Two invalid bytes in a row, then a truncated three-byte sequence of two bytes: two
    // replacements each, one per byte.
    fs::create_dir(repo.path().join("odd")).unwrap();
    for name in [&b"a\xff\xfeb.txt"[..], &b"c\xe2\x82.txt"[..]] {
        let path = repo.path().join("odd").join(OsStr::from_bytes(name));
        if let Err(error) = fs::write(path, "x") {
            // APFS refuses a name that is not valid UTF-8 (EILSEQ, 92 on macOS): no such path can
            // reach discovery there, which is the property. `lossy` is tested on the bytes below.
            #[cfg(target_os = "macos")]
            {
                assert_eq!(error.raw_os_error(), Some(92), "{error}");
                return;
            }
            #[cfg(not(target_os = "macos"))]
            panic!("{error}");
        }
    }
    let listing = list(repo.path()).unwrap();
    assert_eq!(
        listing.skipped,
        [
            skipped("odd/a\u{FFFD}\u{FFFD}b.txt", skip::NOT_UTF8),
            skipped("odd/c\u{FFFD}\u{FFFD}.txt", skip::NOT_UTF8),
        ]
    );
    assert!(listing.files.iter().all(|f| !f.starts_with("odd/")));
}

#[test]
fn each_invalid_byte_of_a_path_is_replaced_whatever_the_file_system() {
    // `lossy` works on the bytes git prints, so it needs no file.
    for (bytes, expected) in [
        (&b"plain.txt"[..], "plain.txt"),
        (&b"a\xff\xfeb"[..], "a\u{FFFD}\u{FFFD}b"),
        // A truncated three-byte sequence is two invalid bytes.
        (&b"c\xe2\x82.txt"[..], "c\u{FFFD}\u{FFFD}.txt"),
        // At the end of the path the sequence is cut short.
        (&b"d\xe2\x82"[..], "d\u{FFFD}\u{FFFD}"),
        ("é\u{FFFD}".as_bytes(), "é\u{FFFD}"),
    ] {
        assert_eq!(super::lossy(bytes), expected);
    }
}

fn names(set: std::collections::BTreeSet<String>) -> Vec<String> {
    set.into_iter().collect()
}

#[test]
fn the_staged_files_are_those_added_to_the_index_and_nothing_else() {
    let repo = polyglot();
    repo.write(&["added.txt"], "a\n");
    repo.write(&["untracked.txt"], "u\n");
    repo.write(&["with space.txt"], "s\n");
    git(repo.path(), &["add", "added.txt", "with space.txt"]);
    assert_eq!(
        names(staged(repo.path()).unwrap()),
        ["added.txt", "with space.txt"]
    );
    // Staged and then changed again: still one staged file, and it also has unstaged changes.
    repo.write(&["added.txt"], "a\nmore\n");
    assert_eq!(
        names(staged(repo.path()).unwrap()),
        ["added.txt", "with space.txt"]
    );
    assert_eq!(names(unstaged(repo.path()).unwrap()), ["added.txt"]);
}

#[test]
fn a_staged_deletion_is_not_a_staged_file_and_a_rename_is_its_new_path() {
    let repo = polyglot();
    git(repo.path(), &["add", "-A"]);
    let commit = [
        "-c",
        "user.name=Alice Example",
        "-c",
        "user.email=alice@example.test",
    ];
    let mut args = commit.to_vec();
    args.extend(["commit", "-q", "-m", "first"]);
    git(repo.path(), &args);
    assert!(staged(repo.path()).unwrap().is_empty());
    git(repo.path(), &["rm", "-q", "Dockerfile"]);
    git(repo.path(), &["mv", "README.md", "READ_ME.md"]);
    assert_eq!(names(staged(repo.path()).unwrap()), ["READ_ME.md"]);
}

#[test]
fn the_staged_files_are_relative_to_the_root_below_the_top_of_the_repository() {
    let repo = polyglot();
    repo.write(&["outside.txt"], "o\n");
    repo.write(&["packages", "inside.txt"], "i\n");
    git(repo.path(), &["add", "outside.txt", "packages/inside.txt"]);
    let below = repo.path().join("packages");
    assert_eq!(names(staged(&below).unwrap()), ["inside.txt"]);
}

#[test]
fn the_staged_listing_keeps_only_staged_files_and_what_it_leaves_out_of_them() {
    let repo = polyglot();
    repo.write(&["added.txt"], "a\n");
    git(repo.path(), &["add", "added.txt"]);
    let listing = list_staged(repo.path()).unwrap();
    assert_eq!(listing.files, ["added.txt"]);
    assert_eq!(listing.skipped, []);
}

#[test]
fn nothing_staged_is_an_empty_listing_and_a_folder_outside_git_is_an_error() {
    let repo = polyglot();
    let listing = list_staged(repo.path()).unwrap();
    assert_eq!(listing.files, Vec::<String>::new());
    // A folder with no repository above it, as git sees it.
    let bare = TempDir::new();
    fs::remove_dir(bare.path().join(".git")).unwrap();
    let outside = std::process::Command::new("git")
        .args(["rev-parse", "--git-dir"])
        .current_dir(bare.path())
        .env_remove("GIT_DIR")
        .output()
        .unwrap();
    if !outside.status.success() {
        assert!(matches!(
            list_staged(bare.path()),
            Err(LoadError::Git { .. })
        ));
    }
}
