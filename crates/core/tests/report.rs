//! A diagnostics result rendered for a person (normal, quiet, plain ASCII) and for an agent
//! (JSON). The snapshots are written by insta from the code (`cargo insta review`), never by hand;
//! every terminal view also passes the layout rules of the spike 08 style guide.

// The helpers are test code too: the lints that allow unwrap in tests see them through this.
#![cfg(test)]

mod fixture;
mod golden;
mod layout;

use codebase_core::diagnostics::json::to_json;
use codebase_core::diagnostics::report::Report;
use codebase_core::diagnostics::terminal::{
    ColorChoice, ColorEnv, Mode, Rendered, Style, color_enabled, render,
};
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
