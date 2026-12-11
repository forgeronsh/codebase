use super::{Adapter, AdapterError, Capability, Granted, OutputFormat, RequestError, Scope};

const OXLINT: &str = r#"
name = "oxlint"
provider = "oxlint"
executable = "oxlint"

[intentions.lint]
output = "codebase-json"
capabilities = ["check", "fix", "files", "position", "rule"]
check = ["--format=json"]
fix = ["--fix"]
"#;

const ESLINT_SARIF: &str = r#"
name = "eslint-sarif"
provider = "eslint"
executable = "eslint"

[intentions.lint]
output = "sarif"
capabilities = ["check", "position", "rule"]
check = ["--format", "@microsoft/eslint-formatter-sarif"]
"#;

fn parse_err(source: &str) -> String {
    match Adapter::parse(source) {
        Ok(adapter) => panic!("expected a refusal, parsed {adapter:?}"),
        Err(error) => error.to_string(),
    }
}

fn request_err(adapter: &Adapter, intention: &str, needed: &[Capability]) -> String {
    match adapter.require(intention, needed) {
        Ok(served) => panic!("expected a refusal, got {served:?}"),
        Err(error) => error.to_string(),
    }
}

#[test]
fn parses_a_valid_adapter() {
    let adapter = Adapter::parse(OXLINT).unwrap();
    assert_eq!(adapter.name(), "oxlint");
    assert_eq!(adapter.provider(), "oxlint");
    assert_eq!(adapter.executable(), "oxlint");
    assert_eq!(adapter.intentions().collect::<Vec<_>>(), ["lint"]);

    let lint = adapter.intention("lint").unwrap();
    assert_eq!(lint.output(), OutputFormat::CodebaseJson);
    let granted = adapter.require("lint", &[]).unwrap();
    assert_eq!(granted.output(), OutputFormat::CodebaseJson);
    assert_eq!(
        granted.check_args(),
        Some(&["--format=json".to_owned()][..])
    );
    assert_eq!(granted.fix_args(), Some(&["--fix".to_owned()][..]));
    for capability in [
        Capability::Check,
        Capability::Fix,
        Capability::Files,
        Capability::Position,
        Capability::Rule,
    ] {
        assert!(lint.declares(capability), "{capability} not declared");
    }
}

#[test]
fn one_adapter_may_serve_several_intentions() {
    let adapter = Adapter::parse(
        r#"
name = "biome"
provider = "biome"
executable = "biome"

[intentions.format]
output = "codebase-json"
capabilities = ["check", "fix"]
check = ["format", "--reporter=json"]
fix = ["format", "--write"]

[intentions.lint]
output = "codebase-json"
capabilities = ["check"]
check = ["lint", "--reporter=json"]
"#,
    )
    .unwrap();
    assert_eq!(adapter.intentions().collect::<Vec<_>>(), ["format", "lint"]);
    assert!(
        adapter
            .intention("format")
            .unwrap()
            .declares(Capability::Fix)
    );
    assert!(!adapter.intention("lint").unwrap().declares(Capability::Fix));
}

#[test]
fn refuses_an_unknown_field() {
    let message = parse_err(&OXLINT.replace("provider =", "colour = \"red\"\nprovider ="));
    assert!(message.contains("colour"), "{message}");

    let message = parse_err(&OXLINT.replace("output =", "outptu = \"json\"\noutput ="));
    assert!(message.contains("outptu"), "{message}");
}

#[test]
fn refuses_an_unknown_capability() {
    let message = parse_err(&OXLINT.replace("\"rule\"]", "\"rule\", \"teleport\"]"));
    assert!(message.contains("teleport"), "{message}");
    assert!(
        message.contains("intentions.lint.capabilities"),
        "{message}"
    );
}

#[test]
fn refuses_an_unknown_output_format() {
    let message = parse_err(&OXLINT.replace("output = \"codebase-json\"", "output = \"xml\""));
    assert!(message.contains("xml"), "{message}");
    assert!(message.contains("intentions.lint.output"), "{message}");
}

#[test]
fn every_dialect_is_accepted_by_its_name() {
    for (name, format) in [
        ("codebase-json", OutputFormat::CodebaseJson),
        ("codebase-lines", OutputFormat::CodebaseLines),
        ("sarif", OutputFormat::Sarif),
        ("cargo-json", OutputFormat::CargoJson),
        ("gitleaks-json", OutputFormat::GitleaksJson),
        ("rustfmt-diff", OutputFormat::RustfmtDiff),
    ] {
        let source = OXLINT.replace(
            "output = \"codebase-json\"",
            &format!("output = \"{name}\""),
        );
        let adapter = Adapter::parse(&source).unwrap();
        assert_eq!(
            adapter.intention("lint").unwrap().output(),
            format,
            "{name}"
        );
        assert_eq!(format.as_str(), name);
    }
    assert_eq!(OutputFormat::ALL.len(), 6);
}

#[test]
fn the_bare_names_of_a_syntax_are_refused_and_the_message_names_the_dialects() {
    for bare in ["json", "lines"] {
        let message = parse_err(&OXLINT.replace(
            "output = \"codebase-json\"",
            &format!("output = \"{bare}\""),
        ));
        assert!(message.contains("intentions.lint.output"), "{message}");
        assert!(message.contains(&format!("`{bare}`")), "{message}");
        for dialect in OutputFormat::ALL {
            assert!(
                message.contains(&format!("`{}`", dialect.as_str())),
                "{bare}: the message does not name {dialect}: {message}"
            );
        }
    }
}

#[test]
fn refuses_a_missing_required_field() {
    for field in ["name", "provider", "executable"] {
        let source: String = OXLINT
            .lines()
            .filter(|line| !line.starts_with(&format!("{field} =")))
            .map(|line| format!("{line}\n"))
            .collect();
        let message = parse_err(&source);
        assert!(message.contains(field), "{field}: {message}");
    }
    for field in ["output", "capabilities"] {
        let source: String = OXLINT
            .lines()
            .filter(|line| !line.starts_with(&format!("{field} =")))
            .map(|line| format!("{line}\n"))
            .collect();
        let message = parse_err(&source);
        assert!(message.contains(field), "{field}: {message}");
    }
}

#[test]
fn refuses_an_adapter_without_intentions() {
    let source = "name = \"x\"\nprovider = \"x\"\nexecutable = \"x\"\n";
    let message = parse_err(source);
    assert!(message.contains("intentions"), "{message}");

    let message = parse_err(&format!("{source}[intentions]\n"));
    assert!(message.contains("intentions"), "{message}");
}

#[test]
fn refuses_a_blank_required_field() {
    let message = parse_err(&OXLINT.replace("executable = \"oxlint\"", "executable = \"  \""));
    assert!(message.contains("executable"), "{message}");
}

#[test]
fn refuses_a_capability_without_its_arguments_and_the_reverse() {
    let message = parse_err(&OXLINT.replace("fix = [\"--fix\"]\n", ""));
    assert!(message.contains("intentions.lint.fix"), "{message}");
    assert!(message.contains("oxlint"), "{message}");

    let message = parse_err(&OXLINT.replace("\"fix\", ", ""));
    assert!(message.contains("intentions.lint.fix"), "{message}");

    let message = parse_err(&OXLINT.replace("\"check\", ", ""));
    assert!(message.contains("intentions.lint.check"), "{message}");
}

#[test]
fn refuses_a_capability_it_does_not_declare() {
    let adapter = Adapter::parse(ESLINT_SARIF).unwrap();
    let message = request_err(&adapter, "lint", &[Capability::Check, Capability::Fix]);
    assert!(message.contains("eslint-sarif"), "{message}");
    assert!(message.contains("`lint`"), "{message}");
    assert!(message.contains("`fix`"), "{message}");
    assert!(
        !message.contains("`check`"),
        "only what is missing: {message}"
    );
    // It says what to do, not only what is wrong.
    assert!(message.contains("choose"), "{message}");
}

#[test]
fn names_every_missing_capability() {
    let adapter = Adapter::parse(ESLINT_SARIF).unwrap();
    let message = request_err(&adapter, "lint", &[Capability::Fix, Capability::Files]);
    assert!(message.contains("`fix`"), "{message}");
    assert!(message.contains("`files`"), "{message}");
}

#[test]
fn refuses_an_intention_it_does_not_serve() {
    let adapter = Adapter::parse(ESLINT_SARIF).unwrap();
    let error = adapter.require("format", &[Capability::Check]).unwrap_err();
    assert!(matches!(error, RequestError::IntentionNotServed { .. }));
    let message = error.to_string();
    assert!(message.contains("eslint-sarif"), "{message}");
    assert!(message.contains("`format`"), "{message}");
    assert!(
        message.contains("`lint`"),
        "the intentions it serves: {message}"
    );
}

#[test]
fn grants_what_it_declares() {
    let adapter = Adapter::parse(OXLINT).unwrap();
    let lint = adapter
        .require(
            "lint",
            &[Capability::Check, Capability::Fix, Capability::Position],
        )
        .unwrap();
    assert_eq!(lint.fix_args(), Some(&["--fix".to_owned()][..]));
    assert!(lint.declares(Capability::Position));
    assert!(adapter.require("lint", &[]).is_ok());
}

#[test]
fn a_grant_gives_no_arguments_for_a_capability_not_declared() {
    let adapter = Adapter::parse(ESLINT_SARIF).unwrap();
    let lint: Granted<'_> = adapter.require("lint", &[Capability::Check]).unwrap();
    assert!(lint.check_args().is_some());
    assert!(!lint.declares(Capability::Fix));
    assert_eq!(lint.fix_args(), None);
}

#[test]
fn refuses_empty_arguments() {
    for (field, empty) in [
        (
            "check",
            OXLINT.replace("check = [\"--format=json\"]", "check = []"),
        ),
        ("fix", OXLINT.replace("fix = [\"--fix\"]", "fix = []")),
    ] {
        assert_ne!(empty, OXLINT, "the fixture must change for {field}");
        let error = Adapter::parse(&empty).unwrap_err();
        assert!(
            matches!(&error, AdapterError::Invalid { field: named, .. } if *named == format!("intentions.lint.{field}")),
            "{error:?}"
        );
        let message = error.to_string();
        assert!(
            message.contains(&format!("intentions.lint.{field}")),
            "{message}"
        );
        assert!(message.contains("empty"), "{message}");
    }
}

#[test]
fn a_syntax_error_is_an_adapter_error() {
    assert!(matches!(
        Adapter::parse("name = "),
        Err(AdapterError::Syntax(_))
    ));
}

#[test]
fn a_field_path_quotes_an_intention_name_that_is_not_a_bare_key() {
    let source = OXLINT
        .replace("[intentions.lint]", "[intentions.\"lint.x\"]")
        .replace("output = \"codebase-json\"", "output = \"xml\"");
    let error = Adapter::parse(&source).unwrap_err();
    assert!(
        matches!(&error, AdapterError::Invalid { field, .. } if field == "intentions.\"lint.x\".output"),
        "{error:?}"
    );
    let message = error.to_string();
    assert!(
        message.contains("intentions.\"lint.x\".output"),
        "{message}"
    );
    assert!(!message.contains("intentions.lint.x"), "{message}");
}

#[test]
fn a_field_path_escapes_what_a_quoted_key_escapes() {
    let source = OXLINT
        .replace("[intentions.lint]", "[intentions.'say \"hi\"\\now']")
        .replace("output = \"codebase-json\"", "output = \"xml\"");
    let message = parse_err(&source);
    assert!(
        message.contains(r#"intentions."say \"hi\"\\now".output"#),
        "{message}"
    );
}

#[test]
fn a_bare_intention_name_stays_unquoted() {
    let source = OXLINT
        .replace("[intentions.lint]", "[intentions.lint-fast_2]")
        .replace("output = \"codebase-json\"", "output = \"xml\"");
    let message = parse_err(&source);
    assert!(
        message.contains("intentions.lint-fast_2.output"),
        "{message}"
    );
}

/// Words that only the code knows: none may reach the person fixing their adapter.
const RUST_NAMES: [&str; 6] = [
    "IntentionDocument",
    "Document",
    "struct",
    "BTreeMap",
    "Vec<",
    "String",
];

fn assert_no_rust_name(message: &str) {
    for name in RUST_NAMES {
        assert!(!message.contains(name), "`{name}` in: {message}");
    }
}

#[test]
fn an_intention_that_is_not_a_table_is_named_with_its_expected_shape() {
    let source =
        "name = \"x\"\nprovider = \"x\"\nexecutable = \"x\"\n\n[intentions]\nlint = \"json\"\n";
    let error = Adapter::parse(source).unwrap_err();
    assert!(matches!(error, AdapterError::Syntax(_)), "{error:?}");
    let message = error.to_string();
    assert!(message.contains("`intentions.lint`"), "{message}");
    assert!(message.contains("table"), "{message}");
    assert!(message.contains("output"), "{message}");
    assert!(message.contains("capabilities"), "{message}");
    assert_no_rust_name(&message);

    let message = parse_err(&source.replace("[intentions]\nlint", "[intentions]\n\"lint.x\""));
    assert!(message.contains("`intentions.\"lint.x\"`"), "{message}");
    assert_no_rust_name(&message);
}

#[test]
fn intentions_that_are_not_a_table_are_named_with_their_expected_shape() {
    let message = parse_err("name = \"x\"\nprovider = \"x\"\nexecutable = \"x\"\nintentions = 3\n");
    assert!(message.contains("`intentions`"), "{message}");
    assert!(message.contains("table"), "{message}");
    assert_no_rust_name(&message);
}

#[test]
fn a_wrongly_shaped_field_shows_no_rust_name() {
    for source in [
        OXLINT.replace("capabilities = [", "capabilities = 3 #["),
        OXLINT.replace("output = \"codebase-json\"", "output = 3"),
        OXLINT.replace("check = [\"--format=json\"]", "check = \"--format=json\""),
        OXLINT.replace("name = \"oxlint\"", "name = []"),
    ] {
        assert_ne!(source, OXLINT);
        assert_no_rust_name(&parse_err(&source));
    }
}

#[test]
fn refuses_a_blank_argument() {
    for blank in ["", " ", "  ", "\\t", " \\t "] {
        for (field, written, lists) in [
            (
                "check",
                "check = [\"--format=json\"]",
                [
                    "check = [\"{}\"]",
                    "check = [\"{}\", \"--x\"]",
                    "check = [\"--x\", \"{}\"]",
                ],
            ),
            (
                "fix",
                "fix = [\"--fix\"]",
                [
                    "fix = [\"{}\"]",
                    "fix = [\"{}\", \"--x\"]",
                    "fix = [\"--x\", \"{}\"]",
                ],
            ),
        ] {
            for list in lists {
                let source = OXLINT.replace(written, &list.replace("{}", blank));
                assert_ne!(source, OXLINT, "the fixture must change for {field}");
                let error = Adapter::parse(&source).unwrap_err();
                let path = format!("intentions.lint.{field}");
                assert!(
                    matches!(&error, AdapterError::Invalid { field: named, .. } if *named == path),
                    "{list:?} with {blank:?}: {error:?}"
                );
                let message = error.to_string();
                assert!(message.contains(&format!("`{path}`")), "{message}");
                assert!(message.contains("blank"), "{message}");
            }
        }
    }
}

#[test]
fn a_blank_argument_is_named_by_the_quoted_field_path() {
    let source = OXLINT
        .replace("[intentions.lint]", "[intentions.\"lint.x\"]")
        .replace("fix = [\"--fix\"]", "fix = [\"--fix\", \"\\t\"]");
    let error = Adapter::parse(&source).unwrap_err();
    assert!(
        matches!(&error, AdapterError::Invalid { field, .. } if field == "intentions.\"lint.x\".fix"),
        "{error:?}"
    );
}

#[test]
fn an_argument_with_spaces_around_a_word_is_kept() {
    let source = OXLINT.replace("fix = [\"--fix\"]", "fix = [\" --fix \"]");
    let adapter = Adapter::parse(&source).unwrap();
    let lint = adapter.require("lint", &[Capability::Fix]).unwrap();
    assert_eq!(lint.fix_args(), Some(&[" --fix ".to_owned()][..]));
}

const WITH_LANGUAGES: &str = r#"
name = "biome"
provider = "biome"
executable = "biome"

[intentions.lint]
output = "codebase-json"
capabilities = ["check"]
check = ["--reporter=json"]
languages = ["typescript", "javascript", "json"]

[intentions.format]
output = "codebase-lines"
capabilities = ["check"]
check = ["--check"]
languages = ["typescript"]
"#;

#[test]
fn an_adapter_declares_its_languages_for_each_intention() {
    use crate::filetype::FileType;

    let adapter = Adapter::parse(WITH_LANGUAGES).unwrap();
    let lint = adapter.intention("lint").unwrap();
    assert_eq!(
        lint.languages().collect::<Vec<_>>(),
        [FileType::TypeScript, FileType::JavaScript, FileType::Json]
    );
    assert!(lint.covers(FileType::Json));
    assert!(!lint.covers(FileType::Rust));
    let format = adapter.intention("format").unwrap();
    assert!(format.covers(FileType::TypeScript));
    assert!(!format.covers(FileType::Json));
}

#[test]
fn an_adapter_that_declares_no_language_covers_none() {
    use crate::filetype::FileType;

    let adapter = Adapter::parse(OXLINT).unwrap();
    let lint = adapter.intention("lint").unwrap();
    assert_eq!(lint.languages().count(), 0);
    for file_type in FileType::ALL {
        assert!(!lint.covers(file_type), "{file_type}");
    }
}

#[test]
fn an_unknown_language_is_refused_with_its_field_and_the_known_ones() {
    let source = WITH_LANGUAGES.replace("\"json\"]", "\"cobol\"]");
    let error = Adapter::parse(&source).unwrap_err();
    assert!(
        matches!(&error, AdapterError::Invalid { field, .. } if field == "intentions.lint.languages"),
        "{error:?}"
    );
    let message = error.to_string();
    assert!(message.contains("`cobol`"), "{message}");
    assert!(message.contains("`typescript`"), "{message}");
}

#[test]
fn a_language_is_checked_by_require_language_before_any_provider_runs() {
    use crate::filetype::FileType;

    let adapter = Adapter::parse(WITH_LANGUAGES).unwrap();
    assert_eq!(adapter.require_language("lint", FileType::Json), Ok(()));
    let error = adapter
        .require_language("lint", FileType::Rust)
        .unwrap_err();
    assert!(
        matches!(&error, RequestError::LanguageNotDeclared { language, .. } if *language == FileType::Rust),
        "{error:?}"
    );
    let message = error.to_string();
    assert!(message.contains("`biome`"), "{message}");
    assert!(message.contains("`rust`"), "{message}");
    assert!(message.contains("`lint`"), "{message}");
    assert!(message.contains("`typescript`"), "{message}");
    assert!(matches!(
        adapter.require_language("test", FileType::Rust),
        Err(RequestError::IntentionNotServed { .. })
    ));
}

#[test]
fn an_adapter_with_no_language_names_that_in_the_refusal() {
    use crate::filetype::FileType;

    let adapter = Adapter::parse(OXLINT).unwrap();
    let message = adapter
        .require_language("lint", FileType::Rust)
        .unwrap_err()
        .to_string();
    assert!(message.contains("declares no language"), "{message}");
}

const FILE_LINTER: &str = r#"
name = "oxlint"
provider = "oxlint"
executable = "oxlint"

[intentions.lint]
output = "codebase-json"
capabilities = ["check", "files"]
scope = "files"
check = ["--format=json", "--", "{files}"]
languages = ["typescript"]
"#;

fn scope_of(adapter: &Adapter) -> Scope {
    adapter.require("lint", &[]).unwrap().scope()
}

#[test]
fn an_adapter_without_a_scope_runs_once_at_the_root() {
    let adapter = Adapter::parse(OXLINT).unwrap();
    assert_eq!(scope_of(&adapter), Scope::Workspace);
    let granted = adapter.require("lint", &[Capability::Check]).unwrap();
    // A workspace-scoped tool gets no file list, whatever the selection.
    assert_eq!(
        granted.check_args_for(&["a.ts".to_owned()]),
        Some(vec!["--format=json".to_owned()])
    );
}

#[test]
fn a_file_scoped_adapter_gets_the_files_where_it_says() {
    let adapter = Adapter::parse(FILE_LINTER).unwrap();
    assert_eq!(scope_of(&adapter), Scope::Files);
    let granted = adapter
        .require("lint", &[Capability::Check, Capability::Files])
        .unwrap();
    let files = ["src/a.ts".to_owned(), "src/b c.ts".to_owned()];
    assert_eq!(
        granted.check_args_for(&files),
        Some(vec![
            "--format=json".to_owned(),
            "--".to_owned(),
            "src/a.ts".to_owned(),
            "src/b c.ts".to_owned(),
        ])
    );
}

#[test]
fn the_scope_names_are_the_toml_vocabulary() {
    for scope in Scope::ALL {
        assert_eq!(Scope::from_name(scope.as_str()), Some(scope));
    }
    assert_eq!(Scope::from_name("project"), None);
    let message = parse_err(&FILE_LINTER.replace("\"files\"\ncheck", "\"project\"\ncheck"));
    assert!(message.contains("intentions.lint.scope"), "{message}");
    assert!(message.contains("`project`"), "{message}");
    assert!(message.contains("`workspace`, `files`"), "{message}");
}

#[test]
fn a_file_scope_needs_the_files_capability() {
    let message = parse_err(&FILE_LINTER.replace("[\"check\", \"files\"]", "[\"check\"]"));
    assert!(message.contains("intentions.lint.scope"), "{message}");
    assert!(message.contains("`files`"), "{message}");
}

#[test]
fn a_file_scope_needs_the_placeholder_once_after_the_end_of_options() {
    let without = FILE_LINTER.replace("\"--\", \"{files}\"", "\"--strict\"");
    assert!(parse_err(&without).contains("{files}"));
    let twice = FILE_LINTER.replace("\"{files}\"", "\"{files}\", \"--\", \"{files}\"");
    assert!(parse_err(&twice).contains("once"));
    // A file named like an option must not be read as one.
    let bare = FILE_LINTER.replace("\"--\", \"{files}\"", "\"{files}\"");
    assert!(parse_err(&bare).contains("`--`"));
    // The whole placeholder is there; another argument holds it too.
    let glued = FILE_LINTER.replace("\"{files}\"", "\"{files}\", \"--x={files}\"");
    assert!(parse_err(&glued).contains("inside an argument"));
}

#[test]
fn the_fix_of_a_file_scoped_adapter_ends_with_the_end_of_options() {
    let fixing = FILE_LINTER.replace("[\"check\", \"files\"]", "[\"check\", \"fix\", \"files\"]");
    // The routed files follow the `fix` arguments: `--` last, so that no file is read as an option.
    let good = fixing.replace("languages", "fix = [\"--fix\", \"--\"]\nlanguages");
    assert!(Adapter::parse(&good).is_ok());
    let bare = fixing.replace("languages", "fix = [\"--fix\"]\nlanguages");
    let message = parse_err(&bare);
    assert!(message.contains("intentions.lint.fix"), "{message}");
    assert!(message.contains("`--`"), "{message}");
    let inside = fixing.replace("languages", "fix = [\"--\", \"--fix\"]\nlanguages");
    assert!(parse_err(&inside).contains("intentions.lint.fix"));
    // A workspace-scoped adapter has no files after its `fix`: no such rule.
    assert!(Adapter::parse(&OXLINT.replace("[\"--fix\"]", "[\"--fix\", \"--strict\"]")).is_ok());
}

#[test]
fn a_file_scope_without_check_arguments_is_refused() {
    let source = FILE_LINTER
        .replace("[\"check\", \"files\"]", "[\"files\"]")
        .replace("check = [\"--format=json\", \"--\", \"{files}\"]\n", "");
    assert!(parse_err(&source).contains("intentions.lint.scope"));
}

#[test]
fn only_a_file_scoped_check_may_hold_the_placeholder() {
    let workspace = OXLINT.replace("[\"--format=json\"]", "[\"--\", \"{files}\"]");
    let message = parse_err(&workspace);
    assert!(message.contains("intentions.lint.check"), "{message}");
    assert!(message.contains("scope"), "{message}");
    let fix = OXLINT.replace("[\"--fix\"]", "[\"--fix\", \"--\", \"{files}\"]");
    assert!(parse_err(&fix).contains("intentions.lint.fix"));
}

#[test]
fn an_adapter_may_declare_how_its_executable_prints_the_version() {
    let with = OXLINT.replace(
        "executable = \"oxlint\"",
        "executable = \"oxlint\"\nversion = [\"--version\"]",
    );
    let adapter = Adapter::parse(&with).unwrap();
    assert_eq!(
        adapter.version_args(),
        Some(["--version".to_owned()].as_slice())
    );
    assert_eq!(Adapter::parse(OXLINT).unwrap().version_args(), None);
}

#[test]
fn an_empty_or_blank_version_is_refused_and_named() {
    let empty = OXLINT.replace(
        "executable = \"oxlint\"",
        "executable = \"oxlint\"\nversion = []",
    );
    let message = parse_err(&empty);
    assert!(
        message.contains("version") && message.contains("empty"),
        "{message}"
    );
    let blank = OXLINT.replace(
        "executable = \"oxlint\"",
        "executable = \"oxlint\"\nversion = [\"-V\", \" \"]",
    );
    let message = parse_err(&blank);
    assert!(
        message.contains("version") && message.contains("position 2"),
        "{message}"
    );
}

#[test]
fn the_unsafe_level_is_arguments_added_to_fix() {
    let adapter = Adapter::parse(&OXLINT.replace(
        "fix = [\"--fix\"]",
        "fix = [\"--fix\"]\nunsafe-fix = [\"--fix-dangerously\"]",
    ))
    .unwrap();
    let granted = adapter.require("lint", &[Capability::Fix]).unwrap();
    assert_eq!(granted.fix_args(), Some(&["--fix".to_owned()][..]));
    assert_eq!(
        granted.unsafe_fix_args(),
        Some(&["--fix-dangerously".to_owned()][..])
    );
}

#[test]
fn a_tool_with_no_unsafe_level_declares_none() {
    let adapter = Adapter::parse(OXLINT).unwrap();
    let granted = adapter.require("lint", &[Capability::Fix]).unwrap();
    assert_eq!(granted.unsafe_fix_args(), None);
}

#[test]
fn an_unsafe_level_without_fix_or_empty_or_blank_is_refused_with_its_field() {
    for (source, wanted) in [
        (
            ESLINT_SARIF.to_owned() + "unsafe-fix = [\"--unsafe\"]\n",
            "no `fix`",
        ),
        (
            OXLINT.replace("fix = [\"--fix\"]", "fix = [\"--fix\"]\nunsafe-fix = []"),
            "is empty",
        ),
        (
            OXLINT.replace(
                "fix = [\"--fix\"]",
                "fix = [\"--fix\"]\nunsafe-fix = [\" \"]",
            ),
            "blank argument",
        ),
    ] {
        let message = parse_err(&source);
        assert!(message.contains("intentions.lint.unsafe-fix"), "{message}");
        assert!(message.contains(wanted), "{message}");
    }
}
