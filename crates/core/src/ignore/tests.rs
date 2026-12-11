use super::Ignore;

#[test]
fn an_empty_file_leaves_nothing_out() {
    let ignore = Ignore::parse("").unwrap();
    assert!(ignore.patterns("format").is_empty());
    assert!(ignore.patterns("lint").is_empty());
}

#[test]
fn an_intention_reads_all_then_its_own_section() {
    let ignore = Ignore::parse(
        "[all]\npaths = [\"vendor/\"]\n[format]\npaths = [\"!vendor/keep.rs\", \"fixtures/\"]\n[lint]\npaths = [\"gen/\"]\n",
    )
    .unwrap();
    assert_eq!(
        ignore.patterns("format"),
        ["vendor/", "!vendor/keep.rs", "fixtures/"]
    );
    assert_eq!(ignore.patterns("lint"), ["vendor/", "gen/"]);
    // An intention without a section has the paths of `all` only.
    assert_eq!(ignore.patterns("secrets"), ["vendor/"]);
}

#[test]
fn blank_patterns_and_comments_are_dropped() {
    let ignore = Ignore::parse("[all]\npaths = [\"# note\", \"\", \"  \", \"a/\"]\n").unwrap();
    assert_eq!(ignore.patterns("lint"), ["a/"]);
}

#[test]
fn an_unknown_section_is_refused_and_named_with_its_line() {
    let error = Ignore::parse("[all]\npaths = []\n\n[secrets]\npaths = []\n").unwrap_err();
    assert!(error.message().contains("secrets"), "{error}");
    assert_eq!(error.line(), Some(4), "{error}");
}

#[test]
fn an_unknown_field_is_refused() {
    let error = Ignore::parse("[format]\nfiles = [\"a\"]\n").unwrap_err();
    assert!(error.message().contains("files"), "{error}");
}

#[test]
fn paths_that_is_not_a_list_of_strings_is_refused_at_its_line() {
    let error = Ignore::parse("[format]\npaths = \"a\"\n").unwrap_err();
    assert_eq!(error.line(), Some(2), "{error}");
    let error = Ignore::parse("[format]\npaths = [1]\n").unwrap_err();
    assert_eq!(error.line(), Some(2), "{error}");
}

#[test]
fn text_that_is_not_toml_is_refused() {
    assert!(Ignore::parse("[format").is_err());
}
