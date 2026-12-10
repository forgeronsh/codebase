use std::io::{self, Read};

use super::{STDERR_KEPT, read_bounded, read_kept};

#[test]
fn a_reader_without_end_is_read_up_to_the_limit_only() {
    // `io::repeat` never ends: reading it all would never return.
    let read = read_bounded(io::repeat(b'x'), 1000).unwrap();
    assert!(read.over, "the limit is passed");
    assert!(read.bytes.len() <= 1000, "held {} bytes", read.bytes.len());
    assert!(
        read.bytes.capacity() <= 1000,
        "reserved {} bytes",
        read.bytes.capacity()
    );
}

#[test]
fn output_at_the_limit_is_kept_whole() {
    let read = read_bounded(io::repeat(b'x').take(1000), 1000).unwrap();
    assert!(!read.over);
    assert_eq!(read.bytes.len(), 1000);

    let read = read_bounded(io::repeat(b'x').take(1001), 1000).unwrap();
    assert!(read.over);
}

/// A reader that gives at most `step` bytes a read, without end.
struct Trickle {
    step: usize,
}

impl Read for Trickle {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = buffer.len().min(self.step);
        buffer.iter_mut().take(read).for_each(|byte| *byte = b'x');
        Ok(read)
    }
}

#[test]
fn the_buffer_grows_across_reads_but_never_past_the_limit() {
    // Small reads make the buffer grow many times; doubling would pass a limit that is not a
    // power of two times the step.
    let limit = 100_000;
    let read = read_bounded(Trickle { step: 1000 }, limit).unwrap();
    assert!(read.over, "the limit is passed");
    assert_eq!(read.bytes.len(), limit);
    assert!(
        read.bytes.capacity() <= limit,
        "reserved {} bytes for a limit of {limit}",
        read.bytes.capacity()
    );
}

#[test]
fn what_is_not_kept_is_still_read_to_the_end() {
    let total = 4 * STDERR_KEPT as u64;
    let mut pipe = io::repeat(b'x').take(total);
    let read = read_kept(&mut pipe, STDERR_KEPT).unwrap();
    assert_eq!(read.bytes.len(), STDERR_KEPT);
    assert_eq!(pipe.limit(), 0, "{} bytes left unread", pipe.limit());
}

#[cfg(unix)]
mod input {
    use std::process::Command;
    use std::time::Duration;

    use super::super::{Limits, RunError, run_with_input};

    const LIMITS: Limits = Limits {
        timeout: Duration::from_secs(5),
        output_bytes: 1024 * 1024,
    };

    #[test]
    fn the_input_reaches_the_process_and_stdin_is_closed_after_it() {
        let finished =
            run_with_input(Command::new("cat"), Some(b"hello".to_vec()), LIMITS).unwrap();
        assert_eq!(finished.stdout, b"hello");
    }

    #[test]
    fn input_larger_than_a_pipe_reaches_a_process_that_reads_it_all() {
        let input = vec![b'x'; 1024 * 1024];
        let finished = run_with_input(Command::new("cat"), Some(input.clone()), LIMITS).unwrap();
        assert_eq!(finished.stdout, input);
    }

    #[test]
    fn a_process_that_never_reads_its_input_does_not_block_the_run() {
        let mut command = Command::new("true");
        command.arg("ignored");
        let finished = run_with_input(command, Some(vec![b'x'; 4 * 1024 * 1024]), LIMITS).unwrap();
        assert_eq!(finished.code, Some(0));
    }

    #[test]
    fn a_process_that_sleeps_without_reading_is_stopped_at_the_timeout() {
        let mut command = Command::new("sleep");
        command.arg("30");
        let limits = Limits {
            timeout: Duration::from_millis(300),
            ..LIMITS
        };
        let error = run_with_input(command, Some(vec![b'x'; 4 * 1024 * 1024]), limits).unwrap_err();
        assert!(
            matches!(error, RunError::TimedOut { exited: false }),
            "{error:?}"
        );
    }
}
