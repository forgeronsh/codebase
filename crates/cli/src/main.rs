//! The command line: `codebase config` shows which adapter serves which intention, and the
//! projects of the repository with their facets;
//! `codebase lint` runs the lint provider; `codebase [name]` greets.

mod hooks;
mod lint;
mod repository;
mod runner;

use std::process::ExitCode;

use codebase_core::project::Project;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let name = args.first().cloned().unwrap_or_default();
    if name == "config" {
        return show_config();
    }
    if name == "lint" {
        return lint::run(args.get(1..).unwrap_or_default());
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
            for (intention, adapter) in loaded.codebase.config().intentions() {
                let provider = loaded
                    .codebase
                    .adapter_for(intention)
                    .map_or("", |adapter| adapter.provider());
                println!("{intention}: {adapter} ({provider})");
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
