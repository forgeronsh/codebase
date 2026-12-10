//! The command line: `codebase config` shows which adapter serves which intention;
//! `codebase lint` runs the lint provider; `codebase [name]` greets.

mod lint;
mod repository;
mod runner;

use std::process::ExitCode;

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
        .and_then(|start| repository::load(&start).map_err(|error| error.to_string()));
    match loaded {
        Ok(loaded) => {
            println!("root: {}", loaded.root.display());
            for (intention, adapter) in loaded.codebase.config().intentions() {
                let provider = loaded
                    .codebase
                    .adapter_for(intention)
                    .map_or("", |adapter| adapter.provider());
                println!("{intention}: {adapter} ({provider})");
            }
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("codebase: {message}");
            ExitCode::FAILURE
        }
    }
}
