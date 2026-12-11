use std::collections::BTreeMap;

use super::{Routing, route as route_checked};
use crate::adapter::Adapter;
use crate::config::{Codebase, Config};
use crate::filetype::FileType;

/// An adapter serving `lint` for `languages`.
fn adapter(name: &str, languages: &[&str]) -> (String, Adapter) {
    let languages = languages
        .iter()
        .map(|language| format!("\"{language}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let source = format!(
        "name = \"{name}\"\nprovider = \"{name}\"\nexecutable = \"{name}\"\n\n\
         [intentions.lint]\noutput = \"codebase-json\"\ncapabilities = [\"check\"]\n\
         check = [\"--check\"]\nlanguages = [{languages}]\n"
    );
    (name.to_owned(), Adapter::parse(&source).unwrap())
}

/// `route` for paths known to be clean.
fn route<I, S>(codebase: &Codebase, intention: &str, files: I) -> Routing
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    route_checked(codebase, intention, files).unwrap()
}

fn codebase(config: &str) -> Codebase {
    let adapters: BTreeMap<String, Adapter> = [
        adapter("clippy", &["rust"]),
        adapter("oxlint", &["typescript", "javascript"]),
        adapter("biome", &["typescript", "javascript", "json"]),
    ]
    .into_iter()
    .collect();
    Codebase::assemble(Config::parse(config).unwrap(), adapters).unwrap()
}

/// The files of the polyglot fixture of the CLI, with a Markdown file and a Dockerfile added
/// inside `packages/ui`.
const POLYGLOT: [&str; 20] = [
    ".codebase/config.toml",
    ".gitignore",
    "Cargo.toml",
    "Dockerfile",
    "README.md",
    "apps/web/package.json",
    "apps/web/src/main.ts",
    "apps/web/tsconfig.json",
    "crates/core-node/Cargo.toml",
    "crates/core-node/package.json",
    "crates/core-node/src/lib.rs",
    "crates/core-node/tsconfig.json",
    "crates/core/Cargo.toml",
    "crates/core/src/lib.rs",
    "package.json",
    "packages/ui/package.json",
    "packages/ui/src/index.ts",
    "packages/ui/tsconfig.json",
    "packages/ui/README.md",
    "packages/ui/Dockerfile",
];

fn routed(routing: &Routing) -> Vec<(&str, Vec<&str>)> {
    routing
        .routes()
        .iter()
        .map(|route| {
            (
                route.adapter(),
                route.files().iter().map(String::as_str).collect(),
            )
        })
        .collect()
}

fn uncovered(routing: &Routing) -> Vec<&str> {
    routing.uncovered().iter().map(String::as_str).collect()
}

#[test]
fn routes_the_polyglot_fixture_by_type_with_an_exception_for_a_folder() {
    let codebase = codebase(
        r#"
[intentions.lint.default]
rust = "clippy"
typescript = "oxlint"

[intentions.lint.folders."packages/ui"]
typescript = "biome"
"#,
    );
    let routing = route(&codebase, "lint", POLYGLOT);
    assert_eq!(
        routed(&routing),
        [
            ("biome", vec!["packages/ui/src/index.ts"]),
            (
                "clippy",
                vec!["crates/core-node/src/lib.rs", "crates/core/src/lib.rs"]
            ),
            ("oxlint", vec!["apps/web/src/main.ts"]),
        ]
    );
    // Markdown, Dockerfile, JSON and TOML have no default; biome declares json, but the
    // exception for packages/ui names only typescript.
    assert_eq!(
        uncovered(&routing),
        [
            ".codebase/config.toml",
            ".gitignore",
            "Cargo.toml",
            "Dockerfile",
            "README.md",
            "apps/web/package.json",
            "apps/web/tsconfig.json",
            "crates/core-node/Cargo.toml",
            "crates/core-node/package.json",
            "crates/core-node/tsconfig.json",
            "crates/core/Cargo.toml",
            "package.json",
            "packages/ui/package.json",
            "packages/ui/tsconfig.json",
            "packages/ui/README.md",
            "packages/ui/Dockerfile",
        ]
    );
}

#[test]
fn the_nearest_folder_exception_wins() {
    let codebase = codebase(
        r#"
[intentions.lint.folders.packages]
typescript = "oxlint"

[intentions.lint.folders."packages/ui"]
typescript = "biome"
"#,
    );
    let routing = route(
        &codebase,
        "lint",
        [
            "packages/ui/src/a.ts",
            "packages/ui/deep/er/b.ts",
            "packages/other/c.ts",
            "packages/d.ts",
            // Folders match by whole name, never by prefix of the text.
            "packages/uikit/e.ts",
            "packagesx/f.ts",
            "apps/g.ts",
        ],
    );
    assert_eq!(
        routed(&routing),
        [
            (
                "biome",
                vec!["packages/ui/src/a.ts", "packages/ui/deep/er/b.ts"]
            ),
            (
                "oxlint",
                vec![
                    "packages/other/c.ts",
                    "packages/d.ts",
                    "packages/uikit/e.ts"
                ]
            ),
        ]
    );
    assert_eq!(uncovered(&routing), ["packagesx/f.ts", "apps/g.ts"]);
}

#[test]
fn a_folder_that_does_not_name_the_language_lets_the_outer_one_decide() {
    let codebase = codebase(
        r#"
[intentions.lint.default]
typescript = "biome"

[intentions.lint.folders.packages]
typescript = "oxlint"

[intentions.lint.folders."packages/ui"]
rust = "clippy"
"#,
    );
    let routing = route(
        &codebase,
        "lint",
        [
            "packages/ui/a.ts",
            "packages/ui/b.rs",
            "apps/c.ts",
            "apps/d.rs",
        ],
    );
    assert_eq!(
        routed(&routing),
        [
            ("biome", vec!["apps/c.ts"]),
            ("clippy", vec!["packages/ui/b.rs"]),
            ("oxlint", vec!["packages/ui/a.ts"]),
        ]
    );
    assert_eq!(uncovered(&routing), ["apps/d.rs"]);
}

#[test]
fn an_adapter_named_alone_covers_the_languages_it_declares() {
    let codebase = codebase("[intentions.lint]\nadapter = \"biome\"\n");
    let routing = route(
        &codebase,
        "lint",
        ["a.ts", "b.js", "c.json", "d.rs", "e.md"],
    );
    assert_eq!(
        routed(&routing),
        [("biome", vec!["a.ts", "b.js", "c.json"])]
    );
    assert_eq!(uncovered(&routing), ["d.rs", "e.md"]);
}

#[test]
fn a_default_for_a_language_wins_over_the_adapter_named_alone() {
    let codebase = codebase(
        r#"
[intentions.lint]
adapter = "biome"

[intentions.lint.default]
typescript = "oxlint"
"#,
    );
    let routing = route(&codebase, "lint", ["a.ts", "b.json"]);
    assert_eq!(
        routed(&routing),
        [("biome", vec!["b.json"]), ("oxlint", vec!["a.ts"])]
    );
}

#[test]
fn an_intention_the_configuration_does_not_name_covers_nothing() {
    let codebase = codebase("[intentions.lint]\nadapter = \"biome\"\n");
    let routing = route(&codebase, "format", ["a.ts", "b.rs"]);
    assert!(routing.routes().is_empty());
    assert_eq!(uncovered(&routing), ["a.ts", "b.rs"]);
}

#[test]
fn a_file_listed_twice_is_routed_once() {
    let codebase = codebase("[intentions.lint.default]\nrust = \"clippy\"\n");
    let routing = route(&codebase, "lint", ["a.rs", "b.md", "a.rs", "b.md"]);
    assert_eq!(routed(&routing), [("clippy", vec!["a.rs"])]);
    assert_eq!(uncovered(&routing), ["b.md"]);
}

#[test]
fn no_files_gives_an_empty_routing() {
    let codebase = codebase("[intentions.lint]\nadapter = \"biome\"\n");
    let routing = route(&codebase, "lint", Vec::<String>::new());
    assert!(routing.routes().is_empty());
    assert!(routing.uncovered().is_empty());
}

/// The invariant: whatever the files, each is routed to at most one adapter, that adapter
/// declares the file's type, and nothing is lost or invented.
#[test]
fn each_file_goes_to_at_most_one_adapter_that_declares_its_type() {
    let codebase = codebase(
        r#"
[intentions.lint]
adapter = "biome"

[intentions.lint.default]
rust = "clippy"
typescript = "oxlint"

[intentions.lint.folders.a]
javascript = "oxlint"
json = "biome"

[intentions.lint.folders."a/b"]
typescript = "biome"
"#,
    );
    let folders = ["", "a/", "a/b/", "a/b/c/", "ab/", "x/a/b/"];
    let names = [
        "m.rs",
        "m.ts",
        "m.tsx",
        "m.js",
        "m.json",
        "m.toml",
        "m.md",
        "m.yml",
        "Dockerfile",
        "LICENSE",
    ];
    let files: Vec<String> = folders
        .iter()
        .flat_map(|folder| names.iter().map(move |name| format!("{folder}{name}")))
        .collect();
    let routing = route(&codebase, "lint", &files);

    let mut seen = std::collections::BTreeSet::new();
    for route in routing.routes() {
        let adapter = codebase.adapter(route.adapter()).unwrap();
        let served = adapter.intention("lint").unwrap();
        for file in route.files() {
            assert!(seen.insert(file.clone()), "{file} routed twice");
            let file_type = FileType::of_path(file).expect("a routed file has a type");
            assert!(
                served.covers(file_type),
                "{} does not declare {file_type} for {file}",
                route.adapter()
            );
        }
    }
    for file in routing.uncovered() {
        assert!(
            seen.insert(file.clone()),
            "{file} both routed and uncovered"
        );
    }
    assert_eq!(seen, files.iter().cloned().collect());
}

#[test]
fn a_path_that_is_not_clean_is_refused_not_routed() {
    let codebase = codebase(
        "[intentions.lint.default]\nrust = \"clippy\"\n\n\
         [intentions.lint.folders.\"packages/ui\"]\ntypescript = \"biome\"\n",
    );
    for path in [
        "./packages/ui/a.ts",
        "packages/ui/../uikit/a.ts",
        "/packages/ui/a.ts",
        "packages\\ui\\a.ts",
        "packages//ui/a.ts",
        "a.rs\0",
        "",
    ] {
        let error = route_checked(&codebase, "lint", ["src/lib.rs", path]).unwrap_err();
        assert!(error.to_string().contains("path"), "{path:?}: {error}");
    }
}
