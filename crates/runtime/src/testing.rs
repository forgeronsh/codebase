//! Helpers shared by the unit tests of this crate.

/// The runner stops and reaps every child of the process that its run did not start (it is a
/// subreaper on Linux), so unit tests that start processes must not overlap: one would reap the
/// child of another ("No child processes", or a stop that reaches another run's job). Each such
/// test takes this lock first and holds it to its end.
pub fn serial() -> std::sync::MutexGuard<'static, ()> {
    static SPAWNING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    SPAWNING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
