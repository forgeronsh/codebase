//! The command line: `codebase [name]`.

fn main() {
    let name = std::env::args().nth(1).unwrap_or_default();
    println!("{}", codebase_core::greet(&name));
}
