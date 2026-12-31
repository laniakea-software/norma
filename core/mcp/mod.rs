//! In-process MCP server: Streamable HTTP on 127.0.0.1, bearer-token auth
//! against the `api_keys` table, lifecycle tied to the open database.
//!
//! Generic over the tauri runtime so it can be smoke-tested on the mock
//! runtime; production drives it with the Wry app handle. Tools come from the
//! command registry (the `app_command` macro markers); the server receives its
//! tool table as a parameter so any runtime can serve it.

mod auth;
mod registry;

use std::net::TcpListener as StdTcpListener;
use std::sync::{Arc, Mutex};

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorData, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::tower::StreamableHttpService;
use rmcp::ServerHandler;
use tauri::{AppHandle, Manager, Runtime};
use tokio::sync::oneshot;

pub use registry::{all_tools, ToolRegistration, ToolScope};

use crate::commands::db::DbState;
use auth::{AuthContext, AuthenticatedKey};

/// The command invocation a tool dispatches through, bound to a tauri runtime.
///
/// The async-compatibility boundary: boxed-future support for async commands
/// later changes this type, the macro, and the `call_tool` call site — all
/// internal code.
pub type ToolDispatch<R> =
    Arc<dyn Fn(&AppHandle<R>, serde_json::Value) -> Result<serde_json::Value, String> + Send + Sync>;

/// A tool served over MCP, bound to a tauri runtime. Production builds these
/// from the static registry (Wry); tests build them from the macro-generated
/// runtime-generic dispatch fns.
pub struct McpTool<R: Runtime> {
    pub name: &'static str,
    pub description: &'static str,
    pub scope: ToolScope,
    pub input_schema: serde_json::Value,
    pub dispatch: ToolDispatch<R>,
}

/// Managed state tracking the running server. The task generation counter prevents a stopping task from clearing a
/// newer server's state.
#[derive(Default)]
pub struct McpServerState {
    inner: Arc<Mutex<Inner>>,
}

#[derive(Default)]
struct Inner {
    generation: u64,
    shutdown: Option<oneshot::Sender<()>>,
    port: Option<u16>,
    error: Option<String>,
}

/// Snapshot of the server state for status reporting.
pub struct McpServerStatus {
    pub running: bool,
    pub port: Option<u16>,
    pub error: Option<String>,
}

/// The MCP request handler: serves the tool table it was built with.
struct McpServer<R: Runtime> {
    app: AppHandle<R>,
    tools: Arc<Vec<McpTool<R>>>,
}

impl<R: Runtime> Clone for McpServer<R> {
    fn clone(&self) -> Self {
        Self {
            app: self.app.clone(),
            tools: Arc::clone(&self.tools),
        }
    }
}

impl<R: Runtime> ServerHandler for McpServer<R> {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::default();
        info.capabilities = ServerCapabilities::builder().enable_tools().build();
        info
    }

    fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> impl std::future::Future<Output = Result<ListToolsResult, ErrorData>> + Send + '_ {
        // Fail closed: without an authenticated key no tools are listed.
        let key = authenticated_key(&context);
        let tools: Vec<Tool> = self
            .tools
            .iter()
            .filter(|t| key.as_ref().is_some_and(|k| t.scope.allows(k.scope)))
            .map(tool_to_rmcp)
            .collect();
        async move { Ok(ListToolsResult::with_all_items(tools)) }
    }

    fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> impl std::future::Future<Output = Result<CallToolResponse, ErrorData>> + Send + '_ {
        let name = request.name.to_string();
        let args = match request.arguments {
            Some(map) => serde_json::Value::Object(map),
            None => serde_json::Value::Object(serde_json::Map::new()),
        };
        let found = self
            .tools
            .iter()
            .find(|t| t.name == name.as_str())
            .map(|t| (t.scope, Arc::clone(&t.dispatch)));
        let key = authenticated_key(&context);
        let app = self.app.clone();
        async move {
            let Some((scope, dispatch)) = found else {
                return Ok(CallToolResult::error(vec![ContentBlock::text(format!("unknown tool: {name}"))]).into());
            };
            // Fail closed: no authenticated key means no dispatch.
            let Some(key) = key else {
                return Ok(
                    CallToolResult::error(vec![ContentBlock::text("no authenticated API key on request")]).into(),
                );
            };
            if !scope.allows(key.scope) {
                return Ok(CallToolResult::error(vec![ContentBlock::text(format!(
                    "tool '{name}' requires a write-scope API key"
                ))])
                .into());
            }
            // Attribute the dev-log lines to this key for the duration of the dispatch.
            let _key_guard = crate::commands::McpKeyNameGuard::new(key.name);
            match dispatch(&app, args) {
                Ok(value) => {
                    // Structured content must be a JSON object on the wire (rmcp strips
                    // non-object values for peers on older protocol versions), so wrap
                    // the command output.
                    let structured = serde_json::json!({ "result": value });
                    let mut result = CallToolResult::structured(structured);
                    result.content = vec![ContentBlock::text(serde_json::to_string(&value).unwrap_or_default())];
                    Ok(result.into())
                }
                Err(e) => Ok(CallToolResult::error(vec![ContentBlock::text(e)]).into()),
            }
        }
    }
}

fn tool_to_rmcp<R: Runtime>(tool: &McpTool<R>) -> Tool {
    let schema = match &tool.input_schema {
        serde_json::Value::Object(map) => Arc::new(map.clone()),
        _ => Arc::new(serde_json::Map::new()),
    };
    Tool::new(tool.name, tool.description, schema)
}

/// The authenticated key attached by the auth middleware. rmcp carries the axum request parts
/// (with their extensions) into the handler context.
fn authenticated_key(context: &RequestContext<RoleServer>) -> Option<AuthenticatedKey> {
    context
        .extensions
        .get::<axum::http::request::Parts>()
        .and_then(|parts| parts.extensions.get::<AuthenticatedKey>())
        .cloned()
}

/// Current server status (running, bound port, last error).
pub fn status<R: Runtime>(app: &AppHandle<R>) -> McpServerStatus {
    let state = app.state::<McpServerState>();
    let inner = state.inner.lock().unwrap();
    McpServerStatus {
        running: inner.shutdown.is_some(),
        port: inner.port,
        error: inner.error.clone(),
    }
}

/// Start the server on 127.0.0.1:`port` (0 lets the OS assign, for tests), stopping any previously running server
/// first. Returns the bound port. Bind and serve failures are recorded in the managed state.
pub fn start<R: Runtime>(app: &AppHandle<R>, port: u16, tools: Vec<McpTool<R>>) -> Result<u16, String> {
    let state = app.state::<McpServerState>();
    let (generation, previous) = {
        let mut inner = state.inner.lock().unwrap();
        inner.generation += 1;
        inner.port = None;
        inner.error = None;
        (inner.generation, inner.shutdown.take())
    };
    if let Some(tx) = previous {
        let _ = tx.send(());
    }

    let listener = match StdTcpListener::bind(("127.0.0.1", port)) {
        Ok(listener) => listener,
        Err(e) => {
            let message = format!("failed to bind 127.0.0.1:{port}: {e}");
            let mut inner = state.inner.lock().unwrap();
            if inner.generation == generation {
                inner.error = Some(message.clone());
            }
            return Err(message);
        }
    };
    let bound_port = listener.local_addr().map_err(|e| e.to_string())?.port();
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;

    let (shutdown_tx, shutdown_rx) = oneshot::channel();
    {
        let mut inner = state.inner.lock().unwrap();
        inner.shutdown = Some(shutdown_tx);
        inner.port = Some(bound_port);
    }

    let inner = Arc::clone(&state.inner);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let result = serve(app, bound_port, listener, shutdown_rx, tools).await;
        let mut inner = inner.lock().unwrap();
        if inner.generation == generation {
            inner.shutdown = None;
            inner.port = None;
            if let Err(e) = result {
                inner.error = Some(e);
            }
        }
    });
    Ok(bound_port)
}

/// Stop the running server, if any.
pub fn stop<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<McpServerState>();
    let tx = {
        let mut inner = state.inner.lock().unwrap();
        inner.generation += 1;
        inner.port = None;
        inner.error = None;
        inner.shutdown.take()
    };
    if let Some(tx) = tx {
        let _ = tx.send(());
    }
}

/// Reconcile the running server with the desired state: listening iff `enabled` and the database is open, on `port`.
/// Restarts when the port changed.
pub fn sync<R: Runtime>(app: &AppHandle<R>, enabled: bool, port: u16, tools: Vec<McpTool<R>>) {
    let db_open = {
        let state = app.state::<DbState>();
        let guard = state.lock().unwrap();
        guard.is_some()
    };
    let current = status(app);
    let desired = enabled && db_open;
    match (desired, current.running) {
        (true, false) => {
            let _ = start(app, port, tools);
        }
        (false, true) => stop(app),
        (true, true) if current.port != Some(port) => {
            let _ = start(app, port, tools);
        }
        _ => {}
    }
}

async fn serve<R: Runtime>(
    app: AppHandle<R>,
    port: u16,
    listener: StdTcpListener,
    shutdown_rx: oneshot::Receiver<()>,
    tools: Vec<McpTool<R>>,
) -> Result<(), String> {
    let tools = Arc::new(tools);
    let service = StreamableHttpService::new(
        {
            let app = app.clone();
            let tools = Arc::clone(&tools);
            move || {
                Ok(McpServer {
                    app: app.clone(),
                    tools: Arc::clone(&tools),
                })
            }
        },
        Arc::new(LocalSessionManager::default()),
        Default::default(),
    );
    let router = axum::Router::new()
        .nest_service("/mcp", service)
        .layer(axum::middleware::from_fn_with_state(
            AuthContext { app, port },
            auth::middleware::<R>,
        ));
    let listener = tokio::net::TcpListener::from_std(listener).map_err(|e| e.to_string())?;
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            let _ = shutdown_rx.await;
        })
        .await
        .map_err(|e| e.to_string())
}
