//! One result that holds every case the views must show: errors and warnings, a safe and an
//! unsafe fix, a fix without description, a finding without position, one with a file and no region, a tab before the cause,
//! and excerpts whose line numbers take one, two and three digits; and the same result with files
//! that no provider covered, of two types.

use std::collections::BTreeMap;
use std::num::NonZeroU32;

use codebase_core::diagnostics::report::{FailedProvider, Next, Report, reason, skip};
use codebase_core::diagnostics::rule_map::{RuleMap, ToolRules};
use codebase_core::diagnostics::{Diagnostic, Edit, Fix, Location, Region, Safety, Severity};

fn n(value: u32) -> NonZeroU32 {
    NonZeroU32::new(value).unwrap()
}

/// A file of `count` lines, with `lines` put at their line numbers.
fn source(count: u32, lines: &[(u32, &str)]) -> String {
    (1..=count)
        .map(|number| {
            lines.iter().find(|(at, _)| *at == number).map_or_else(
                || format!("// line {number}"),
                |(_, text)| (*text).to_owned(),
            ) + "\n"
        })
        .collect()
}

const HANDLER: &str = "packages/api/src/handler.ts";
const USER: &str = "packages/api/src/user.ts";
const LOG: &str = "packages/api/src/log.ts";
const BUILD: &str = "tools/build.py";

pub fn fixture() -> Report {
    let loose_equality = Region::line(n(42)).columns(n(9), n(11));
    let unused = Region::line(n(9)).columns(n(8), n(12));
    let diagnostics = vec![
        // Given out of order: the views sort by path, then position.
        // A fix with no description, whose edit names a whole line: the nulls of the document.
        Diagnostic::new("ruff", "F401", Severity::Error, "`os` imported but unused")
            .at(Location::file(BUILD).region(Region::line(n(120)).columns(n(8), n(10))))
            .with_fix(Fix::new(
                Safety::Unsafe,
                Edit::new(BUILD, Region::line(n(120)), ""),
            )),
        Diagnostic::new(
            "oxlint",
            "eqeqeq",
            Severity::Error,
            "use `===` instead of `==`",
        )
        .at(Location::file(HANDLER).region(loose_equality))
        .with_fix(
            Fix::new(Safety::Safe, Edit::new(HANDLER, loose_equality, "==="))
                .described("replace `==` with `===`"),
        ),
        Diagnostic::new(
            "biome",
            "noUnusedVariables",
            Severity::Warning,
            "`name` is declared but never used",
        )
        .at(Location::file(USER).region(unused))
        .with_fix(
            Fix::new(Safety::Unsafe, Edit::new(USER, unused, "_name"))
                .described("prefix it with an underscore; a caller may read it by name"),
        ),
        Diagnostic::new(
            "oxlint",
            "no-console",
            Severity::Warning,
            "unexpected console statement",
        )
        .at(Location::file(LOG).region(Region::line(n(2)).column(n(3)))),
        Diagnostic::new(
            "ruff",
            "D100",
            Severity::Warning,
            "missing docstring in public module",
        )
        .at(Location::file(BUILD)),
        Diagnostic::new(
            "biome",
            "configuration",
            Severity::Error,
            "the rule `noVar` is unknown",
        ),
    ];
    Report::new("0.0.0", diagnostics)
        .files_checked(142)
        .duration_ms(410)
        .source(
            HANDLER,
            source(
                50,
                &[
                    (41, "\tconst id = req.params.id;"),
                    (42, "\tif (id == \"0\") {"),
                    (43, "\t\treturn notFound();"),
                ],
            ),
        )
        .source(USER, source(10, &[(9, "\tconst name = user.name;")]))
        .source(LOG, source(3, &[(2, "  console.log(id);")]))
        .source(BUILD, source(121, &[(120, "import os")]))
        .next(Next::new("codebase lint --fix"))
        .next(Next::new("codebase lint --fix --unsafe").note("review the diff first"))
}

/// The fixture, with three files that no provider covered, of two types, given out of order: the
/// views group them by type and sort them.
pub fn fixture_with_uncovered() -> Report {
    fixture()
        .uncovered("docs/guide.md", "markdown")
        .uncovered("Dockerfile", "dockerfile")
        .uncovered("README.md", "markdown")
}

/// The fixture, with three files that discovery left out, for two reasons, given out of order:
/// the views group them by reason and sort them.
pub fn fixture_with_skipped() -> Report {
    fixture()
        .skipped("vendor/link.rs", skip::LINK)
        .skipped("a/\u{FFFD}.txt", skip::NOT_UTF8)
        .skipped("docs/linked.md", skip::LINK)
}

/// The fixture with uncovered files and two providers that gave no result, given out of order:
/// the views sort them by adapter.
pub fn fixture_with_failed() -> Report {
    fixture_with_uncovered()
        .skipped("b:c.txt", skip::INVALID_PART)
        .skipped("a/link.md", skip::LINK)
        .failed(FailedProvider {
            adapter: "ts-files".to_owned(),
            command: "oxlint --format=json -- a.ts".to_owned(),
            reason: reason::EXIT_CODE,
            message: "exited with code 3: only 0 (nothing found) and 1 (findings) mean it ran \
                      to the end"
                .to_owned(),
        })
        .failed(FailedProvider {
            adapter: "json-lint".to_owned(),
            command: "jsonlint .".to_owned(),
            reason: reason::NOT_FOUND,
            message: "cannot be found: install `jsonlint` or put it on the PATH".to_owned(),
        })
}

/// A map for the fixture's tools, as it would be written for them: biome at the version of the
/// fixture, oxlint at another.
const TOOLS: &[ToolRules] = &[
    ToolRules {
        provider: "biome",
        versions: &["2.6.10"],
        rules: &[("noUnusedVariables", "no-unused-vars")],
    },
    ToolRules {
        provider: "oxlint",
        versions: &["1.97.0"],
        rules: &[("eqeqeq", "eqeqeq")],
    },
];

/// The fixture with the rule map applied: one finding has a central rule, a biome rule is
/// unknown to the map, oxlint ran at a version the map was not written for, and ruff is not in
/// the map at all.
pub fn fixture_with_central_rules() -> Report {
    let versions = BTreeMap::from([
        ("biome".to_owned(), Some("2.6.10".to_owned())),
        ("oxlint".to_owned(), Some("1.98.0".to_owned())),
    ]);
    fixture().central_rules(&RuleMap::new(TOOLS), &versions)
}
