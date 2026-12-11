//! The command-line budget of a file-scoped provider, and the batches a file list is cut into
//! when it passes it (decision CB-65).
//!
//! A file-scoped provider gets its files as arguments. The operating system refuses a command
//! line past its limit, and the provider would then not start at all. So the line is measured
//! before the provider starts: while it fits the budget the run is one; past it, the files are
//! cut, in path order, into consecutive batches that each fit.

#[cfg(test)]
mod tests;

/// What an argument costs besides its bytes. On Unix, the NUL that ends it and the pointer to it
/// in the argument vector (8 bytes on every target that has them), which the kernel counts
/// against the limit: a short path costs far more than its length. On Windows, the separator
/// and the pair of quotes that an argument with a space needs.
#[cfg(unix)]
const PER_ARGUMENT: usize = 1 + 8;
#[cfg(not(unix))]
const PER_ARGUMENT: usize = 1 + 2;

/// The command-line budget of the system, in the unit of the measure below: the bytes of the
/// arguments, each counted with what [`PER_ARGUMENT`] adds. The executable and the environment
/// are paid out of the margin.
///
/// Each value is taken from the line `command-line-limit` that the test `cmdline` prints in CI
/// (decision CB-69), never from memory, and set below it by a margin. The measure is of the
/// largest total of arguments of 1000 bytes a child process accepted, found by bisection, in
/// the run of 2026-12-10 of the pull request that enabled the matrix (CB-59):
///
/// | system | runner image | measured | environment | budget |
/// | --- | --- | --- | --- | --- |
/// | Linux | ubuntu26 20261129.15.1 | 4 152 148 | 7 364 | 2 000 000 |
/// | macOS, aarch64 | macos26 20261130.0538.1 | 1 031 030 | 7 945 | 900 000 |
/// | Windows | win25-vs2026 20261207.335.1 | 32 032 | 11 335 | 28 000 |
///
/// The Linux limit is a quarter of the stack a process may use, which a user can set, so its
/// margin is a half; the other two systems have a fixed limit and keep an eighth. A system with
/// no measure takes the smallest budget, which is the one of Windows. A new measure replaces a
/// value here, with its image and date.
#[cfg(target_os = "linux")]
const BUDGET: usize = 2_000_000;
#[cfg(target_os = "macos")]
const BUDGET: usize = 900_000;
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
const BUDGET: usize = 28_000;

/// The budget of the system Codebase runs on.
pub const fn budget() -> usize {
    BUDGET
}

/// What one argument adds to a command line.
fn cost(argument: &str) -> usize {
    argument.len().saturating_add(PER_ARGUMENT)
}

/// What the executable and the arguments that are not files add to a command line.
pub fn fixed_cost(executable: &str, arguments: &[String]) -> usize {
    arguments.iter().fold(cost(executable), |total, argument| {
        total.saturating_add(cost(argument))
    })
}

/// A file that alone passes the budget: no batch can hold it.
#[derive(Debug, PartialEq, Eq)]
pub struct TooLong<'a> {
    pub file: &'a str,
    /// What the command line would cost with this file as its only one.
    pub cost: usize,
}

/// The files cut into the fewest consecutive batches whose command lines each fit `budget`,
/// given the `fixed` cost of the line without files. The files in one batch when they all fit,
/// as they come; past it, in path order. A file whose line alone passes the budget is the
/// error.
///
/// # Errors
/// The first file, in path order, that alone passes the budget.
pub fn split<'a>(
    fixed: usize,
    files: &'a [String],
    budget: usize,
) -> Result<Vec<Vec<&'a str>>, TooLong<'a>> {
    let total = files
        .iter()
        .fold(fixed, |total, file| total.saturating_add(cost(file)));
    let mut ordered: Vec<&str> = files.iter().map(String::as_str).collect();
    if total <= budget {
        return Ok(vec![ordered]);
    }
    ordered.sort_unstable();
    let mut batches: Vec<Vec<&str>> = Vec::new();
    let mut used = fixed;
    for file in ordered {
        let own = cost(file);
        if fixed.saturating_add(own) > budget {
            return Err(TooLong {
                file,
                cost: fixed.saturating_add(own),
            });
        }
        match batches.last_mut() {
            Some(batch) if used.saturating_add(own) <= budget => {
                batch.push(file);
                used = used.saturating_add(own);
            }
            _ => {
                batches.push(vec![file]);
                used = fixed.saturating_add(own);
            }
        }
    }
    Ok(batches)
}
