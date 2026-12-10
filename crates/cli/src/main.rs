//! The command line: `codebase config` shows which adapter serves which intention;
//! `codebase [name]` greets.

mod repository;

use std::process::ExitCode;

fn main() -> ExitCode {
    let name = std::env::args().nth(1).unwrap_or_default();
    if name == "config" {
        return show_config();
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
