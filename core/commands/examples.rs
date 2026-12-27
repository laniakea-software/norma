//! Demo commands showing how to expose a command as an MCP tool.
//!
//! Delete this module when your app has real commands to expose: remove the
//! `pub mod examples;` line in `core/commands/mod.rs` and this file. The MCP
//! tests in `tests/core/mcp.rs` dispatch through these two commands.

use norma_macros::app_command;
use tauri::State;

use super::db::DbState;
use super::with_db;

/// List demo items. Exposed read-only over MCP.
#[app_command(mcp_read)]
#[specta::specta]
pub fn list_examples(state: State<DbState>) -> Result<Vec<String>, String> {
    with_db(&state, |_db| Ok(vec!["example".to_string()]))
}

/// Create a demo item. Exposed over MCP with write scope.
#[app_command(mcp_write)]
#[specta::specta]
pub fn create_example(state: State<DbState>, name: String) -> Result<String, String> {
    with_db(&state, |_db| Ok(format!("created {name}")))
}
