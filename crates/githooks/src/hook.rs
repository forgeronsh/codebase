/// A git hook Codebase installs a dispatcher for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hook {
    /// Runs before git asks for a commit message.
    PreCommit,
    /// Runs on the commit message, which git passes as a file.
    CommitMsg,
}

impl Hook {
    /// Every hook Codebase installs, in the order they are listed.
    pub const ALL: [Self; 2] = [Self::PreCommit, Self::CommitMsg];

    /// The file name git looks for.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::PreCommit => "pre-commit",
            Self::CommitMsg => "commit-msg",
        }
    }

    /// The hook of a file name, if Codebase installs one by that name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|hook| hook.name() == name)
    }

    /// The file an existing hook is moved to, beside the dispatcher.
    #[must_use]
    pub fn chained_name(self) -> String {
        format!("{}.codebase-chained", self.name())
    }
}
