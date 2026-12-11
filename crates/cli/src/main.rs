//! The command line: `codebase config` shows which adapter serves which intention, with the
//! defaults per language and the exceptions per folder, and the projects of the repository with
//! their facets;
//! `codebase lint` runs the lint provider; `codebase secrets --staged` scans the staged files for
//! secrets; `codebase commit-msg FILE` gives commitlint's verdict on a commit message;
//! `codebase githooks` installs and removes Codebase's git hooks; `codebase [name]` greets.

mod batches;
mod commit_msg;
mod githooks;
mod hooks;
mod lint;
mod repository;
mod runner;
mod secrets;

use std::process::ExitCode;

use codebase_core::project::Project;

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
        return lint::run(args.get(1..).unwrap_or_default());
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
