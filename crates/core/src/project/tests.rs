use std::collections::BTreeMap;

use super::{Language, Project, discover, is_manifest};

/// A repository given as (path, text): every path is one of its files, and the texts of the
/// manifests among them are what discovery reads.
fn repository(files: &[(&str, &str)]) -> (Vec<String>, BTreeMap<String, String>) {
    let paths = files.iter().map(|(path, _)| (*path).to_owned()).collect();
    let manifests = files
        .iter()
        .filter(|(path, _)| is_manifest(path))
        .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
        .collect();
    (paths, manifests)
}

fn projects(files: &[(&str, &str)]) -> Vec<Project> {
    let (paths, manifests) = repository(files);
    discover(&paths, &manifests).unwrap()
}

fn languages(project: &Project) -> Vec<Language> {
    project
        .facets()
        .iter()
        .map(|facet| facet.language())
        .collect()
}

const CRATE: &str = "[package]\nname = \"core-node\"\nversion = \"0.1.0\"\n";
const WORKSPACE: &str = "[workspace]\nmembers = [\"crates/*\"]\n";
const PACKAGE: &str = r#"{ "name": "@example/core-node", "napi": { "binaryName": "core-node" } }"#;

#[test]
fn a_folder_with_a_crate_and_a_typescript_package_is_one_project_with_two_facets() {
    let found = projects(&[
        ("crates/core-node/Cargo.toml", CRATE),
        ("crates/core-node/package.json", PACKAGE),
        ("crates/core-node/tsconfig.json", "{}"),
        ("crates/core-node/src/lib.rs", ""),
    ]);
    assert_eq!(found.len(), 1);
    let project = &found[0];
    assert_eq!(project.folder(), "crates/core-node");
    assert_eq!(
        languages(project),
        [Language::Rust, Language::TypeScript],
        "{project:?}"
    );
    let manifests: Vec<_> = project.facets().iter().map(|f| f.manifest()).collect();
    assert_eq!(
        manifests,
        [
            "crates/core-node/Cargo.toml",
            "crates/core-node/package.json"
        ]
    );
    let names: Vec<_> = project.facets().iter().map(|f| f.name()).collect();
    assert_eq!(names, [Some("core-node"), Some("@example/core-node")]);
}

#[test]
fn a_folder_without_a_manifest_is_no_project() {
    let found = projects(&[
        ("README.md", "# readme\n"),
        ("docs/guide/tsconfig.json", "{}"),
        ("Dockerfile", "FROM scratch\n"),
    ]);
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn a_workspace_only_cargo_manifest_gives_no_facet() {
    let found = projects(&[("Cargo.toml", WORKSPACE), ("crates/a/README.md", "")]);
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn a_crate_that_is_also_a_workspace_root_gives_a_rust_facet() {
    let found = projects(&[("Cargo.toml", "[workspace]\n\n[package]\nname = \"root\"\n")]);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].folder(), ".");
    assert_eq!(languages(&found[0]), [Language::Rust]);
}

#[test]
fn a_package_without_a_tsconfig_beside_it_is_javascript() {
    let found = projects(&[
        ("tools/site/package.json", r#"{ "name": "site" }"#),
        // A tsconfig.json deeper down is another folder's, not the package's.
        ("tools/site/src/tsconfig.json", "{}"),
    ]);
    assert_eq!(found.len(), 1);
    assert_eq!(languages(&found[0]), [Language::JavaScript]);
}

#[test]
fn a_manifest_without_a_name_still_gives_its_facet() {
    let found = projects(&[
        ("a/package.json", "{}"),
        ("b/Cargo.toml", "[package]\nversion = \"0.1.0\"\n"),
    ]);
    let names: Vec<_> = found
        .iter()
        .flat_map(|project| project.facets().iter().map(|f| f.name()))
        .collect();
    assert_eq!(names, [None, None]);
}

#[test]
fn projects_come_in_the_order_of_their_folders_whatever_the_order_of_the_files() {
    let files = [
        ("packages/ui/package.json", "{}"),
        ("apps/web/package.json", "{}"),
        ("crates/core/Cargo.toml", CRATE),
        ("package.json", "{}"),
    ];
    let mut reversed = files;
    reversed.reverse();
    let folders = |found: Vec<Project>| -> Vec<String> {
        found.iter().map(|p| p.folder().to_owned()).collect()
    };
    let expected = [".", "apps/web", "crates/core", "packages/ui"];
    assert_eq!(folders(projects(&files)), expected);
    assert_eq!(folders(projects(&reversed)), expected);
}

#[test]
fn only_the_exact_file_names_are_manifests() {
    assert!(is_manifest("Cargo.toml"));
    assert!(is_manifest("a/b/package.json"));
    for path in [
        "a/Cargo.toml.orig",
        "a/old-Cargo.toml",
        "a/cargo.toml",
        "a/package.json/x",
        "a/Package.json",
        "",
    ] {
        assert!(!is_manifest(path), "{path}");
    }
}

#[test]
fn a_manifest_that_is_not_toml_is_an_error_naming_its_file_and_line() {
    let (paths, manifests) = repository(&[(
        "crates/a/Cargo.toml",
        "[package]\nname = \"a\"\nversion = \n",
    )]);
    let error = discover(&paths, &manifests).unwrap_err();
    assert_eq!(error.path(), "crates/a/Cargo.toml");
    assert_eq!(error.line(), Some(3));
    let shown = error.to_string();
    assert!(shown.starts_with("crates/a/Cargo.toml:3: "), "{shown}");
}

#[test]
fn a_package_that_is_not_json_is_an_error_naming_its_file_and_line() {
    let (paths, manifests) = repository(&[("apps/web/package.json", "{\n  \"name\": \n}\n")]);
    let error = discover(&paths, &manifests).unwrap_err();
    assert_eq!(error.path(), "apps/web/package.json");
    assert_eq!(error.line(), Some(3));
    assert!(error.to_string().starts_with("apps/web/package.json:3: "));
}

#[test]
fn manifests_of_the_wrong_shape_are_errors_naming_their_file() {
    for (path, text) in [
        ("a/package.json", "[1, 2]"),
        ("a/package.json", r#"{ "name": 3 }"#),
        ("a/Cargo.toml", "package = 1\n"),
        ("a/Cargo.toml", "[package]\nname = 1\n"),
    ] {
        let (paths, manifests) = repository(&[(path, text)]);
        let error = discover(&paths, &manifests).unwrap_err();
        assert_eq!(error.path(), path, "{text}");
        let shown = error.to_string();
        assert!(shown.starts_with(path), "{shown}");
        assert!(!shown.contains("Value"), "a rust type name in {shown}");
    }
}

#[test]
fn every_language_is_written_in_lower_case() {
    for (language, written) in [
        (Language::Rust, "rust"),
        (Language::TypeScript, "typescript"),
        (Language::JavaScript, "javascript"),
    ] {
        assert_eq!(language.to_string(), written);
        assert_eq!(language.as_str(), written);
    }
}
