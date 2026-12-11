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
        r#"#!/bin/sh
{MARKER}: {name}
# Written by `codebase githooks install`, removed by `codebase githooks uninstall`.
# A hook that was here before is kept beside this file as {chained}: it runs after
# Codebase's step, and the commit is refused when either of them fails.
hook={name}
status=0

# Runs the hook that was here before. A hook may find its work from its own name and place
# (husky does), so a shell script runs with $0 set to this file's path, which is the path git
# gave the hook before the install; any other hook is run as it is.
run_chained() {{
  # A script is passed to the shell as one argument: past what the system takes for one
  # (128 KiB on Linux) it could not start. A larger one runs as the file it is.
  if [ "$(wc -c < "$chained")" -gt 100000 ]; then
    "$chained" "$@"
    return $?
  fi
  first=$(head -n 1 "$chained")
  interp=
  flag=
  extra=
  case "$first" in
    '#!'*)
      IFS=' 	' read -r interp w1 w2 w3 <<EOF
${{first#??}}
EOF
      if [ "${{interp##*/}}" = env ]; then
        interp=$w1
        flag=$w2
        extra=$w3
      else
        flag=$w1
        extra="$w2$w3"
      fi
      ;;
  esac
  case "${{interp##*/}}" in
    sh | dash | ash | bash | zsh | ksh | mksh)
      case "$flag" in
        '' | -*)
          if [ -z "$extra" ] && command -v "$interp" >/dev/null 2>&1; then
            "$interp" ${{flag:+"$flag"}} -c "$(cat "$chained")" "$0" "$@"
            return $?
          fi
          ;;
      esac
      ;;
  esac
  "$chained" "$@"
}}

if command -v codebase >/dev/null 2>&1; then
  codebase githooks run "$hook" "$@"
  status=$?
else
  echo "codebase: not found on PATH, so the $hook hook cannot run (codebase githooks uninstall removes it)" >&2
  status=127
fi
chained="$(dirname "$0")/{chained}"
if [ -x "$chained" ]; then
  run_chained "$@"
  chained_status=$?
  if [ "$status" -eq 0 ]; then
    status=$chained_status
  fi
fi
exit "$status"
"#
    )
}

/// Whether `text` is a dispatcher written by Codebase, of this version or another.
#[must_use]
pub fn is_dispatcher(text: &str) -> bool {
    let mut lines = text.lines();
    lines.next() == Some("#!/bin/sh") && lines.next().is_some_and(|line| line.starts_with(MARKER))
}
