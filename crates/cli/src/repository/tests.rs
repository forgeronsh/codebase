use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use super::{LoadError, find_root, load};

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
output = "json"
capabilities = ["check", "position", "rule"]
check = ["--format=json"]
"#;

const OXFMT: &str = r#"name = "oxfmt"
provider = "oxfmt"
executable = "oxfmt"

[intentions.format]
output = "lines"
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
