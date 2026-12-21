//! Local Codex app-server client, thread discovery and turn verification.

pub mod approvals;
pub mod changes;
mod connection;
mod inventory;
mod policy;
pub mod projects;
mod protocol;
#[cfg(test)]
mod tests;
mod turns;

pub use connection::{CallError, Connection, Events, CALL_TIMEOUT, CODEX_BIN};
pub use inventory::{
    inventory, is_archived, list_index, list_index_where, thread_in_index, LIST_WAIT,
};
pub use policy::{
    tool_start_params, verify_tool_start, Sandbox, Started, ToolPolicy, APPROVAL_DECLINED,
};
pub use protocol::{
    input, managed_start_params, queue_ack, started_turn_id, turns_params, verify_existing,
    verify_started,
};
pub use turns::{
    correlate, ours_in_progress, queued, turn_times, Correlation, TurnEnd, TurnTracker,
};
