//! Static registry of the commands exposed as MCP tools.
//!
//! The `#[app_command(mcp_read)]` / `#[app_command(mcp_write)]` markers submit a
//! [`ToolRegistration`] per command via `inventory`. `dispatch` is Wry-concrete
//! because a static registry cannot hold runtime-generic fn pointers; the macro
//! also generates a runtime-generic dispatch fn per command (used by tests and
//! by the server's tool table on any runtime).

/// Access scope a key needs to call a tool. `Write` keys cover `Read` tools.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ToolScope {
    Read,
    Write,
}

impl ToolScope {
    /// Whether a key with the given scope may invoke tools of this scope:
    /// write keys cover read + write, read keys only read tools.
    pub fn allows(self, key_scope: crate::models::api_key::ApiKeyScope) -> bool {
        match key_scope {
            crate::models::api_key::ApiKeyScope::Write => true,
            crate::models::api_key::ApiKeyScope::Read => matches!(self, ToolScope::Read),
        }
    }
}

/// A command exposed as an MCP tool.
pub struct ToolRegistration {
    pub name: &'static str,
    pub description: &'static str,
    pub scope: ToolScope,
    /// JSON Schema of the tool's input object.
    pub schema: fn() -> serde_json::Value,
    /// Wry-concrete dispatch: deserialize args, run the command, serialize the result.
    pub dispatch: fn(&tauri::AppHandle<tauri::Wry>, serde_json::Value) -> Result<serde_json::Value, String>,
}

impl ToolRegistration {
    pub const fn new(
        name: &'static str,
        description: &'static str,
        scope: ToolScope,
        schema: fn() -> serde_json::Value,
        dispatch: fn(&tauri::AppHandle<tauri::Wry>, serde_json::Value) -> Result<serde_json::Value, String>,
    ) -> Self {
        Self {
            name,
            description,
            scope,
            schema,
            dispatch,
        }
    }
}

inventory::collect!(ToolRegistration);

/// All registered tools.
pub fn all_tools() -> impl Iterator<Item = &'static ToolRegistration> {
    inventory::iter::<ToolRegistration>()
}
