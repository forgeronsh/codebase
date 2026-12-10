//! A diagnostics result rendered for a person (normal, quiet, plain ASCII) and for an agent
//! (JSON). The snapshots are written by insta from the code (`cargo insta review`), never by hand;
//! every terminal view also passes the layout rules of the spike 08 style guide.

// The helpers are test code too: the lints that allow unwrap in tests see them through this.
#![cfg(test)]

mod fixture;
mod golden;
mod layout;

use std::num::NonZeroU32;

use codebase_core::diagnostics::json::to_json;

use codebase_core::diagnostics::report::{Next, Report};
use codebase_core::diagnostics::terminal::{
    ColorChoice, ColorEnv, Mode, Rendered, Style, color_enabled, render,
};
use codebase_core::diagnostics::{Diagnostic, Edit, Fix, Location, Region, Safety, Severity};
use fixture::fixture;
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
    let report = fixture();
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
