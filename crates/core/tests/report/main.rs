//! A diagnostics result rendered for a person (normal, quiet, plain ASCII) and for an agent
//! (JSON). The snapshots are written by insta from the code (`cargo insta review`), never by hand;
//! every terminal view also passes the layout rules of the spike 08 style guide.

// The helpers are test code too: the lints that allow unwrap in tests see them through this.
#![cfg(test)]

mod fixture;
mod golden;
mod layout;
mod sarif;

use std::num::NonZeroU32;

use codebase_core::diagnostics::json::to_json;

use codebase_core::diagnostics::report::{FailedProvider, Next, Report, reason, skip};
use codebase_core::diagnostics::terminal::{
    ColorChoice, ColorEnv, Mode, Rendered, Style, color_enabled, render,
};
use codebase_core::diagnostics::{Diagnostic, Edit, Fix, Location, Region, Safety, Severity};
use fixture::{
    fixture, fixture_with_central_rules, fixture_with_failed, fixture_with_skipped,
    fixture_with_uncovered,
};
use layout::{layout_errors, strip_ansi};

/// Both streams in one text, so that one snapshot shows what a person sees and where.
fn streams(rendered: &Rendered) -> String {
    format!(
        "--- stdout\n{}--- stderr\n{}",
        rendered.stdout, rendered.stderr
    )
}

/// The rendering, checked against the layout rules before it is snapshotted.
fn checked(report: &Report, mode: Mode, style: Style) -> Rendered {
    let rendered = render(report, mode, style);
    for (stream, text) in [("stdout", &rendered.stdout), ("stderr", &rendered.stderr)] {
        let errors = layout_errors(&strip_ansi(text));
        assert!(errors.is_empty(), "{stream}: {errors:#?}\n{text}");
    }
    rendered
}

const COLOR: Style = Style {
    color: true,
    ascii: false,
};
const PLAIN: Style = Style {
    color: false,
    ascii: false,
};
const ASCII: Style = Style {
    color: false,
    ascii: true,
};

#[test]
fn normal_view_in_colour() {
    let rendered = checked(&fixture(), Mode::Normal, COLOR);
    // The escape character is shown, not written: a snapshot stays readable text.
    insta::assert_snapshot!(streams(&rendered).replace('\u{1b}', "\\e"));
}

#[test]
fn normal_view_without_colour() {
    insta::assert_snapshot!(streams(&checked(&fixture(), Mode::Normal, PLAIN)));
}

#[test]
fn quiet_view() {
    insta::assert_snapshot!(streams(&checked(&fixture(), Mode::Quiet, PLAIN)));
}

#[test]
fn view_without_colour_in_ascii() {
    let rendered = checked(&fixture(), Mode::Normal, ASCII);
    assert!(
        rendered.stdout.is_ascii() && rendered.stderr.is_ascii(),
        "{}",
        streams(&rendered)
    );
    insta::assert_snapshot!(streams(&rendered));
}

#[test]
fn json_document() {
    insta::assert_snapshot!(to_json(&fixture()).unwrap());
}

#[test]
fn normal_view_with_uncovered_files() {
    insta::assert_snapshot!(streams(&checked(
        &fixture_with_uncovered(),
        Mode::Normal,
        PLAIN
    )));
}

#[test]
fn quiet_view_with_uncovered_files() {
    insta::assert_snapshot!(streams(&checked(
        &fixture_with_uncovered(),
        Mode::Quiet,
        PLAIN
    )));
}

#[test]
fn view_without_colour_in_ascii_with_uncovered_files() {
    let rendered = checked(&fixture_with_uncovered(), Mode::Normal, ASCII);
    assert!(
        rendered.stdout.is_ascii() && rendered.stderr.is_ascii(),
        "{}",
        streams(&rendered)
    );
    insta::assert_snapshot!(streams(&rendered));
}

#[test]
fn json_document_with_uncovered_files() {
    insta::assert_snapshot!(to_json(&fixture_with_uncovered()).unwrap());
}

#[test]
fn every_view_shows_one_line_per_type_of_uncovered_file() {
    // Three files of two types: one line each for dockerfile and markdown, with their counts, in
    // every terminal view, the summary of the normal view left as it was.
    let report = fixture_with_uncovered();
    for (mode, style) in [
        (Mode::Normal, PLAIN),
        (Mode::Normal, ASCII),
        (Mode::Quiet, PLAIN),
    ] {
        let with = checked(&report, mode, style);
        let without = checked(&fixture(), mode, style);
        let added: Vec<&str> = with
            .stdout
            .lines()
            .filter(|line| !without.stdout.lines().any(|old| old == *line))
            .collect();
        assert_eq!(added.len(), 2, "{mode:?}: {added:#?}");
        assert!(
            added[0].contains("dockerfile") && added[0].contains("1 file"),
            "{added:#?}"
        );
        assert!(
            added[1].contains("markdown") && added[1].contains("2 files"),
            "{added:#?}"
        );
        // The lines come last: what a result without them shows is untouched.
        assert!(with.stdout.starts_with(&without.stdout), "{}", with.stdout);
        assert_eq!(with.stderr, without.stderr);
    }
}

#[test]
fn a_clean_result_with_uncovered_files_still_says_so_quiet_included() {
    let clean = Report::new("0.0.0", Vec::new())
        .files_checked(12)
        .duration_ms(1_250)
        .uncovered("Dockerfile", "dockerfile");
    let normal = checked(&clean, Mode::Normal, PLAIN);
    let lines: Vec<&str> = normal.stdout.lines().collect();
    assert_eq!(lines.len(), 2, "{}", normal.stdout);
    assert!(lines[0].contains("no findings"), "{}", normal.stdout);
    assert!(lines[1].contains("dockerfile"), "{}", normal.stdout);
    assert!(normal.stderr.is_empty(), "{}", normal.stderr);
    let quiet = checked(&clean, Mode::Quiet, PLAIN);
    assert_eq!(quiet.stdout.lines().count(), 1, "{}", quiet.stdout);
    assert!(quiet.stdout.contains("dockerfile"), "{}", quiet.stdout);
    assert!(quiet.stderr.is_empty());
}

#[test]
fn uncovered_files_change_neither_ok_nor_the_exit_code() {
    let at = Location::file("a.ts").region(Region::line(n(1)).column(n(3)));
    let warning = Diagnostic::new("oxlint", "no-console", Severity::Warning, "console");
    let error = Diagnostic::new("oxlint", "eqeqeq", Severity::Error, "loose");
    for diagnostics in [Vec::new(), vec![warning.at(at.clone())], vec![error.at(at)]] {
        let without = Report::new("0.0.0", diagnostics);
        let with = without
            .clone()
            .uncovered("Dockerfile", "dockerfile")
            .uncovered("README.md", "markdown");
        assert_eq!(
            (with.ok(), with.exit_code()),
            (without.ok(), without.exit_code())
        );
        let json = |report: &Report| -> serde_json::Value {
            serde_json::from_str(&to_json(report).unwrap()).unwrap()
        };
        let (with, without) = (json(&with), json(&without));
        assert_eq!(
            (&with["ok"], &with["exit"]),
            (&without["ok"], &without["exit"])
        );
        assert_eq!(with["uncovered"].as_array().unwrap().len(), 2);
    }
}

#[test]
fn the_json_document_lists_each_uncovered_file_with_its_type() {
    let json: serde_json::Value =
        serde_json::from_str(&to_json(&fixture_with_uncovered()).unwrap()).unwrap();
    // Sorted by path, whatever order the command gave them in.
    assert_eq!(
        json["uncovered"],
        serde_json::json!([
            { "path": "Dockerfile", "file_type": "dockerfile" },
            { "path": "README.md", "file_type": "markdown" },
            { "path": "docs/guide.md", "file_type": "markdown" },
        ])
    );
    // A result without uncovered files writes the key, empty: every document has the same keys.
    let json: serde_json::Value = serde_json::from_str(&to_json(&fixture()).unwrap()).unwrap();
    assert_eq!(json["uncovered"], serde_json::json!([]));
}

#[test]
fn a_file_type_reaches_the_terminal_without_controls() {
    let report = Report::new("0.0.0", Vec::new())
        .uncovered("a", "evil\u{1b}[2J\u{7}")
        .uncovered("b", "\u{202e}gpj");
    for ascii in [false, true] {
        for mode in [Mode::Normal, Mode::Quiet] {
            let rendered = checked(
                &report,
                mode,
                Style {
                    color: false,
                    ascii,
                },
            );
            let raw: Vec<char> = rendered
                .stdout
                .chars()
                .filter(|c| (c.is_control() && *c != '\n') || BIDI.contains(c))
                .collect();
            assert!(raw.is_empty(), "{raw:?} in\n{}", rendered.stdout);
            assert!(
                rendered.stdout.contains("<U+202E>gpj"),
                "{}",
                rendered.stdout
            );
        }
    }
}

#[test]
fn a_clean_result_is_one_line_and_quiet_is_silent() {
    let clean = Report::new("0.0.0", Vec::new())
        .files_checked(12)
        .duration_ms(1_250);
    let normal = checked(&clean, Mode::Normal, PLAIN);
    assert_eq!(normal.stdout.lines().count(), 1, "{}", normal.stdout);
    assert!(normal.stderr.is_empty(), "{}", normal.stderr);
    let quiet = checked(&clean, Mode::Quiet, PLAIN);
    assert!(quiet.stdout.is_empty() && quiet.stderr.is_empty());
}

#[test]
fn colour_adds_escapes_and_nothing_else() {
    for report in [fixture(), fixture_with_uncovered()] {
        for mode in [Mode::Normal, Mode::Quiet] {
            let coloured = render(&report, mode, COLOR);
            let plain = render(&report, mode, PLAIN);
            assert_eq!(strip_ansi(&coloured.stdout), plain.stdout);
            assert_eq!(strip_ansi(&coloured.stderr), plain.stderr);
        }
        assert!(
            render(&report, Mode::Normal, COLOR)
                .stdout
                .contains('\u{1b}')
        );
    }
}

fn env(no_color: Option<&'static str>, is_terminal: bool) -> ColorEnv<'static> {
    ColorEnv {
        choice: ColorChoice::Auto,
        no_color,
        clicolor_force: None,
        force_color: None,
        term: Some("xterm-256color"),
        is_terminal,
    }
}

#[test]
fn with_colour_off_the_output_holds_no_escape_sequence() {
    let report = fixture();
    let off = [
        ("NO_COLOR set, on a terminal", env(Some("1"), true)),
        ("output not a terminal", env(None, false)),
        (
            "TERM=dumb",
            ColorEnv {
                term: Some("dumb"),
                ..env(None, true)
            },
        ),
        (
            "--color=never over FORCE_COLOR",
            ColorEnv {
                choice: ColorChoice::Never,
                force_color: Some("1"),
                ..env(None, true)
            },
        ),
    ];
    for (case, env) in off {
        assert!(!color_enabled(&env), "{case}: colour should be off");
        for ascii in [false, true] {
            for mode in [Mode::Normal, Mode::Quiet] {
                let style = Style {
                    color: color_enabled(&env),
                    ascii,
                };
                let rendered = render(&report, mode, style);
                assert!(
                    !rendered.stdout.contains('\u{1b}') && !rendered.stderr.contains('\u{1b}'),
                    "{case}: {}",
                    streams(&rendered)
                );
            }
        }
    }
}

#[test]
fn colour_follows_the_style_guide_order() {
    // A terminal with nothing set has colour; an empty NO_COLOR does not count.
    assert!(color_enabled(&env(None, true)));
    assert!(color_enabled(&env(Some(""), true)));
    // FORCE_COLOR and CLICOLOR_FORCE force it off a terminal, except FORCE_COLOR=0.
    let forced = |force_color, clicolor_force| ColorEnv {
        force_color,
        clicolor_force,
        ..env(None, false)
    };
    assert!(color_enabled(&forced(Some("1"), None)));
    assert!(color_enabled(&forced(None, Some("1"))));
    assert!(!color_enabled(&forced(Some("0"), None)));
    // NO_COLOR wins over forcing, and an explicit choice wins over everything.
    assert!(!color_enabled(&ColorEnv {
        no_color: Some("1"),
        ..forced(Some("1"), None)
    }));
    assert!(color_enabled(&ColorEnv {
        choice: ColorChoice::Always,
        ..env(Some("1"), false)
    }));
}

/// Text that a provider or a scanned file could hold: escape sequences, a bell, a carriage return
/// and line breaks, in every field the views print.
fn hostile() -> Report {
    let region = Region::line(n(1)).columns(n(5), n(6));
    let path = "src/a\u{1b}[1m.ts";
    Report::new(
        "0.0.0",
        vec![
            Diagnostic::new(
                "evil\u{1b}[31m\u{7}",
                "rule\u{1b}]0;title\u{7}",
                Severity::Error,
                "first\nsecond\r\u{1b}[2J",
            )
            .at(Location::file(path).region(region))
            .with_fix(
                Fix::new(Safety::Unsafe, Edit::new(path, region, "b\u{1b}[0m"))
                    .described("fix\u{7}it\r\nnow"),
            ),
            Diagnostic::new("p", "r", Severity::Warning, "one\ntwo\u{85}three"),
        ],
    )
    .source(path, "let a = 1;\u{1b}]0;title\u{7}\r\nnext\u{0}line\n")
    .next(Next::new("codebase lint\u{1b}[2J"))
}

fn n(value: u32) -> NonZeroU32 {
    NonZeroU32::new(value).unwrap()
}

#[test]
fn text_from_providers_and_files_reaches_the_terminal_without_controls() {
    let report = hostile();
    for ascii in [false, true] {
        for mode in [Mode::Normal, Mode::Quiet] {
            let rendered = checked(
                &report,
                mode,
                Style {
                    color: false,
                    ascii,
                },
            );
            for text in [&rendered.stdout, &rendered.stderr] {
                let controls: Vec<char> = text
                    .chars()
                    .filter(|c| c.is_control() && *c != '\n')
                    .collect();
                assert!(controls.is_empty(), "{controls:?} in\n{text}");
            }
            if mode == Mode::Quiet {
                assert_eq!(rendered.stdout.lines().count(), 2, "{}", rendered.stdout);
            }
        }
    }
    // The JSON keeps the text as it came: serde escapes it.
    let json: serde_json::Value = serde_json::from_str(&to_json(&report).unwrap()).unwrap();
    assert_eq!(
        json["diagnostics"][0]["message"],
        "first\nsecond\r\u{1b}[2J"
    );
}

/// The bidi controls that can make a line read in an order other than its bytes ("trojan source").
const BIDI: [char; 7] = [
    '\u{202e}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}', '\u{200e}', '\u{200f}',
];

/// The bidi controls, between two letters so that each one is surrounded by text.
fn bidi(field: &str) -> String {
    let mut text = field.to_owned();
    for c in BIDI {
        text.push(c);
        text.push('x');
    }
    text
}

/// Bidi controls in every field the views print.
fn reordering() -> Report {
    let region = Region::line(n(1)).columns(n(5), n(6));
    let path = bidi("src/a.ts");
    Report::new(
        "0.0.0",
        vec![
            Diagnostic::new(
                bidi("provider"),
                bidi("rule"),
                Severity::Error,
                bidi("message"),
            )
            .at(Location::file(path.as_str()).region(region))
            .with_fix(
                Fix::new(Safety::Unsafe, Edit::new(path.as_str(), region, bidi("b")))
                    .described(bidi("fix")),
            ),
        ],
    )
    .source(path.as_str(), format!("let a = 1;{}\n", bidi("")))
    .next(Next::new(bidi("codebase lint")).note(bidi("note")))
}

#[test]
fn bidi_controls_are_shown_as_codes_never_raw() {
    let report = reordering();
    for ascii in [false, true] {
        for mode in [Mode::Normal, Mode::Quiet] {
            let rendered = checked(
                &report,
                mode,
                Style {
                    color: false,
                    ascii,
                },
            );
            let text = format!("{}{}", rendered.stdout, rendered.stderr);
            let raw: Vec<char> = text.chars().filter(|c| BIDI.contains(c)).collect();
            assert!(raw.is_empty(), "{raw:?} in\n{text}");
            for c in BIDI {
                let code = format!("<U+{:04X}>", u32::from(c));
                assert!(text.contains(&code), "{code} missing in\n{text}");
            }
        }
    }
    // Every field holds every control: provider, rule, message, path, fix, file, next command and
    // note all show the seven codes in the normal view.
    let normal = render(&report, Mode::Normal, PLAIN);
    let all = format!("{}{}", normal.stdout, normal.stderr);
    for field in [
        "provider",
        "rule",
        "message",
        "src/a.ts",
        "fix",
        "codebase lint",
        "note",
    ] {
        let shown =
            format!("{field}<U+202E>x<U+2066>x<U+2067>x<U+2068>x<U+2069>x<U+200E>x<U+200F>x");
        assert!(all.contains(&shown), "{shown} missing in\n{all}");
    }
    // The JSON keeps the text as it came.
    let json: serde_json::Value = serde_json::from_str(&to_json(&report).unwrap()).unwrap();
    let diagnostic = &json["diagnostics"][0];
    assert_eq!(diagnostic["message"], bidi("message"));
    assert_eq!(diagnostic["provider"], bidi("provider"));
    assert_eq!(diagnostic["rule"], bidi("rule"));
}

#[test]
fn carets_land_under_the_cause_after_a_bidi_code() {
    // Before `==`: `\u{202e}` then 6 characters; shown as an 8-cell code, the cause starts at 14.
    let region = Region::line(n(1)).columns(n(8), n(10));
    let report = Report::new(
        "0.0.0",
        vec![
            Diagnostic::new("p", "eq", Severity::Error, "loose")
                .at(Location::file("b.ts").region(region)),
        ],
    )
    .source("b.ts", "\u{202e}if (a == b) {}\n");
    assert_eq!(caret_lines(&report), [format!("  │ {}^^", " ".repeat(14))]);
}

/// The caret line under the cause of each finding, in path order.
fn caret_lines(report: &Report) -> Vec<String> {
    render(report, Mode::Normal, PLAIN)
        .stdout
        .lines()
        .filter(|line| line.ends_with('^'))
        .map(str::to_owned)
        .collect()
}

#[test]
fn carets_land_under_the_cause_after_wide_and_combining_characters() {
    // Before `==`: 19 characters, 21 cells (three CJK characters of two cells, a combining acute
    // accent of none). After a tab: 7 characters, 10 cells.
    let wide = Region::line(n(1)).columns(n(20), n(22));
    let tab = Region::line(n(1)).columns(n(8), n(10));
    let report = Report::new(
        "0.0.0",
        vec![
            Diagnostic::new("p", "eq", Severity::Error, "loose")
                .at(Location::file("w.ts").region(wide)),
            Diagnostic::new("p", "eq", Severity::Error, "loose")
                .at(Location::file("t.ts").region(tab)),
        ],
    )
    .source("w.ts", "x = \"日本語e\u{301}\"; if (a == b) {}\n")
    .source("t.ts", "\tif (a == b) {}\n");
    assert_eq!(
        caret_lines(&report),
        [
            format!("  │ {}^^", " ".repeat(10)),
            format!("  │ {}^^", " ".repeat(21)),
        ]
    );
}

#[test]
fn ids_differ_across_providers() {
    let at = Location::file("a.ts").region(Region::line(n(1)).column(n(3)));
    let report = Report::new(
        "0.0.0",
        vec![
            Diagnostic::new("oxlint", "eqeqeq", Severity::Error, "loose").at(at.clone()),
            Diagnostic::new("biome", "eqeqeq", Severity::Error, "loose").at(at),
        ],
    );
    let json: serde_json::Value = serde_json::from_str(&to_json(&report).unwrap()).unwrap();
    let mut ids: Vec<&str> = json["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|diagnostic| diagnostic["id"].as_str().unwrap())
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, ["biome:eqeqeq:a.ts:1:3", "oxlint:eqeqeq:a.ts:1:3"]);
}

#[test]
fn the_quiet_view_shows_warnings_as_warnings() {
    // CB-35: warnings alone pass, and every view says warning, never error, for them.
    let at = Location::file("a.ts").region(Region::line(n(1)).column(n(3)));
    let report = Report::new(
        "0.0.0",
        vec![
            Diagnostic::new("oxlint", "no-console", Severity::Warning, "console").at(at.clone()),
            Diagnostic::new("biome", "noVar", Severity::Warning, "var").at(at),
        ],
    );
    assert!(report.ok());
    assert_eq!(report.exit_code(), 0);
    let plain = render(&report, Mode::Quiet, PLAIN).stdout;
    assert_eq!(plain.lines().count(), 2, "{plain}");
    assert!(
        plain
            .lines()
            .all(|line| line.contains(": warning[") && !line.contains("error")),
        "{plain}"
    );
    // In colour, a warning is yellow and nothing is red.
    let coloured = render(&report, Mode::Quiet, COLOR).stdout;
    assert!(coloured.contains("\u{1b}[33mwarning["), "{coloured:?}");
    assert!(!coloured.contains("\u{1b}[31m") && !coloured.contains("\u{1b}[1;31m"));
    let json: serde_json::Value = serde_json::from_str(&to_json(&report).unwrap()).unwrap();
    assert_eq!(
        (json["ok"].clone(), json["exit"].clone()),
        (true.into(), 0.into())
    );
}

#[test]
fn a_failed_provider_fails_the_result_whatever_the_others_found() {
    let at = Location::file("a.ts").region(Region::line(n(1)).column(n(3)));
    let warning = Diagnostic::new("oxlint", "no-console", Severity::Warning, "console");
    let error = Diagnostic::new("oxlint", "eqeqeq", Severity::Error, "loose");
    for diagnostics in [Vec::new(), vec![warning.at(at.clone())], vec![error.at(at)]] {
        let report = Report::new("0.0.0", diagnostics).failed(failed("ts-files"));
        assert!(!report.ok());
        assert_eq!(report.exit_code(), 2);
        let json: serde_json::Value = serde_json::from_str(&to_json(&report).unwrap()).unwrap();
        assert_eq!((&json["ok"], &json["exit"]), (&false.into(), &2.into()));
    }
}

fn failed(adapter: &str) -> FailedProvider {
    FailedProvider {
        adapter: adapter.to_owned(),
        command: "tool --check".to_owned(),
        reason: reason::TIMEOUT,
        message: "did not end within the timeout of 1 s".to_owned(),
    }
}

#[test]
fn the_json_document_lists_failed_providers_by_adapter_and_is_empty_without_any() {
    let json: serde_json::Value =
        serde_json::from_str(&to_json(&fixture_with_failed()).unwrap()).unwrap();
    let adapters: Vec<&str> = json["failed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["adapter"].as_str().unwrap())
        .collect();
    assert_eq!(adapters, ["json-lint", "ts-files"]);
    let first = &json["failed"][0];
    assert_eq!(first["reason"], "not_found");
    assert_eq!(first["command"], "jsonlint .");
    assert!(
        first["message"]
            .as_str()
            .unwrap()
            .contains("cannot be found")
    );
    let json: serde_json::Value = serde_json::from_str(&to_json(&fixture()).unwrap()).unwrap();
    assert_eq!(json["failed"], serde_json::json!([]));
}

#[test]
fn the_terminal_view_ends_with_a_line_per_failed_provider_and_never_calls_the_run_clean() {
    let clean = Report::new("0.0.0", Vec::new())
        .files_checked(3)
        .failed(failed("ts-files"))
        .failed(failed("a-lint"));
    for mode in [Mode::Normal, Mode::Quiet] {
        let rendered = checked(&clean, mode, PLAIN);
        let lines: Vec<&str> = rendered.stdout.lines().collect();
        let tail = &lines[lines.len() - 2..];
        assert!(
            tail[0].contains("a-lint gave no result (timeout)"),
            "{rendered:?}"
        );
        assert!(
            tail[1].contains("ts-files gave no result (timeout)"),
            "{rendered:?}"
        );
        assert!(!rendered.stdout.contains("no findings ·"), "{rendered:?}");
        assert!(!rendered.stdout.contains('✓'), "{rendered:?}");
    }
    // With findings, they come first.
    let normal = checked(&fixture_with_failed(), Mode::Normal, PLAIN);
    let findings = normal.stdout.find("eqeqeq").unwrap();
    let failure = normal.stdout.find("json-lint gave no result").unwrap();
    assert!(findings < failure, "{}", normal.stdout);
}

#[test]
fn a_failure_message_reaches_the_terminal_without_controls() {
    let mut dirty = failed("evil\u{1b}[2J");
    dirty.message = "\u{202e}gpj\u{7}".to_owned();
    let report = Report::new("0.0.0", Vec::new()).failed(dirty);
    let rendered = checked(&report, Mode::Normal, PLAIN);
    let raw: Vec<char> = rendered
        .stdout
        .chars()
        .filter(|c| (c.is_control() && *c != '\n') || BIDI.contains(c))
        .collect();
    assert!(raw.is_empty(), "{raw:?} in\n{}", rendered.stdout);
}

#[test]
fn the_json_document_lists_each_skipped_file_with_its_reason_sorted_by_path() {
    let json: serde_json::Value =
        serde_json::from_str(&to_json(&fixture_with_skipped()).unwrap()).unwrap();
    assert_eq!(
        json["skipped"],
        serde_json::json!([
            { "path": "a/\u{FFFD}.txt", "reason": "not_utf8" },
            { "path": "docs/linked.md", "reason": "link" },
            { "path": "vendor/link.rs", "reason": "link" },
        ])
    );
    // Nothing left out: the key is written, empty, and means that discovery left nothing out.
    let json: serde_json::Value = serde_json::from_str(&to_json(&fixture()).unwrap()).unwrap();
    assert_eq!(json["skipped"], serde_json::json!([]));
}

#[test]
fn skipped_files_change_neither_ok_nor_the_exit_code() {
    let at = Location::file("a.ts").region(Region::line(n(1)).column(n(3)));
    let warning = Diagnostic::new("oxlint", "no-console", Severity::Warning, "console");
    let error = Diagnostic::new("oxlint", "eqeqeq", Severity::Error, "loose");
    for diagnostics in [Vec::new(), vec![warning.at(at.clone())], vec![error.at(at)]] {
        let without = Report::new("0.0.0", diagnostics);
        let with = without
            .clone()
            .skipped("a", skip::LINK)
            .skipped("b", skip::INVALID_PART);
        assert_eq!(
            (with.ok(), with.exit_code()),
            (without.ok(), without.exit_code())
        );
    }
}

#[test]
fn every_view_groups_the_skipped_files_by_reason_after_the_uncovered_ones() {
    let report = fixture_with_skipped().uncovered("Dockerfile", "dockerfile");
    for (mode, style) in [
        (Mode::Normal, PLAIN),
        (Mode::Normal, ASCII),
        (Mode::Quiet, PLAIN),
    ] {
        let with = checked(&report, mode, style);
        let lines: Vec<&str> = with.stdout.lines().collect();
        let at = |needle: &str| lines.iter().position(|line| line.contains(needle));
        // The reasons come by name: `link` before `not_utf8`.
        let (uncovered, link, not_utf8) = (
            at("no provider for dockerfile: 1 file").unwrap(),
            at("skipped, link: 2 files").unwrap(),
            at("skipped, not_utf8: 1 file").unwrap(),
        );
        assert!(uncovered < link && link < not_utf8, "{lines:#?}");
        let without = checked(
            &fixture().uncovered("Dockerfile", "dockerfile"),
            mode,
            style,
        );
        assert_eq!(with.stderr, without.stderr);
    }
}

#[test]
fn a_clean_result_with_skipped_files_still_says_so() {
    let clean = Report::new("0.0.0", Vec::new())
        .files_checked(12)
        .skipped("x", skip::LINK);
    let quiet = checked(&clean, Mode::Quiet, PLAIN);
    assert_eq!(quiet.stdout, "skipped, link: 1 file\n");
    let normal = checked(&clean, Mode::Normal, PLAIN);
    assert!(
        normal.stdout.contains("skipped, link: 1 file"),
        "{normal:?}"
    );
}

#[test]
fn the_json_document_says_how_many_batches_a_provider_ran_and_is_empty_when_none_was_split() {
    let report = Report::new("0.0.0", Vec::new())
        .batched("ts-files", 3)
        .batched("a-lint", 2);
    let json: serde_json::Value = serde_json::from_str(&to_json(&report).unwrap()).unwrap();
    let entries: Vec<(&str, u64)> = json["batched"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry["adapter"].as_str().unwrap(),
                entry["batches"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(entries, [("a-lint", 2), ("ts-files", 3)]);
    let json: serde_json::Value = serde_json::from_str(&to_json(&fixture()).unwrap()).unwrap();
    assert_eq!(json["batched"], serde_json::json!([]));
}

#[test]
fn a_split_run_is_not_a_failure_and_the_terminal_view_says_how_many_batches_it_took() {
    let report = Report::new("0.0.0", Vec::new())
        .files_checked(9)
        .batched("ts-files", 3);
    assert!(report.ok());
    assert_eq!(report.exit_code(), 0);
    for mode in [Mode::Normal, Mode::Quiet] {
        let rendered = checked(&report, mode, PLAIN);
        assert!(
            rendered
                .stdout
                .contains("ts-files ran in 3 batches: its file list passed the command-line limit"),
            "{mode:?}: {}",
            rendered.stdout
        );
    }
    let unsplit = checked(&fixture(), Mode::Normal, PLAIN);
    assert!(!unsplit.stdout.contains("batches"), "{}", unsplit.stdout);
}

#[test]
fn json_document_with_central_rules() {
    insta::assert_snapshot!(to_json(&fixture_with_central_rules()).unwrap());
}

#[test]
fn normal_view_with_central_rules() {
    let rendered = checked(&fixture_with_central_rules(), Mode::Normal, PLAIN);
    insta::assert_snapshot!(streams(&rendered));
}

#[test]
fn view_without_colour_in_ascii_with_central_rules() {
    let rendered = checked(&fixture_with_central_rules(), Mode::Normal, ASCII);
    assert!(
        rendered
            .stdout
            .contains("noUnusedVariables -> no-unused-vars")
    );
    assert!(rendered.stdout.is_ascii(), "{}", rendered.stdout);
}

#[test]
fn the_central_rule_is_the_map_s_and_a_finding_built_by_a_provider_has_none() {
    let report = fixture();
    assert!(report.diagnostics.iter().all(|d| d.central().is_none()));
    let mapped = fixture_with_central_rules();
    let central: Vec<(&str, Option<&str>)> = mapped
        .diagnostics
        .iter()
        .map(|d| (d.rule.as_str(), d.central()))
        .collect();
    assert!(central.contains(&("noUnusedVariables", Some("no-unused-vars"))));
    assert!(central.contains(&("eqeqeq", None)));
}

#[test]
fn a_report_whose_count_is_not_known_does_not_say_how_many_files_were_checked() {
    let report = fixture().files_checked(0).files_checked_unknown();
    let rendered = checked(&report, Mode::Normal, PLAIN);
    let text = streams(&rendered);
    assert!(!text.contains("files checked"), "{text}");
    assert!(!text.contains("file checked"), "{text}");
    assert!(text.contains("410ms"), "{text}");
}
