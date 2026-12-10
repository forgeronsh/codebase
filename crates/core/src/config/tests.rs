use std::collections::BTreeMap;

use std::time::Duration;

use super::{AssembleError, Codebase, Config, ConfigError, Limits};
use crate::adapter::Adapter;

const CONFIG: &str = r#"
[intentions.lint]
adapter = "oxlint"

[intentions.format]
adapter = "oxfmt"
"#;

const OXLINT: &str = r#"
name = "oxlint"
provider = "oxlint"
executable = "oxlint"

[intentions.lint]
output = "json"
capabilities = ["check", "position", "rule"]
check = ["--format=json"]
"#;

const OXFMT: &str = r#"
name = "oxfmt"
provider = "oxfmt"
executable = "oxfmt"

[intentions.format]
output = "lines"
capabilities = ["check", "fix"]
check = ["--check"]
fix = ["--write"]
"#;

fn config_err(source: &str) -> ConfigError {
    match Config::parse(source) {
        Ok(config) => panic!("expected a refusal, parsed {config:?}"),
        Err(error) => error,
    }
}

fn adapters(sources: &[(&str, &str)]) -> BTreeMap<String, Adapter> {
    sources
        .iter()
        .map(|(name, source)| ((*name).to_owned(), Adapter::parse(source).unwrap()))
        .collect()
}

#[test]
fn parses_which_adapter_serves_which_intention() {
    let config = Config::parse(CONFIG).unwrap();
    assert_eq!(
        config.intentions().collect::<Vec<_>>(),
        [("format", "oxfmt"), ("lint", "oxlint")]
    );
    assert_eq!(config.adapter_for("lint"), Some("oxlint"));
    assert_eq!(config.adapter_for("test"), None);
    assert_eq!(config.adapters().collect::<Vec<_>>(), ["oxfmt", "oxlint"]);
}

#[test]
fn an_empty_configuration_serves_nothing() {
    let config = Config::parse("").unwrap();
    assert_eq!(config.intentions().count(), 0);
}

#[test]
fn a_syntax_error_names_its_line() {
    let error = config_err("[intentions.lint]\nadapter = \"oxlint\"\nadapter = = 3\n");
    assert_eq!(error.line(), Some(3), "{error}");
    assert!(error.to_string().starts_with("line 3: "), "{error}");
}

#[test]
fn an_unknown_field_names_its_line_and_the_field() {
    let error = config_err("[intentions.lint]\nadapter = \"oxlint\"\nprovider = \"x\"\n");
    assert_eq!(error.line(), Some(3), "{error}");
    assert!(error.message().contains("provider"), "{error}");
}

#[test]
fn a_missing_adapter_field_is_refused() {
    let error = config_err("\n[intentions.lint]\n");
    assert_eq!(error.line(), Some(2), "{error}");
    assert!(error.message().contains("adapter"), "{error}");
}

#[test]
fn an_adapter_name_that_is_not_a_file_name_is_refused_at_its_line() {
    for name in ["", " ", "../oxlint", "a/b", "a\\\\b", ".hidden", "ox lint"] {
        let source = format!("[intentions.lint]\n\nadapter = \"{name}\"\n");
        let error = config_err(&source);
        assert_eq!(error.line(), Some(3), "{name}: {error}");
        assert!(
            error.message().contains("intentions.lint.adapter"),
            "{name}: {error}"
        );
    }
}

#[test]
fn an_intention_name_holding_a_dot_is_quoted_in_the_field_path() {
    let error = config_err("[intentions.\"lint.x\"]\nadapter = \"../oxlint\"\n");
    assert_eq!(error.line(), Some(2), "{error}");
    let message = error.message();
    assert!(
        message.contains("`intentions.\"lint.x\".adapter`"),
        "{message}"
    );
    assert!(!message.contains("intentions.lint.x"), "{message}");
}

const RUST_NAMES: [&str; 6] = [
    "IntentionDocument",
    "Document",
    "struct",
    "BTreeMap",
    "Spanned",
    "String",
];

fn assert_no_rust_name(message: &str) {
    for name in RUST_NAMES {
        assert!(!message.contains(name), "`{name}` in: {message}");
    }
}

#[test]
fn an_intention_that_is_not_a_table_is_named_with_its_expected_shape() {
    let error = config_err("[intentions]\nlint = \"oxlint\"\n");
    assert_eq!(error.line(), Some(2), "{error}");
    let message = error.message();
    assert!(message.contains("`intentions.lint`"), "{message}");
    assert!(message.contains("table"), "{message}");
    assert!(message.contains("adapter"), "{message}");
    assert_no_rust_name(message);

    let error = config_err("[intentions]\n\"lint.x\" = 3\n");
    assert!(
        error.message().contains("`intentions.\"lint.x\"`"),
        "{error}"
    );
    assert_no_rust_name(error.message());
}

#[test]
fn intentions_that_are_not_a_table_are_named_with_their_expected_shape() {
    let error = config_err("intentions = 3\n");
    assert_eq!(error.line(), Some(1), "{error}");
    assert!(error.message().contains("`intentions`"), "{error}");
    assert!(error.message().contains("table"), "{error}");
    assert_no_rust_name(error.message());
}

#[test]
fn a_wrongly_shaped_field_shows_no_rust_name() {
    for source in [
        "[intentions.lint]\nadapter = 3\n",
        "[intentions.lint]\nadapter = [\"oxlint\"]\n",
        "intentions = []\n",
    ] {
        assert_no_rust_name(config_err(source).message());
    }
}

#[test]
fn crlf_line_endings_count_lines_the_same() {
    let error = config_err("[intentions.lint]\r\nadapter = \"oxlint\"\r\nother = 1\r\n");
    assert_eq!(error.line(), Some(3), "{error}");
}

#[test]
fn assembles_the_adapters_the_configuration_names() {
    let config = Config::parse(CONFIG).unwrap();
    let codebase =
        Codebase::assemble(config, adapters(&[("oxlint", OXLINT), ("oxfmt", OXFMT)])).unwrap();
    assert_eq!(
        codebase.adapter_for("lint").map(Adapter::name),
        Some("oxlint")
    );
    assert_eq!(
        codebase.adapter_for("format").map(Adapter::name),
        Some("oxfmt")
    );
    assert!(codebase.adapter_for("test").is_none());
}

#[test]
fn swapping_a_provider_is_changing_the_configuration() {
    const ESLINT: &str = r#"
name = "eslint"
provider = "eslint"
executable = "eslint"

[intentions.lint]
output = "sarif"
capabilities = ["check"]
check = ["--format", "sarif"]
"#;
    let config = Config::parse("[intentions.lint]\nadapter = \"eslint\"\n").unwrap();
    let codebase = Codebase::assemble(config, adapters(&[("eslint", ESLINT)])).unwrap();
    assert_eq!(
        codebase.adapter_for("lint").map(Adapter::provider),
        Some("eslint")
    );
}

#[test]
fn an_adapter_that_is_not_given_is_refused_at_its_line() {
    let config = Config::parse(CONFIG).unwrap();
    let error = Codebase::assemble(config, adapters(&[("oxlint", OXLINT)])).unwrap_err();
    assert!(
        matches!(&error, AssembleError::Missing { adapter, line: 6 } if adapter == "oxfmt"),
        "{error:?}"
    );
}

#[test]
fn an_adapter_whose_name_differs_from_its_file_is_refused() {
    let config = Config::parse("[intentions.lint]\nadapter = \"lint\"\n").unwrap();
    let error = Codebase::assemble(config, adapters(&[("lint", OXLINT)])).unwrap_err();
    assert!(
        matches!(&error, AssembleError::NameMismatch { expected, found } if expected == "lint" && found == "oxlint"),
        "{error:?}"
    );
}

#[test]
fn an_adapter_that_does_not_serve_its_intention_is_refused_at_its_line() {
    let config = Config::parse("[intentions.format]\nadapter = \"oxlint\"\n").unwrap();
    let error = Codebase::assemble(config, adapters(&[("oxlint", OXLINT)])).unwrap_err();
    assert!(
        matches!(&error, AssembleError::NotServed { line: 2, .. }),
        "{error:?}"
    );
    assert!(error.to_string().contains("format"), "{error}");
}

#[test]
fn without_limits_the_defaults_apply() {
    let defaults = Limits::default();
    assert_eq!(
        defaults.timeout(),
        Duration::from_secs(Limits::DEFAULT_TIMEOUT_SECONDS)
    );
    assert_eq!(
        defaults.output_bytes(),
        Limits::DEFAULT_OUTPUT_MIB * 1024 * 1024
    );
    for source in ["", CONFIG, "[limits]\n"] {
        assert_eq!(
            Config::parse(source).unwrap().limits(),
            defaults,
            "{source}"
        );
    }
}

#[test]
fn limits_set_in_the_configuration_apply() {
    let config = Config::parse("[limits]\ntimeout_seconds = 7\noutput_mib = 3\n").unwrap();
    assert_eq!(config.limits().timeout(), Duration::from_secs(7));
    assert_eq!(config.limits().output_bytes(), 3 * 1024 * 1024);

    // One limit set leaves the other at its default.
    let config = Config::parse("[limits]\noutput_mib = 1\n").unwrap();
    assert_eq!(config.limits().timeout(), Limits::default().timeout());
    assert_eq!(config.limits().output_bytes(), 1024 * 1024);
}

#[test]
fn an_invalid_limit_is_refused_at_its_line() {
    for (value, says) in [
        ("0", "is 0,"),
        ("-5", "is -5,"),
        ("\"fast\"", "is a string,"),
        ("1.5", "is a float,"),
        ("99999999999", "is 99999999999,"),
        ("[1]", "is an array,"),
    ] {
        for key in ["timeout_seconds", "output_mib"] {
            let source =
                format!("[intentions.lint]\nadapter = \"x\"\n\n[limits]\n{key} = {value}\n");
            let error = config_err(&source);
            assert_eq!(error.line(), Some(5), "{key} = {value}: {error}");
            assert!(error.message().contains(says), "{key} = {value}: {error}");
            assert!(
                error.message().contains("must be an integer from 1 to"),
                "{key} = {value}: {error}"
            );
            assert_no_rust_name(error.message());
        }
    }
}

#[test]
fn an_unknown_limit_is_refused_at_its_line() {
    let error = config_err("[limits]\ntimeout_seconds = 3\ntimeout = 4\n");
    assert_eq!(error.line(), Some(3), "{error}");
    assert!(error.message().contains("timeout"), "{error}");
    let error = config_err("limits = 3\n");
    assert_eq!(error.line(), Some(1), "{error}");
}
