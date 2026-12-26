//! Proc macros for Tauri commands.
//!
//! [`app_command`] is a drop-in replacement for `#[tauri::command]` that adds dev-only request/response logging to
//! every command for free. It re-emits `#[tauri::command]` (and preserves any other attributes such as
//! `#[specta::specta]`), so command registration and the TS bindings are unaffected. The expansion logic lives in
//! `macros-core` so it can be tested from `tests/`.

use proc_macro::TokenStream;
use syn::{parse_macro_input, Item, ItemFn};

/// Wrap a `#[tauri::command]` function with dev-only logging.
///
/// Logs the command name and its data arguments on entry, and the outcome (Ok/Err or plain return) plus elapsed time on
/// exit. `State<...>` and `AppHandle` parameters are excluded from the logged arguments.
#[proc_macro_attribute]
pub fn app_command(_attr: TokenStream, item: TokenStream) -> TokenStream {
    let input = parse_macro_input!(item as ItemFn);
    match norma_macros_core::expand(input) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Mark a `const` or zero-argument `fn` as exported to the frontend's generated TypeScript constants
/// (`app/lib/constants/<module>.ts`, produced by `bin/gen-api`).
///
/// The item is kept as-is; the macro additionally registers it in the `inventory`-based registry
/// (`crate::ts_export::TsExport`) with its TypeScript export name (derived from the Rust identifier:
/// `SCREAMING_SNAKE_CASE`/`snake_case` -> `camelCase`) and type expression (derived from the Rust
/// type). Override either with `#[ts_export(rename = "...", ts_type = "...")]`.
#[proc_macro_attribute]
pub fn ts_export(attr: TokenStream, item: TokenStream) -> TokenStream {
    let attr = parse_macro_input!(attr as norma_macros_core::TsExportAttr);
    let item = parse_macro_input!(item as Item);
    match norma_macros_core::expand_ts_export(attr, item) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}
