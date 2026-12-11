//! The domain of the project: the first module to replace with real code.

pub mod adapter;
pub mod config;
pub mod diagnostics;
pub mod filetype;
pub mod hook;
pub mod ignore;
pub mod output;
pub mod project;
pub mod routing;
mod toml_path;

/// Greets by name, or anyone when the name is blank.
#[must_use]
pub fn greet(name: &str) -> String {
    let name = name.trim();
    if name.is_empty() {
        "Hello!".to_owned()
    } else {
        format!("Hello, {name}!")
    }
}

#[cfg(test)]
mod tests {
    use super::greet;

    #[test]
    fn greets_by_name() {
        assert_eq!(greet("Ada"), "Hello, Ada!");
    }

    #[test]
    fn falls_back_when_the_name_is_blank() {
        assert_eq!(greet("  "), "Hello!");
    }
}
