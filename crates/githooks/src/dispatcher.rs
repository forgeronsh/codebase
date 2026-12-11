use crate::Hook;

/// The start of the second line of a dispatcher: what tells Codebase's file from another.
const MARKER: &str = "# codebase githooks dispatcher";

/// The text of the dispatcher of `hook`: a short shell script that runs Codebase's step, then
/// the hook that was there before if there is one, and fails when either failed.
#[must_use]
pub fn dispatcher(hook: Hook) -> String {
    let name = hook.name();
    let chained = hook.chained_name();
    format!(
        "#!/bin/sh\n\
{MARKER}: {name}\n\
# Written by `codebase githooks install`, removed by `codebase githooks uninstall`.\n\
# A hook that was here before is kept beside this file as {chained}: it runs after\n\
# Codebase's step, and the commit is refused when either of them fails.\n\
hook={name}\n\
status=0\n\
if command -v codebase >/dev/null 2>&1; then\n\
  codebase githooks run \"$hook\" \"$@\"\n\
  status=$?\n\
else\n\
  echo \"codebase: not found on PATH, so the $hook hook cannot run (codebase githooks uninstall removes it)\" >&2\n\
  status=127\n\
fi\n\
chained=\"$(dirname \"$0\")/{chained}\"\n\
if [ -x \"$chained\" ]; then\n\
  \"$chained\" \"$@\"\n\
  chained_status=$?\n\
  if [ \"$status\" -eq 0 ]; then\n\
    status=$chained_status\n\
  fi\n\
fi\n\
exit \"$status\"\n"
    )
}

/// Whether `text` is a dispatcher written by Codebase, of this version or another.
#[must_use]
pub fn is_dispatcher(text: &str) -> bool {
    let mut lines = text.lines();
    lines.next() == Some("#!/bin/sh") && lines.next().is_some_and(|line| line.starts_with(MARKER))
}
