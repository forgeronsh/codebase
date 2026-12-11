//! The I/O that every intention of codebase shares: running a provider or a hook under its
//! limits ([`runner`]), listing files and finding projects ([`repository`]), cutting a file list
//! into batches ([`batches`]), the hooks around a run ([`hooks`]), and the run of an intention
//! that returns diagnostics ([`diagnose`]). It knows no intention by name: each intention crate
//! gives its own [`diagnose::Kind`] and what is only its own (decision CB-175).

pub mod batches;
pub mod diagnose;
pub mod hooks;
pub mod repository;
pub mod runner;
pub mod stderr;
