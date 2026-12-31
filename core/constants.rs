use norma_macros::ts_export;

/// Central shared constants for the app.
#[ts_export]
pub const DB_FILE_NAME: &str = "norma.db";
pub const CONFIG_FILE_NAME: &str = "config.json";
pub const KEYCHAIN_SERVICE: &str = "norma";
/// Default page size for paginated list commands.
pub const DEFAULT_PAGE_SIZE: i64 = 50;
/// Emitted once the database has been opened, so startup work can react without living inside the DB command.
pub const DB_OPENED_EVENT: &str = "db-opened";
/// Default port for the in-process MCP server. Pick a port unique to your app
/// (each app in a suite needs its own); users can override it in settings.
#[ts_export]
pub const DEFAULT_MCP_PORT: u16 = 49200;
