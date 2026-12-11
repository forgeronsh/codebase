use std::path::{Path, PathBuf};

/// The folder git reads hooks from.
///
/// `configured` is `core.hooksPath` as git expands it (a leading `~` already replaced). When it
/// is set and not empty, it wins: an absolute path as it is, a relative one from the top of the
/// working tree, where git runs hooks. Otherwise hooks are in the `hooks` folder of the
/// repository's common git folder, so that every linked worktree of a repository reads the
/// folder of the main one.
#[must_use]
pub fn hooks_dir(work_tree: &Path, git_common_dir: &Path, configured: Option<&Path>) -> PathBuf {
    match configured {
        Some(path) if path.as_os_str().is_empty() => git_common_dir.join("hooks"),
        Some(path) if path.is_absolute() => path.to_path_buf(),
        Some(path) => work_tree.join(path),
        None => git_common_dir.join("hooks"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_configured_path_hooks_are_in_the_common_git_folder() {
        assert_eq!(
            hooks_dir(Path::new("/work"), Path::new("/work/.git"), None),
            Path::new("/work/.git/hooks")
        );
    }

    #[test]
    fn a_linked_worktree_reads_the_hooks_of_the_common_folder() {
        assert_eq!(
            hooks_dir(
                Path::new("/elsewhere/feature"),
                Path::new("/work/.git"),
                None
            ),
            Path::new("/work/.git/hooks")
        );
    }

    #[test]
    fn an_absolute_configured_path_is_used_as_it_is() {
        assert_eq!(
            hooks_dir(
                Path::new("/work"),
                Path::new("/work/.git"),
                Some(Path::new("/shared/hooks"))
            ),
            Path::new("/shared/hooks")
        );
    }

    #[test]
    fn a_relative_configured_path_starts_at_the_top_of_the_working_tree() {
        assert_eq!(
            hooks_dir(
                Path::new("/elsewhere/feature"),
                Path::new("/work/.git"),
                Some(Path::new(".husky/_"))
            ),
            Path::new("/elsewhere/feature/.husky/_")
        );
    }

    #[test]
    fn an_empty_configured_path_is_no_configuration() {
        assert_eq!(
            hooks_dir(
                Path::new("/work"),
                Path::new("/work/.git"),
                Some(Path::new(""))
            ),
            Path::new("/work/.git/hooks")
        );
    }
}
