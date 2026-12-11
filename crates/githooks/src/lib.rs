//! Codebase's git hooks (decisions CB-175, CB-178): where git reads hooks, the dispatcher that
//! Codebase writes there, and the plan of an install or an uninstall that keeps a hook already
//! in place and runs it after Codebase's own step. The crate does no I/O: the caller reads what
//! is in the hooks folder, asks for a plan, and applies the steps of the plan.
//!
//! The name is `githooks` so that it is not taken for the hooks of an intention
//! (`.codebase/hooks`, decision CB-41).

mod dispatcher;
mod hook;
mod location;
mod plan;

pub use dispatcher::{dispatcher, is_dispatcher};
pub use hook::Hook;
pub use location::hooks_dir;
pub use plan::{
    HookPlan, Observed, Outcome, Plan, PlanError, Slot, Step, Warning, plan_install, plan_uninstall,
};
