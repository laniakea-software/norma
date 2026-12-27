//! Tests for the `#[app_command]` proc macro's expansion.
//!
//! The expansion logic lives in `norma-macros-core` (a regular crate, since a
//! proc-macro crate cannot export non-proc-macro items), so these tests can
//! inspect the generated code via `norma_macros_core::expand_str`.

#[test]
fn re_emits_tauri_command_and_preserves_attrs() {
    let out = norma_macros_core::expand_str(
        "#[specta::specta]\npub fn list_items(state: State<DbState>) -> Result<Vec<u8>, String> { Ok(vec![]) }",
    );
    assert!(out.contains("#[tauri::command(async)]"));
    assert!(out.contains("#[specta::specta]"));
    assert!(out.contains("pubfnlist_items"));
}

#[test]
fn runs_sync_commands_off_the_dispatch_thread() {
    // A plain `fn` marked `async` in Tauri's attribute is executed on the blocking thread pool
    // rather than inline on the IPC dispatch thread. Without it a slow command would block every
    // other invoke the webview has queued behind it.
    let out = norma_macros_core::expand_str("pub fn slow_query(state: State<DbState>) -> Result<u8, String> { Ok(1) }");
    assert!(out.contains("#[tauri::command(async)]"));
    // The function itself stays synchronous: the hint must not turn it into an `async fn`, which
    // would change the signature Tauri sees.
    assert!(out.contains("pubfnslow_query"));
    assert!(!out.contains("pubasyncfnslow_query"));
}

#[test]
fn async_commands_keep_their_own_asyncness() {
    // A real `async fn` still awaits internally; the body wrapper has to keep the `.await` so the
    // logging prologue stays outside the future.
    let out = norma_macros_core::expand_str("pub async fn fetch(id: String) -> Result<u8, String> { Ok(1) }");
    assert!(out.contains("#[tauri::command(async)]"));
    assert!(out.contains("pubasyncfnfetch"));
    assert!(out.contains("(async"));
    assert!(out.contains(".await"));
}

#[test]
fn logs_data_args_and_excludes_state() {
    let out = norma_macros_core::expand_str(
        "pub fn create_item(state: State<DbState>, input: ItemInput) -> Result<u8, String> { Ok(1) }",
    );
    assert!(out.contains("&((&input))"));
    assert!(!out.contains("&state"));
    assert!(out.contains("log_command_start(\"create_item\""));
}

#[test]
fn logs_ok_err_for_result_return() {
    let out = norma_macros_core::expand_str("pub fn foo(id: i32) -> Result<u8, String> { Ok(1) }");
    assert!(out.contains("log_command_ok(\"foo\""));
    assert!(out.contains("log_command_err(\"foo\""));
}

#[test]
fn logs_returned_for_non_result() {
    let out = norma_macros_core::expand_str("pub fn get_config() -> Config { Config }");
    assert!(out.contains("log_command_returned(\"get_config\""));
    assert!(!out.contains("log_command_ok"));
}

#[test]
fn wraps_async_body() {
    let out = norma_macros_core::expand_str(
        "pub async fn describe_item(state: State<AppState>, id: String) -> Result<Option<u8>, String> { Ok(None) }",
    );
    assert!(out.contains("(async"));
    assert!(out.contains(".await"));
    assert!(out.contains("&((&id))"));
}

#[test]
fn empty_args_tuple_when_only_state() {
    let out = norma_macros_core::expand_str(
        "pub fn list_entries(state: State<DbState>) -> Result<Vec<u8>, String> { Ok(vec![]) }",
    );
    assert!(out.contains("&(())"));
}

// ===== #[app_command] MCP markers =====

#[test]
fn mcp_marker_generates_tool_artifacts() {
    let out = norma_macros_core::expand_app_command_str(
        "/// List things.\npub fn list_things(state: State<DbState>, limit: i32) -> Result<Vec<u8>, String> { Ok(vec![]) }",
        "mcp_read",
    );
    assert!(out.contains("struct__McpArgsListThings"));
    assert!(out.contains("limit:i32"));
    assert!(out.contains("fn__mcp_schema__list_things"));
    assert!(out.contains("pubfn__mcp_dispatch__list_things"));
    assert!(out.contains("fn__mcp_dispatch_wry__list_things"));
    assert!(out.contains("inventory::submit!"));
    assert!(out.contains("crate::mcp::ToolRegistration::new"));
    assert!(out.contains("crate::mcp::ToolScope::Read"));
    assert!(out.contains("Listthings."));
    // State is excluded from the args struct and resolved from the app handle.
    assert!(out.contains("letstate=::tauri::Manager::state::<DbState>(app);"));
    // The args struct carries only the command's data params.
    assert!(out.contains("struct__McpArgsListThings{limit:i32}"));
    // Dispatch marks the thread so dev logs tag the call as MCP-originated.
    assert!(out.contains("let_guard=crate::commands::McpDispatchGuard::new();"));
}

#[test]
fn mcp_write_marker_sets_write_scope() {
    let out = norma_macros_core::expand_app_command_str(
        "pub fn do_thing(id: i32) -> Result<(), String> { Ok(()) }",
        "mcp_write",
    );
    assert!(out.contains("crate::mcp::ToolScope::Write"));
}

#[test]
fn mcp_marker_splits_app_handle_commands_into_generic_impl() {
    let out = norma_macros_core::expand_app_command_str(
        "pub fn get_thing(app: AppHandle, state: State<DbState>) -> Result<u8, String> { Ok(1) }",
        "mcp_read",
    );
    // The body moves into a runtime-generic impl fn; the command delegates to it.
    assert!(out.contains("fn__mcp_impl__get_thing<R:"));
    assert!(out.contains("app:::tauri::AppHandle<R>"));
    assert!(out.contains("__mcp_impl__get_thing(app,state)"));
    // Dispatch calls the impl generically with a cloned handle.
    assert!(out.contains("__mcp_impl__get_thing::<R>(app.clone(),state)"));
    // The command fn is a bare delegation — no logging wrapper of its own.
    assert!(out.contains("{__mcp_impl__get_thing(app,state)}"));
    // The logging wrapper moved into the impl fn, so MCP dispatch is logged too.
    let impl_pos = out.find("fn__mcp_impl__get_thing").unwrap();
    let log_pos = out.find("log_command_start").unwrap();
    assert!(log_pos > impl_pos, "logging wrapper must live in the impl fn");
}

#[test]
fn mcp_marker_rejects_async_commands() {
    let err = norma_macros_core::try_expand_app_command_str(
        "pub async fn fetch() -> Result<u8, String> { Ok(1) }",
        "mcp_read",
    )
    .unwrap_err();
    assert!(err.to_string().contains("do not support async commands"));
}

#[test]
fn app_command_rejects_unknown_marker() {
    let err = norma_macros_core::try_expand_app_command_str("pub fn f() -> Result<u8, String> { Ok(1) }", "bogus")
        .unwrap_err();
    assert!(err.to_string().contains("unknown #[app_command] argument"));
}

// ===== #[ts_export] =====

#[test]
fn ts_export_const_derives_camel_case_name_and_slice_type() {
    let out = norma_macros_core::expand_ts_export_str("pub const ITEMS: &[Item] = Item::ALL;", "");
    assert!(out.contains("pubconstITEMS"));
    assert!(out.contains("inventory::submit!"));
    assert!(out.contains("\"items\""));
    assert!(out.contains("\"Item[]\""));
    assert!(out.contains("register_mut::<Item>()"));
}

#[test]
fn ts_export_fn_derives_camel_case_name_and_record_type() {
    let out = norma_macros_core::expand_ts_export_str(
        "pub fn item_labels() -> HashMap<Item, String> { unimplemented!() }",
        "",
    );
    assert!(out.contains("pubfnitem_labels"));
    assert!(out.contains("\"itemLabels\""));
    assert!(out.contains("\"Record<Item,string>\""));
    assert!(out.contains("register_mut::<Item>()"));
    // String is a primitive: not registered with specta.
    assert!(!out.contains("register_mut::<String>()"));
}

#[test]
fn ts_export_rename_and_ts_type_overrides() {
    let out = norma_macros_core::expand_ts_export_str(
        "pub const DEFAULT_ITEM: Item = Item::A;",
        "rename = \"fallbackItem\", ts_type = \"Item\"",
    );
    assert!(out.contains("\"fallbackItem\""));
    assert!(out.contains("\"Item\""));
    assert!(!out.contains("\"defaultItem\""));
}

#[test]
fn ts_export_snake_case_fn_name_becomes_camel_case() {
    let out = norma_macros_core::expand_ts_export_str("pub fn db_file_name() -> String { unimplemented!() }", "");
    assert!(out.contains("\"dbFileName\""));
    assert!(out.contains("\"string\""));
}

#[test]
fn ts_export_serializes_payload_with_sorted_keys() {
    let out = norma_macros_core::expand_ts_export_str("pub const X: u8 = 1;", "");
    assert!(out.contains("__sort_keys"));
    assert!(out.contains("sort_by"));
}

#[test]
fn ts_export_rejects_fn_with_arguments() {
    let err = norma_macros_core::try_expand_ts_export_str("pub fn f(x: u8) -> u8 { x }", "").unwrap_err();
    assert!(err.to_string().contains("must not take arguments"));
}

#[test]
fn ts_export_rejects_unsupported_items() {
    let err = norma_macros_core::try_expand_ts_export_str("pub struct Foo;", "").unwrap_err();
    assert!(err.to_string().contains("supports only const and fn items"));
}

#[test]
fn ts_export_rejects_unknown_attribute_argument() {
    let err = norma_macros_core::try_expand_ts_export_str("pub const X: u8 = 1;", "bogus = \"y\"").unwrap_err();
    assert!(err.to_string().contains("unknown #[ts_export] argument"));
}
