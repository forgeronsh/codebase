use super::{at_least_2_40, new_path};

#[test]
fn a_new_path_is_read_as_git_writes_it() {
    assert_eq!(new_path("+++ b/f.txt").as_deref(), Some("f.txt"));
    // A name with a space ends with a tab.
    assert_eq!(new_path("+++ b/a b.txt\t").as_deref(), Some("a b.txt"));
    // A name with a quote, a backslash, a tab or a byte past ASCII is quoted, with C escapes.
    assert_eq!(
        new_path(r#"+++ "b/say \"hi\"\\x\tz.txt""#).as_deref(),
        Some("say \"hi\"\\x\tz.txt")
    );
    assert_eq!(
        new_path(r#"+++ "b/caf\303\251.txt""#).as_deref(),
        Some("café.txt")
    );
    assert_eq!(new_path(r#"+++ "b/a\nb""#).as_deref(), Some("a\nb"));
    // Not a new file, or not a file of this tree.
    assert_eq!(new_path("+++ /dev/null"), None);
    assert_eq!(new_path("--- a/f.txt"), None);
    assert_eq!(new_path(r#"+++ "b/unterminated"#), None);
}

#[test]
fn the_version_of_git_is_compared_by_its_numbers() {
    assert!(at_least_2_40("git version 2.40.0"));
    assert!(at_least_2_40("git version 2.43.0"));
    assert!(at_least_2_40("git version 2.47.1.windows.1"));
    assert!(at_least_2_40("git version 3.0.0"));
    assert!(!at_least_2_40("git version 2.39.5 (Apple Git-154)"));
    assert!(!at_least_2_40("git version 2.4.0"));
    assert!(!at_least_2_40("not git"));
}
