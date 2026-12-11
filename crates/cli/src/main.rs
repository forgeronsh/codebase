//! The command line: `codebase config` shows which adapter serves which intention, with the
//! defaults per language and the exceptions per folder, and the projects of the repository with
//! their facets;
//! `codebase lint` runs the lint provider; `codebase format --check` runs the format provider
//! and reports the files it would change, and `codebase format --fix` formats them and checks
//! again, both on the files changed since a base with `--changed`; `codebase secrets --staged`
//! scans the staged files for secrets (`--range` a range of commits, `--history` all of them);
//! `codebase commit-msg FILE` gives commitlint's verdict on a commit message (`--range` every
//! commit of a range); `codebase githooks` installs and removes Codebase's git hooks;
//! `codebase [name]` greets.

mod commit_msg;
mod githooks;
mod secrets;

use std::io::{IsTerminal, Write};
use std::process::ExitCode;

use codebase_core::diagnostics::json::to_json;
use codebase_core::diagnostics::sarif::report_to_sarif;
use codebase_core::diagnostics::terminal::{self, ColorChoice, ColorEnv, Mode, Style};
use codebase_core::project::Project;
use codebase_runtime::diagnose::{DiagnoseError, Diagnosed};
use codebase_runtime::repository;

/// The exit code when Codebase could not give a result.
const NO_RESULT: u8 = 2;

/// The version of codebase that a result names.
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let name = args.first().cloned().unwrap_or_default();
    if name == "config" {
        return show_config();
    }
    if name == "githooks" {
        return githooks::run(args.get(1..).unwrap_or_default());
    }
    if name == "lint" {
        let result = codebase_lint::run(args.get(1..).unwrap_or_default(), VERSION);
        return finish(codebase_lint::LINT.intention, result);
    }
    if name == "format" {
        let result = codebase_format::run(args.get(1..).unwrap_or_default(), VERSION);
        return finish(codebase_format::INTENTION, result);
    }
    if name == "commit-msg" {
        return commit_msg::run(args.get(1..).unwrap_or_default());
    }
    if name == "secrets" {
        return secrets::run(args.get(1..).unwrap_or_default());
    }
    println!("{}", codebase_core::greet(&name));
    ExitCode::SUCCESS
}

/// Prints the result of an intention and gives its exit code, or says why there is none.
fn finish<E: ToString>(intention: &str, result: Result<Diagnosed, E>) -> ExitCode {
    match result.map_err(|error| error.to_string()).and_then(print) {
        Ok(code) => ExitCode::from(code),
        Err(message) => {
            eprintln!("codebase: {intention}: {message}");
            ExitCode::from(NO_RESULT)
        }
    }
}

/// Prints the result as SARIF, as JSON or for a person, and returns its exit code.
fn print(diagnosed: Diagnosed) -> Result<u8, String> {
    let Diagnosed {
        report,
        json,
        sarif,
    } = diagnosed;
    let code = report.exit_code();
    if sarif {
        let log = report_to_sarif(&report)
            .map_err(|error| format!("the result cannot be written as SARIF: {error}"))?;
        println!("{log}");
    } else if json {
        let document =
            to_json(&report).map_err(|error| DiagnoseError::Json(error.to_string()).to_string())?;
        println!("{document}");
    } else {
        let rendered = terminal::render(&report, Mode::Normal, style());
        let mut stdout = std::io::stdout().lock();
        // A closed stdout leaves the exit code as the result.
        if stdout.write_all(rendered.stdout.as_bytes()).is_err() {
            return Ok(code);
        }
        eprint!("{}", rendered.stderr);
    }
    Ok(code)
}

fn style() -> Style {
    let no_color = std::env::var("NO_COLOR").ok();
    let clicolor_force = std::env::var("CLICOLOR_FORCE").ok();
    let force_color = std::env::var("FORCE_COLOR").ok();
    let term = std::env::var("TERM").ok();
    let color = terminal::color_enabled(&ColorEnv {
        choice: ColorChoice::Auto,
        no_color: no_color.as_deref(),
        clicolor_force: clicolor_force.as_deref(),
        force_color: force_color.as_deref(),
        term: term.as_deref(),
        is_terminal: std::io::stdout().is_terminal(),
    });
    Style {
        color,
        ascii: false,
    }
}

fn show_config() -> ExitCode {
    let loaded = std::env::current_dir()
        .map_err(|error| format!("the current folder cannot be read: {error}"))
        .and_then(|start| discover(&start).map_err(|error| error.to_string()));
    match loaded {
        Ok((loaded, projects)) => {
            println!("root: {}", loaded.root.display());
            let codebase = &loaded.codebase;
            let config = codebase.config();
            // The provider an adapter drives, in parentheses after its name.
            let named = |adapter: &str| {
                let provider = codebase
                    .adapter(adapter)
                    .map_or("", |adapter| adapter.provider());
                format!("{adapter} ({provider})")
            };
            for intention in config.intention_names() {
                if let Some(adapter) = config.adapter_for(intention) {
                    println!("{intention}: {}", named(adapter));
                }
                for (language, adapter) in config.defaults(intention) {
                    println!("{intention} default {language}: {}", named(adapter));
                }
                for (folder, language, adapter) in config.exceptions(intention) {
                    println!(
                        "{intention} exception {folder} {language}: {}",
                        named(adapter)
                    );
                }
            }
            for project in &projects {
                println!("project {}: {}", project.folder(), facets(project));
            }
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("codebase: {message}");
            ExitCode::FAILURE
        }
    }
}

/// The repository's configuration, then its projects.
fn discover(
    start: &std::path::Path,
) -> Result<(repository::Loaded, Vec<Project>), repository::LoadError> {
    let loaded = repository::load(start)?;
    let files = repository::files(&loaded.root)?;
    let projects = repository::projects(&loaded.root, &files)?;
    Ok((loaded, projects))
}

/// The facets of a project on one line: `rust (Cargo.toml, name), typescript (package.json)`.
fn facets(project: &Project) -> String {
    project
        .facets()
        .iter()
        .map(|facet| {
            let file = facet
                .manifest()
                .rsplit_once('/')
                .map_or(facet.manifest(), |(_, file)| file);
            match facet.name() {
                Some(name) => format!("{} ({file}, {name})", facet.language()),
                None => format!("{} ({file})", facet.language()),
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}
