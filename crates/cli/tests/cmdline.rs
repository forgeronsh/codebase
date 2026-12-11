//! Measures the command-line limit of the system the tests run on (decisions CB-69, CB-65): the
//! largest number of arguments of a fixed size that can be passed to a child process. CI prints
//! it for each runner, and the batch budget of a provider's file list is taken from these
//! measures, never from memory. The figure is the total of the bytes of the arguments, each
//! counted with the separator that follows it; the program path and the environment come on
//! top of it, and the line printed says how large the environment was.

#![cfg(test)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The size of each argument: far below the limit of one argument on every system (128 KiB on
/// Linux), so that the total is what limits.
const ARG_BYTES: usize = 1000;

/// More arguments than any system accepts (2 MiB on Linux, 1 MiB on macOS, 32 KiB on Windows).
const MOST_ARGS: usize = 8192;

fn standin() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let folder = exe
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .join("examples");
    let path = folder.join(format!("standin_args{}", std::env::consts::EXE_SUFFIX));
    assert!(
        path.is_file(),
        "{} is missing: the stand-ins are examples, built by `cargo test`",
        path.display()
    );
    path
}

/// Whether the system starts the stand-in with `count` arguments of [`ARG_BYTES`] each.
fn accepts(program: &Path, count: usize) -> bool {
    let arg = "x".repeat(ARG_BYTES);
    Command::new(program)
        .args(std::iter::repeat_n(&arg, count))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// The largest count accepted: the acceptance only ever turns from yes to no as the count
/// grows, so a bisection finds the edge.
fn most_accepted(program: &Path) -> usize {
    let (mut yes, mut no) = (1, MOST_ARGS);
    while no - yes > 1 {
        let middle = yes + (no - yes) / 2;
        if accepts(program, middle) {
            yes = middle;
        } else {
            no = middle;
        }
    }
    yes
}

#[test]
fn command_line_limit_is_measured_and_printed() {
    let program = standin();
    assert!(accepts(&program, 1), "the stand-in does not start at all");
    assert!(
        !accepts(&program, MOST_ARGS),
        "a command line of {MOST_ARGS} arguments of {ARG_BYTES} bytes was accepted: raise MOST_ARGS"
    );

    let count = most_accepted(&program);
    let bytes = count * (ARG_BYTES + 1);
    let environment: usize = std::env::vars_os()
        .map(|(name, value)| name.len() + value.len() + 2)
        .sum();
    let image = |name: &str| std::env::var(name).unwrap_or_else(|_| "unknown".to_owned());
    // The line CI logs are read for; the test passes, so nextest is told to show its output.
    println!(
        "command-line-limit os={} arch={} image_os={} image_version={} \
         arg_bytes={ARG_BYTES} max_args={count} max_total_bytes={bytes} environment_bytes={environment}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        image("ImageOS"),
        image("ImageVersion"),
    );

    // Every system the tests run on takes at least what Windows does (32 767 characters, the
    // program and the environment block aside).
    assert!(
        bytes >= 8 * 1024,
        "a limit of {bytes} bytes is below what any system documents"
    );
}
