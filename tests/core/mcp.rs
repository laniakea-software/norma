use std::path::PathBuf;
use std::sync::Arc;

use norma_lib::commands::db::DbState;
use norma_lib::mcp::{self, McpServerState, McpTool, ToolRegistration, ToolScope};
use norma_lib::models::api_key::ApiKeyScope;
use norma_lib::services::api_keys::ApiKeyStore;
use norma_lib::services::db::Database;
use rmcp::model::{CallToolRequestParams, ClientConfig};
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::ServiceExt;
use serde_json::json;
use tauri::test::MockRuntime;
use tauri::{AppHandle, Manager};

fn test_db(tag: &str) -> (Database, PathBuf) {
    let dir = std::env::temp_dir().join(format!("norma-mcp-test-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = Database::open(&dir.join("norma.db"), None).unwrap();
    (db, dir)
}

fn mock_app(db: Option<Database>) -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .manage(DbState::new(db))
        .manage(McpServerState::default())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

fn create_key(db: &Database, name: &str, scope: ApiKeyScope) -> String {
    let store = ApiKeyStore::new();
    let token = ApiKeyStore::generate_token();
    let hash = ApiKeyStore::hash_token(&token);
    store.create(db.conn(), name, scope, &hash).unwrap();
    token
}

/// Connect an rmcp client to the test server with the given bearer token.
async fn connect(
    port: u16,
    token: &str,
) -> rmcp::service::RunningService<rmcp::service::RoleClient, rmcp::model::InitializeRequestParams> {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        reqwest::header::AUTHORIZATION,
        format!("Bearer {token}").parse().unwrap(),
    );
    let http = reqwest::Client::builder().default_headers(headers).build().unwrap();
    let mut config = StreamableHttpClientTransportConfig::default();
    config.uri = format!("http://127.0.0.1:{port}/mcp").into();
    let transport = StreamableHttpClientTransport::with_client(http, config);
    ClientConfig::default().serve(transport).await.unwrap()
}

/// The first text content block of a tool result, for error-message assertions.
fn tool_result_text(result: &rmcp::model::CallToolResult) -> String {
    result
        .content
        .iter()
        .find_map(|c| match c {
            rmcp::model::ContentBlock::Text(t) => Some(t.text.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Tool-call arguments as the map rmcp expects.
fn args(value: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
    value.as_object().unwrap().clone()
}

#[tokio::test]
async fn rejects_missing_and_unknown_tokens() {
    let (db, _dir) = test_db("auth");
    let app = mock_app(Some(db));
    let port = mcp::start(app.handle(), 0, vec![]).unwrap();
    let url = format!("http://127.0.0.1:{port}/mcp");
    let client = reqwest::Client::new();

    let resp = client.post(&url).send().await.unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);

    let resp = client
        .post(&url)
        .header("authorization", "Bearer wrong")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);

    mcp::stop(app.handle());
}

#[tokio::test]
async fn rejects_foreign_host_and_origin() {
    let (db, _dir) = test_db("host");
    let app = mock_app(Some(db));
    let port = mcp::start(app.handle(), 0, vec![]).unwrap();
    let url = format!("http://127.0.0.1:{port}/mcp");
    let client = reqwest::Client::new();

    let resp = client
        .post(&url)
        .header("host", "evil.example.com")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::FORBIDDEN);

    let resp = client
        .post(&url)
        .header("origin", "http://evil.example.com")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::FORBIDDEN);

    mcp::stop(app.handle());
}

#[tokio::test]
async fn accepts_valid_key_and_serves_mcp() {
    let (db, _dir) = test_db("roundtrip");
    let token = create_key(&db, "test key", ApiKeyScope::Read);
    let app = mock_app(Some(db));
    let port = mcp::start(app.handle(), 0, vec![]).unwrap();

    let client = connect(port, &token).await;

    // Skeleton server: the tools capability is declared, the list is empty.
    let tools = client.list_tools(None).await.unwrap();
    assert!(tools.tools.is_empty());

    let status = mcp::status(app.handle());
    assert!(status.running);
    assert_eq!(status.port, Some(port));
    assert!(status.error.is_none());

    mcp::stop(app.handle());
}

#[tokio::test]
async fn revoked_key_stops_working() {
    let (db, _dir) = test_db("revoke");
    let token = create_key(&db, "temp", ApiKeyScope::Read);
    let app = mock_app(Some(db));
    let port = mcp::start(app.handle(), 0, vec![]).unwrap();
    let url = format!("http://127.0.0.1:{port}/mcp");
    let client = reqwest::Client::new();

    // A valid token passes auth (rmcp rejects the empty body, not the token).
    let resp = client
        .post(&url)
        .header("authorization", format!("Bearer {token}"))
        .send()
        .await
        .unwrap();
    assert_ne!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);

    // Revoke directly in the database; the next request must fail auth.
    {
        let state = app.state::<DbState>();
        let guard = state.lock().unwrap();
        let db = guard.as_ref().unwrap();
        let store = ApiKeyStore::new();
        let key = store
            .find_by_hash(db.conn(), &ApiKeyStore::hash_token(&token))
            .unwrap()
            .unwrap();
        store.revoke(db.conn(), key.id).unwrap();
    }
    let resp = client
        .post(&url)
        .header("authorization", format!("Bearer {token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);

    mcp::stop(app.handle());
}

#[tokio::test]
async fn status_tracks_lifecycle_and_bind_errors() {
    let (db_a, _dir_a) = test_db("life-a");
    let app_a = mock_app(Some(db_a));
    let (db_b, _dir_b) = test_db("life-b");
    let app_b = mock_app(Some(db_b));

    let port = free_port();
    let bound = mcp::start(app_a.handle(), port, vec![]).unwrap();
    assert_eq!(bound, port);
    assert!(mcp::status(app_a.handle()).running);

    // The same port on a second app fails to bind: error recorded, not running.
    assert!(mcp::start(app_b.handle(), port, vec![]).is_err());
    let status_b = mcp::status(app_b.handle());
    assert!(!status_b.running);
    assert!(status_b.error.is_some());

    mcp::stop(app_a.handle());
    assert!(!mcp::status(app_a.handle()).running);
}

#[tokio::test]
async fn sync_reconciles_with_desired_state() {
    let (db, _dir) = test_db("sync");
    let app = mock_app(Some(db));
    let handle = app.handle();
    let port1 = free_port();
    let port2 = free_port();

    // Disabled: nothing runs.
    mcp::sync(handle, false, port1, vec![]);
    assert!(!mcp::status(handle).running);

    // Enabled with the database open: starts on the desired port.
    mcp::sync(handle, true, port1, vec![]);
    assert_eq!(mcp::status(handle).port, Some(port1));

    // Already running on the desired port: no restart.
    mcp::sync(handle, true, port1, vec![]);
    assert_eq!(mcp::status(handle).port, Some(port1));

    // Port change: restarts on the new port.
    mcp::sync(handle, true, port2, vec![]);
    assert_eq!(mcp::status(handle).port, Some(port2));

    // Disabling stops the server.
    mcp::sync(handle, false, port2, vec![]);
    assert!(!mcp::status(handle).running);

    // Enabled but no database open: does not start.
    let app_no_db = mock_app(None);
    mcp::sync(app_no_db.handle(), true, port1, vec![]);
    assert!(!mcp::status(app_no_db.handle()).running);
}

// ===== Tool registry + dispatch (demo commands) =====

/// The demo tools bound to the mock runtime: registry metadata (R-free) plus
/// the macro-generated runtime-generic dispatch fns.
fn demo_tools() -> Vec<McpTool<MockRuntime>> {
    let mut tools = Vec::new();
    for registration in mcp::all_tools() {
        let dispatch: Arc<
            dyn Fn(&AppHandle<MockRuntime>, serde_json::Value) -> Result<serde_json::Value, String> + Send + Sync,
        > = match registration.name {
            "list_examples" => Arc::new(norma_lib::commands::examples::__mcp_dispatch__list_examples::<MockRuntime>),
            "create_example" => Arc::new(norma_lib::commands::examples::__mcp_dispatch__create_example::<MockRuntime>),
            // Other registered tools are exercised through the production (Wry) path and the
            // blanket registry test below; only the demo tools get MockRuntime dispatch arms here.
            _ => continue,
        };
        tools.push(McpTool {
            name: registration.name,
            description: registration.description,
            scope: registration.scope,
            input_schema: (registration.schema)(),
            dispatch,
        });
    }
    tools
}

#[test]
fn registry_contains_demo_tools_with_scopes_and_schemas() {
    let tools: Vec<&ToolRegistration> = mcp::all_tools().collect();
    let names: Vec<&str> = tools.iter().map(|t| t.name).collect();
    assert!(names.contains(&"list_examples"));
    assert!(names.contains(&"create_example"));

    let list = tools.iter().find(|t| t.name == "list_examples").unwrap();
    assert_eq!(list.scope, ToolScope::Read);
    assert!(!list.description.is_empty());

    let create = tools.iter().find(|t| t.name == "create_example").unwrap();
    assert_eq!(create.scope, ToolScope::Write);
    let schema = (create.schema)();
    let required: Vec<&str> = schema["required"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(required.contains(&"name"));
    // State/AppHandle params are excluded from the input schema.
    assert!(schema["properties"].get("state").is_none());
    assert!(schema["properties"].get("app").is_none());
}

#[test]
fn all_registered_tools_have_descriptions_and_object_schemas() {
    // Blanket check over the whole registry: every marked command must expose a
    // non-empty description (from its doc comment) and a JSON Schema object.
    let tools: Vec<&ToolRegistration> = mcp::all_tools().collect();
    assert!(!tools.is_empty());
    for tool in &tools {
        assert!(!tool.description.is_empty(), "{} has no description", tool.name);
        let schema = (tool.schema)();
        assert!(schema.is_object(), "{} schema is not an object", tool.name);
        assert!(
            schema["properties"].is_object(),
            "{} schema has no properties",
            tool.name
        );
    }
}

#[tokio::test]
async fn dispatch_runs_commands_on_any_runtime() {
    let (db, _dir) = test_db("dispatch");
    let app = mock_app(Some(db));
    let handle = app.handle();

    // Read tool.
    let result =
        norma_lib::commands::examples::__mcp_dispatch__list_examples::<MockRuntime>(handle, json!({})).unwrap();
    assert_eq!(result, json!(["example"]));

    // Write tool with a data argument.
    let result =
        norma_lib::commands::examples::__mcp_dispatch__create_example::<MockRuntime>(handle, json!({"name": "demo"}))
            .unwrap();
    assert_eq!(result, json!("created demo"));

    // Bad args are rejected with serde's message.
    let err =
        norma_lib::commands::examples::__mcp_dispatch__create_example::<MockRuntime>(handle, json!({"name": 123}))
            .unwrap_err();
    assert!(err.contains("name"));
}

#[tokio::test]
async fn serves_registered_tools_end_to_end() {
    let (db, _dir) = test_db("tools");
    let token = create_key(&db, "test key", ApiKeyScope::Write);
    let app = mock_app(Some(db));
    let port = mcp::start(app.handle(), 0, demo_tools()).unwrap();

    let client = connect(port, &token).await;

    // tools/list shows the demo tools with descriptions and input schemas.
    let tools = client.list_tools(None).await.unwrap();
    let names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    assert!(names.contains(&"list_examples"));
    assert!(names.contains(&"create_example"));
    let list = tools.tools.iter().find(|t| t.name == "list_examples").unwrap();
    assert!(!list.description.as_deref().unwrap_or("").is_empty());
    let create = tools.tools.iter().find(|t| t.name == "create_example").unwrap();
    let schema = serde_json::to_value(&create.input_schema).unwrap();
    assert!(schema["properties"].get("name").is_some());

    // tools/call runs the command and returns structured content.
    let result = client
        .call_tool(CallToolRequestParams::new("list_examples").with_arguments(args(json!({}))))
        .await
        .unwrap();
    assert_eq!(result.structured_content, Some(json!({"result": ["example"]})));
    assert_ne!(result.is_error, Some(true));

    let result = client
        .call_tool(CallToolRequestParams::new("create_example").with_arguments(args(json!({"name": "demo"}))))
        .await
        .unwrap();
    assert_eq!(result.structured_content, Some(json!({"result": "created demo"})));

    // Unknown tools are rejected.
    let result = client
        .call_tool(CallToolRequestParams::new("nope").with_arguments(args(json!({}))))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(true));

    mcp::stop(app.handle());
}

#[test]
fn mcp_dispatch_guard_marks_the_thread() {
    use norma_lib::commands::{mcp_dispatch_active, mcp_key_name, McpDispatchGuard, McpKeyNameGuard};

    assert!(!mcp_dispatch_active());
    {
        let _outer = McpDispatchGuard::new();
        assert!(mcp_dispatch_active());
        {
            // Nested guards restore the previous value on drop.
            let _inner = McpDispatchGuard::new();
            assert!(mcp_dispatch_active());
        }
        assert!(mcp_dispatch_active());
    }
    assert!(!mcp_dispatch_active());

    // Key-name attribution nests the same way.
    assert_eq!(mcp_key_name(), None);
    {
        let _outer = McpKeyNameGuard::new("my key".to_string());
        assert_eq!(mcp_key_name().as_deref(), Some("my key"));
        {
            let _inner = McpKeyNameGuard::new("other".to_string());
            assert_eq!(mcp_key_name().as_deref(), Some("other"));
        }
        assert_eq!(mcp_key_name().as_deref(), Some("my key"));
    }
    assert_eq!(mcp_key_name(), None);
}

#[tokio::test]
async fn scope_enforcement_filters_tools_and_rejects_write_calls() {
    let (db, _dir) = test_db("scope");
    let read_token = create_key(&db, "read key", ApiKeyScope::Read);
    let write_token = create_key(&db, "write key", ApiKeyScope::Write);
    let app = mock_app(Some(db));
    let port = mcp::start(app.handle(), 0, demo_tools()).unwrap();

    // A read key only sees read tools.
    let read = connect(port, &read_token).await;
    let tools = read.list_tools(None).await.unwrap();
    let names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    assert!(names.contains(&"list_examples"));
    assert!(!names.contains(&"create_example"));

    // Read tools remain callable.
    let result = read
        .call_tool(CallToolRequestParams::new("list_examples").with_arguments(args(json!({}))))
        .await
        .unwrap();
    assert_eq!(result.structured_content, Some(json!({"result": ["example"]})));

    // Calling a write tool by name is rejected at dispatch, even unlisted.
    let result = read
        .call_tool(CallToolRequestParams::new("create_example").with_arguments(args(json!({"name": "demo"}))))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(true));
    let text = tool_result_text(&result);
    assert!(text.contains("write-scope"), "unexpected error: {text}");

    // A write key sees every tool and reaches the command.
    let write = connect(port, &write_token).await;
    let tools = write.list_tools(None).await.unwrap();
    let names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    assert!(names.contains(&"create_example"));

    let result = write
        .call_tool(CallToolRequestParams::new("create_example").with_arguments(args(json!({"name": "demo"}))))
        .await
        .unwrap();
    assert_eq!(result.structured_content, Some(json!({"result": "created demo"})));
    assert_ne!(result.is_error, Some(true));

    mcp::stop(app.handle());
}
