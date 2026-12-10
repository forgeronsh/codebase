//! File types: the key by which routing chooses a provider.
//!
//! A file's type comes from its name alone, never from its content or from the project it is
//! in: one folder can hold several languages, and a provider such as Biome serves JSON as well
//! as TypeScript. Adapters and configurations name a type as a *language*, with the spelling of
//! [`FileType::as_str`].

use std::fmt;

use crate::project::Language;

/// What a file is, as far as its name says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FileType {
    /// `.rs`.
    Rust,
    /// `.ts` and `.tsx`.
    TypeScript,
    /// `.js`.
    JavaScript,
    /// `.json`.
    Json,
    /// `.toml`.
    Toml,
    /// `.yaml` and `.yml`.
    Yaml,
    /// `.md`.
    Markdown,
    /// A file named `Dockerfile`.
    Dockerfile,
}

impl FileType {
    /// Every type, in the order of the vocabulary.
    pub const ALL: [Self; 8] = [
        Self::Rust,
        Self::TypeScript,
        Self::JavaScript,
        Self::Json,
        Self::Toml,
        Self::Yaml,
        Self::Markdown,
        Self::Dockerfile,
    ];

    /// The name configurations and adapters use. The three languages of projects are spelled
    /// by [`Language`], once.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rust => Language::Rust.as_str(),
            Self::TypeScript => Language::TypeScript.as_str(),
            Self::JavaScript => Language::JavaScript.as_str(),
            Self::Json => "json",
            Self::Toml => "toml",
            Self::Yaml => "yaml",
            Self::Markdown => "markdown",
            Self::Dockerfile => "dockerfile",
        }
    }

    /// The type a vocabulary name stands for.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == name)
    }

    /// The type of the file at `path`, from its last name alone, or `None` when the name is
    /// not a known one. Case matters: `main.RS` has no type.
    #[must_use]
    pub fn of_path(path: &str) -> Option<Self> {
        let name = path.rsplit('/').next().unwrap_or(path);
        if name == "Dockerfile" {
            return Some(Self::Dockerfile);
        }
        // A name that is only an extension (`.json`) is a hidden file without one.
        let (stem, extension) = name.rsplit_once('.')?;
        if stem.is_empty() {
            return None;
        }
        match extension {
            "rs" => Some(Self::Rust),
            "ts" | "tsx" => Some(Self::TypeScript),
            "js" => Some(Self::JavaScript),
            "json" => Some(Self::Json),
            "toml" => Some(Self::Toml),
            "yaml" | "yml" => Some(Self::Yaml),
            "md" => Some(Self::Markdown),
            _ => None,
        }
    }
}

impl From<Language> for FileType {
    fn from(language: Language) -> Self {
        match language {
            Language::Rust => Self::Rust,
            Language::TypeScript => Self::TypeScript,
            Language::JavaScript => Self::JavaScript,
        }
    }
}

impl fmt::Display for FileType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests;
