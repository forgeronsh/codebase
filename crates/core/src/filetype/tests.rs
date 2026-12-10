use super::FileType;

#[test]
fn a_file_type_comes_from_the_name() {
    for (path, expected) in [
        ("src/lib.rs", FileType::Rust),
        ("a/b/main.ts", FileType::TypeScript),
        ("a/b/App.tsx", FileType::TypeScript),
        ("types.d.ts", FileType::TypeScript),
        ("index.js", FileType::JavaScript),
        ("package.json", FileType::Json),
        ("Cargo.toml", FileType::Toml),
        ("ci.yaml", FileType::Yaml),
        ("ci.yml", FileType::Yaml),
        ("README.md", FileType::Markdown),
        ("Dockerfile", FileType::Dockerfile),
        ("services/api/Dockerfile", FileType::Dockerfile),
    ] {
        assert_eq!(FileType::of_path(path), Some(expected), "{path}");
    }
}

#[test]
fn other_names_have_no_known_type() {
    for path in [
        "LICENSE",
        "Makefile",
        "notes.txt",
        "script.sh",
        "Dockerfile.dev",
        "dockerfile",
        "main.RS",
        ".json",
        "dir/.toml",
        "trailing.",
        "archive.rs.bak",
        "a.rs/LICENSE",
        "",
    ] {
        assert_eq!(FileType::of_path(path), None, "{path:?}");
    }
}

#[test]
fn each_type_reads_back_from_its_name() {
    for file_type in FileType::ALL {
        assert_eq!(FileType::from_name(file_type.as_str()), Some(file_type));
        assert_eq!(file_type.to_string(), file_type.as_str());
    }
    assert_eq!(FileType::from_name("cobol"), None);
    assert_eq!(FileType::from_name("Rust"), None);
}

#[test]
fn the_types_of_projects_are_spelled_as_their_languages() {
    use crate::project::Language;
    for (language, file_type) in [
        (Language::Rust, FileType::Rust),
        (Language::TypeScript, FileType::TypeScript),
        (Language::JavaScript, FileType::JavaScript),
    ] {
        assert_eq!(FileType::from(language), file_type);
        assert_eq!(file_type.as_str(), language.as_str());
    }
}
