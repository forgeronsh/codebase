//! An interrupt (Ctrl-C, or the system asking the process to end) of a run that must put
//! something back before it ends.
//!
//! The handler only raises a flag. [`crate::runner`] follows it: a provider or a hook that is
//! running is stopped, the run ends with an error, and whoever holds something set aside puts it
//! back on the way out ([`crate::staged`]). Nothing here ends the process: a handler that did the
//! restoring itself would race the run it interrupted.
//!
//! The handler is installed by the run that needs it, never by default: the other commands keep
//! the default behaviour of a signal.

use std::sync::atomic::{AtomicBool, Ordering};

static REQUESTED: AtomicBool = AtomicBool::new(false);

/// The handler could not be installed, so an interrupt could not be followed.
#[derive(Debug, thiserror::Error)]
#[error("interrupts cannot be handled, so a run that sets files aside cannot start: {0}")]
pub struct InstallError(ctrlc::Error);

/// From now on an interrupt raises the flag [`requested`] reads, instead of ending the process.
/// Installed once per process; a second call has nothing to do.
///
/// # Errors
/// The system refused the handler.
pub fn install() -> Result<(), InstallError> {
    match ctrlc::set_handler(|| REQUESTED.store(true, Ordering::SeqCst)) {
        Ok(()) | Err(ctrlc::Error::MultipleHandlers) => Ok(()),
        Err(error) => Err(InstallError(error)),
    }
}

/// Whether an interrupt arrived since [`install`].
#[must_use]
pub fn requested() -> bool {
    REQUESTED.load(Ordering::SeqCst)
}
