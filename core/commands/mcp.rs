use norma_macros::app_command;

use std::sync::Arc;

use serde::Serialize;
use specta::Type;
use tauri::AppHandle;

use super::config_store;
use crate::constants::DEFAULT_MCP_PORT;
use crate::mcp::{self, McpTool};

/// Status of the in-process MCP server.
#[derive(Serialize, Type)]
pub struct McpStatus {
    /// Whether the user allowed the server to run.
    pub enabled: bool,
    /// The configured port (the server binds 127.0.0.1 only).
    pub port: u16,
    /// Whether the server is currently listening.
    pub running: bool,
    /// The last startup or serve error, if any.
    pub error: Option<String>,
}

/// Validate an MCP port: 1-65535 (`u16` bounds the upper end; 0 is rejected).
pub fn validate_mcp_port(port: u16) -> Result<(), String> {
    if port == 0 {
        return Err("port must be between 1 and 65535".to_string());
    }
    Ok(())
}

/// Current MCP settings and runtime status.
#[app_command]
#[specta::specta]
pub fn get_mcp_status(app: AppHandle) -> Result<McpStatus, String> {
    let config = config_store(&app)?
        .load()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "config not created yet".to_string())?;
    let status = mcp::status(&app);
    Ok(McpStatus {
        enabled: config.mcp_enabled,
        port: config.mcp_port,
        running: status.running,
        error: status.error,
    })
}

/// The tool table served in production: every registered command, dispatched
/// through its Wry-concrete registry shim.
fn production_tools() -> Vec<McpTool<tauri::Wry>> {
    mcp::all_tools()
        .map(|registration| McpTool {
            name: registration.name,
            description: registration.description,
            scope: registration.scope,
            input_schema: (registration.schema)(),
            dispatch: Arc::new(move |app, args| (registration.dispatch)(app, args)),
        })
        .collect()
}

/// Allow or disallow the MCP server. Starts or stops it when the database is open.
#[app_command]
#[specta::specta]
pub fn set_mcp_enabled(app: AppHandle, enabled: bool) -> Result<(), String> {
    let store = config_store(&app)?;
    let port = store
        .load()
        .map_err(|e| e.to_string())?
        .map(|c| c.mcp_port)
        .unwrap_or(DEFAULT_MCP_PORT);
    store.set_mcp_enabled(enabled).map_err(|e| e.to_string())?;
    mcp::sync(&app, enabled, port, production_tools());
    Ok(())
}

/// Set the MCP server port. Restarts the server when it is running.
#[app_command]
#[specta::specta]
pub fn set_mcp_port(app: AppHandle, port: u16) -> Result<(), String> {
    validate_mcp_port(port)?;
    let store = config_store(&app)?;
    let enabled = store
        .load()
        .map_err(|e| e.to_string())?
        .map(|c| c.mcp_enabled)
        .unwrap_or(false);
    store.set_mcp_port(port).map_err(|e| e.to_string())?;
    mcp::sync(&app, enabled, port, production_tools());
    Ok(())
}

/// Reconcile the server with the config after the database opens. Called from
/// the DB_OPENED_EVENT listener in the app setup (core/templates/lib.rs.tpl).
pub fn on_db_opened(app: AppHandle) {
    let Ok(store) = config_store(&app) else {
        return;
    };
    let Ok(Some(config)) = store.load() else {
        return;
    };
    mcp::sync(&app, config.mcp_enabled, config.mcp_port, production_tools());
}
