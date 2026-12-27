//! Shared expansion logic for the `#[app_command]` proc macro.
//!
//! Kept in a regular (non-proc-macro) crate so the expansion can be tested from `tests/` — a proc-macro crate cannot
//! export non-proc-macro items.

use proc_macro2::TokenStream as TokenStream2;
use quote::{format_ident, quote, ToTokens};
use syn::{FnArg, ItemFn, ReturnType, Type};

/// Attribute arguments for `#[app_command]`: no argument, or an MCP exposure marker.
pub enum AppCommandAttr {
    None,
    McpRead,
    McpWrite,
}

impl syn::parse::Parse for AppCommandAttr {
    fn parse(input: syn::parse::ParseStream) -> syn::Result<Self> {
        if input.is_empty() {
            return Ok(Self::None);
        }
        let ident: syn::Ident = input.parse()?;
        match ident.to_string().as_str() {
            "mcp_read" => Ok(Self::McpRead),
            "mcp_write" => Ok(Self::McpWrite),
            _ => Err(syn::Error::new_spanned(
                ident,
                "unknown #[app_command] argument (expected `mcp_read` or `mcp_write`)",
            )),
        }
    }
}

/// A command parameter, classified for logging and MCP dispatch generation.
enum CommandParam {
    /// `state: State<T>` — binding ident and the inner state type `T`.
    State(syn::Ident, Type),
    /// `app: AppHandle` — binding ident.
    AppHandle(syn::Ident),
    /// A data parameter — binding ident and type.
    Data(syn::Ident, Type),
}

impl CommandParam {
    /// The binding identifier, for every variant.
    fn ident(&self) -> &syn::Ident {
        match self {
            CommandParam::State(ident, _) | CommandParam::AppHandle(ident) | CommandParam::Data(ident, _) => ident,
        }
    }

    /// Data parameters only: binding identifier and type.
    fn data(&self) -> Option<(&syn::Ident, &Type)> {
        match self {
            CommandParam::Data(ident, ty) => Some((ident, ty)),
            _ => None,
        }
    }

    /// State parameters only: binding identifier and inner state type.
    fn state(&self) -> Option<(&syn::Ident, &Type)> {
        match self {
            CommandParam::State(ident, ty) => Some((ident, ty)),
            _ => None,
        }
    }
}

/// The inner type `T` of a `State<T>` parameter (lifetime arguments skipped).
fn state_inner_type(ty: &Type) -> Option<Type> {
    let Type::Path(tp) = ty else { return None };
    let seg = tp.path.segments.last()?;
    if seg.ident != "State" {
        return None;
    }
    let syn::PathArguments::AngleBracketed(args) = &seg.arguments else {
        return None;
    };
    args.args.iter().find_map(|arg| match arg {
        syn::GenericArgument::Type(t) => Some(t.clone()),
        _ => None,
    })
}

/// Whether the type is `AppHandle` (any generic arguments).
fn is_app_handle_type(ty: &Type) -> bool {
    let Type::Path(tp) = ty else { return false };
    tp.path
        .segments
        .last()
        .map(|s| s.ident == "AppHandle")
        .unwrap_or(false)
}

fn classify_params(input: &ItemFn) -> syn::Result<Vec<CommandParam>> {
    let mut params = Vec::new();
    for arg in &input.sig.inputs {
        let FnArg::Typed(pat_type) = arg else {
            continue;
        };
        let syn::Pat::Ident(pat_ident) = &*pat_type.pat else {
            return Err(syn::Error::new_spanned(
                &pat_type.pat,
                "#[app_command] supports only identifier parameters",
            ));
        };
        let ident = pat_ident.ident.clone();
        if let Some(inner) = state_inner_type(&pat_type.ty) {
            params.push(CommandParam::State(ident, inner));
        } else if is_app_handle_type(&pat_type.ty) {
            params.push(CommandParam::AppHandle(ident));
        } else {
            params.push(CommandParam::Data(ident, (*pat_type.ty).clone()));
        }
    }
    Ok(params)
}

/// Doc-comment lines of an item, trimmed, joined with newlines.
fn doc_description(attrs: &[syn::Attribute]) -> String {
    attrs
        .iter()
        .filter_map(|attr| {
            if !attr.path().is_ident("doc") {
                return None;
            }
            let syn::Meta::NameValue(nv) = &attr.meta else {
                return None;
            };
            let syn::Expr::Lit(expr_lit) = &nv.value else {
                return None;
            };
            let syn::Lit::Str(lit) = &expr_lit.lit else {
                return None;
            };
            Some(lit.value().trim().to_string())
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `list_accounts` -> `ListAccounts` (for generated type names).
fn to_pascal_case(name: &str) -> String {
    name.split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect()
}

/// Expand a `#[tauri::command]` function into the same function wrapped with dev-only logging. Re-emits
/// `#[tauri::command]` and preserves other attributes (e.g. `#[specta::specta]`).
///
/// With an MCP marker (`mcp_read` / `mcp_write`), additionally generates the tool's args struct
/// (schemars schema), a runtime-generic dispatch fn, a Wry-concrete dispatch shim, and the
/// `inventory` registration in `crate::mcp::ToolRegistration`. Commands taking `AppHandle` get
/// their body and the logging wrapper moved into a runtime-generic impl fn (the command
/// delegates to it) so dispatch works for any tauri runtime and MCP calls are logged like
/// frontend calls. Async commands are rejected: dispatch wrappers are plain fn
/// pointers, and boxed-future support is added when the first async command needs a marker.
pub fn expand(attr: AppCommandAttr, input: ItemFn) -> syn::Result<TokenStream2> {
    let name = &input.sig.ident;
    let name_str = name.to_string();
    let vis = &input.vis;
    let sig = &input.sig;
    let attrs = &input.attrs;
    let is_async = input.sig.asyncness.is_some();
    let body = &input.block;

    let mcp_scope = match &attr {
        AppCommandAttr::None => None,
        AppCommandAttr::McpRead => Some(quote! { Read }),
        AppCommandAttr::McpWrite => Some(quote! { Write }),
    };
    if mcp_scope.is_some() && is_async {
        return Err(syn::Error::new_spanned(
            &input.sig,
            "#[app_command(mcp_read)] / #[app_command(mcp_write)] do not support async commands yet",
        ));
    }

    let params = classify_params(&input)?;

    // Data arguments to log: everything except Tauri's State and AppHandle.
    let loggable: Vec<&syn::Ident> = params
        .iter()
        .filter_map(CommandParam::data)
        .map(|(ident, _)| ident)
        .collect();
    let args_tuple = if loggable.is_empty() {
        quote! { () }
    } else {
        quote! { (#(&#loggable),*) }
    };

    let is_result = matches!(&sig.output, ReturnType::Type(_, ty) if is_result_type(ty));

    // AppHandle-taking commands exposed over MCP get their body moved into a runtime-generic
    // impl fn; the command delegates to it. The logging wrapper moves along, so MCP dispatch
    // (which calls the impl directly) is logged like a frontend call. State-only commands keep
    // their body inline.
    let split_impl = mcp_scope.is_some()
        && params
            .iter()
            .any(|p| matches!(p, CommandParam::AppHandle(_)));
    let suffix = name_str.to_lowercase();
    let impl_fn = format_ident!("__mcp_impl__{suffix}");
    let all_idents: Vec<&syn::Ident> = params.iter().map(CommandParam::ident).collect();

    let result_expr = if is_async {
        quote! { (async #body).await }
    } else {
        quote! { #body }
    };

    let log_end = if is_result {
        quote! {
            match &__norma_result {
                Ok(_) => crate::commands::log_command_ok(#name_str, __norma_start.elapsed()),
                Err(e) => crate::commands::log_command_err(#name_str, e, __norma_start.elapsed()),
            }
        }
    } else {
        quote! { crate::commands::log_command_returned(#name_str, __norma_start.elapsed()); }
    };

    // `async` here is Tauri's execution-context hint, not the function's own signature: on a
    // non-`async` fn it runs the body on the async runtime's blocking thread pool instead of
    // inline on the IPC dispatch thread. Without it every command is dispatched synchronously in
    // the order the webview sends them, so one slow command holds up every other call.
    //
    // Impl-split commands delegate bare: the logging wrapper lives in the impl fn (below), so
    // MCP dispatch — which calls the impl directly — is logged like a frontend call.
    let command_body = if split_impl {
        quote! { #impl_fn(#(#all_idents),*) }
    } else {
        quote! {
            let __norma_start = std::time::Instant::now();
            crate::commands::log_command_start(#name_str, &(#args_tuple));
            let __norma_result = #result_expr;
            #log_end
            __norma_result
        }
    };
    let command_fn = quote! {
        #[tauri::command(async)]
        #(#attrs)*
        #vis #sig {
            #command_body
        }
    };

    // Runtime-generic impl fn holding the original body plus the logging wrapper (AppHandle
    // commands exposed over MCP; split_impl implies non-async — async marked commands are
    // rejected above).
    let impl_tokens = if split_impl {
        let output = &sig.output;
        let impl_inputs: Vec<TokenStream2> = input
            .sig
            .inputs
            .iter()
            .map(|arg| match arg {
                FnArg::Typed(pat_type) if is_app_handle_type(&pat_type.ty) => {
                    let pat = &*pat_type.pat;
                    quote! { #pat: ::tauri::AppHandle<R> }
                }
                other => quote! { #other },
            })
            .collect();
        quote! {
            #[doc(hidden)]
            fn #impl_fn<R: ::tauri::Runtime>(#(#impl_inputs),*) #output {
                let __norma_start = std::time::Instant::now();
                crate::commands::log_command_start(#name_str, &(#args_tuple));
                let __norma_result = #body;
                #log_end
                __norma_result
            }
        }
    } else {
        quote! {}
    };

    let mcp_tokens = match &mcp_scope {
        Some(scope) => expand_mcp(
            &input,
            &params,
            &McpSpec {
                name_str: &name_str,
                suffix: &suffix,
                impl_fn: &impl_fn,
                is_result,
                split_impl,
                scope,
            },
        ),
        None => quote! {},
    };

    Ok(quote! {
        #command_fn
        #impl_tokens
        #mcp_tokens
    })
}

/// Values derived once in [`expand`] and shared with [`expand_mcp`], so the two never drift apart.
#[derive(Clone, Copy)]
struct McpSpec<'a> {
    name_str: &'a str,
    suffix: &'a str,
    impl_fn: &'a syn::Ident,
    is_result: bool,
    split_impl: bool,
    scope: &'a TokenStream2,
}

/// Generate the MCP tool artifacts for a marked command: args struct, schema fn,
/// runtime-generic dispatch fn, Wry dispatch shim, and the inventory registration.
fn expand_mcp(input: &ItemFn, params: &[CommandParam], spec: &McpSpec) -> TokenStream2 {
    let McpSpec {
        name_str,
        suffix,
        impl_fn,
        is_result,
        split_impl,
        scope,
    } = *spec;
    let name = &input.sig.ident;
    let args_struct = format_ident!("__McpArgs{}", to_pascal_case(name_str));
    let schema_fn = format_ident!("__mcp_schema__{suffix}");
    let dispatch_fn = format_ident!("__mcp_dispatch__{suffix}");
    let wry_fn = format_ident!("__mcp_dispatch_wry__{suffix}");
    let description = doc_description(&input.attrs);

    let data_fields: Vec<TokenStream2> = params
        .iter()
        .filter_map(CommandParam::data)
        .map(|(ident, ty)| quote! { #ident: #ty })
        .collect();

    let state_bindings: Vec<TokenStream2> = params
        .iter()
        .filter_map(CommandParam::state)
        .map(|(ident, ty)| {
            quote! {
                let #ident = ::tauri::Manager::state::<#ty>(app);
            }
        })
        .collect();

    // Each variant maps to a genuinely different argument expression, so this match stays explicit.
    let call_args: Vec<TokenStream2> = params
        .iter()
        .map(|p| match p {
            CommandParam::State(ident, _) => quote! { #ident },
            CommandParam::AppHandle(_) => quote! { app.clone() },
            CommandParam::Data(ident, _) => quote! { parsed.#ident },
        })
        .collect();
    let call_target = if split_impl {
        quote! { #impl_fn::<R> }
    } else {
        quote! { #name }
    };

    let result_mapping = if is_result {
        quote! {
            match result {
                Ok(value) => ::serde_json::to_value(value).map_err(|e| e.to_string()),
                Err(e) => Err(e),
            }
        }
    } else {
        quote! { ::serde_json::to_value(result).map_err(|e| e.to_string()) }
    };

    quote! {
        #[doc(hidden)]
        #[derive(serde::Deserialize, schemars::JsonSchema)]
        struct #args_struct {
            #(#data_fields),*
        }

        #[doc(hidden)]
        fn #schema_fn() -> ::serde_json::Value {
            let mut schema = ::serde_json::to_value(::schemars::schema_for!(#args_struct))
                .expect("MCP input schema must serialize");
            if let ::serde_json::Value::Object(map) = &mut schema {
                // Zero-argument tools: schemars omits `properties`; emit an explicit empty
                // object so every tool schema has the same shape.
                if !map.contains_key("properties") {
                    map.insert(
                        "properties".to_string(),
                        ::serde_json::Value::Object(::serde_json::Map::new()),
                    );
                }
                // Drop the generated struct name from the schema title: it is an internal
                // identifier, not something to show an AI model.
                map.remove("title");
            }
            schema
        }

        #[doc(hidden)]
        pub fn #dispatch_fn<R: ::tauri::Runtime>(
            app: &::tauri::AppHandle<R>,
            args: ::serde_json::Value,
        ) -> Result<::serde_json::Value, String> {
            let parsed: #args_struct = ::serde_path_to_error::deserialize(args)
                .map_err(|e| e.to_string())?;
            #(#state_bindings)*
            // Mark the thread so dev logs tag this call as MCP-originated ([mcp] prefix).
            let _guard = crate::commands::McpDispatchGuard::new();
            let result = #call_target(#(#call_args),*);
            #result_mapping
        }

        #[doc(hidden)]
        fn #wry_fn(
            app: &::tauri::AppHandle<::tauri::Wry>,
            args: ::serde_json::Value,
        ) -> Result<::serde_json::Value, String> {
            #dispatch_fn::<::tauri::Wry>(app, args)
        }

        ::inventory::submit! {
            crate::mcp::ToolRegistration::new(
                #name_str,
                #description,
                crate::mcp::ToolScope::#scope,
                #schema_fn,
                #wry_fn,
            )
        }
    }
}

fn is_result_type(ty: &Type) -> bool {
    matches!(ty, Type::Path(tp) if tp.path.segments.last().map(|s| s.ident == "Result").unwrap_or(false))
}

/// Test-only convenience: expand a command function's source and return the generated code with whitespace stripped,
/// so tests can assert on the output without depending on `syn` directly.
pub fn expand_str(fn_src: &str) -> String {
    try_expand_app_command_str(fn_src, "").unwrap()
}

/// Test-only convenience: expand a command function's source with the given `#[app_command]`
/// attribute arguments, whitespace-stripped. Panics on expansion errors.
pub fn expand_app_command_str(fn_src: &str, attr_src: &str) -> String {
    try_expand_app_command_str(fn_src, attr_src).unwrap()
}

/// Fallible variant of [`expand_app_command_str`], for tests that assert on rejection.
pub fn try_expand_app_command_str(fn_src: &str, attr_src: &str) -> Result<String, syn::Error> {
    let item: syn::ItemFn = syn::parse_str(fn_src)?;
    let attr: AppCommandAttr = syn::parse_str(attr_src)?;
    expand(attr, item).map(|tokens| tokens.to_string().replace(' ', ""))
}

// ===== #[ts_export] =====

/// Attribute arguments for `#[ts_export]`: optional `rename = "..."` and `ts_type = "..."` overrides.
#[derive(Default)]
pub struct TsExportAttr {
    pub rename: Option<String>,
    pub ts_type: Option<String>,
}

impl syn::parse::Parse for TsExportAttr {
    fn parse(input: syn::parse::ParseStream) -> syn::Result<Self> {
        let mut attr = TsExportAttr::default();
        let metas = syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated(input)?;
        for meta in metas {
            match meta {
                syn::Meta::NameValue(nv) => {
                    let lit = match &nv.value {
                        syn::Expr::Lit(expr_lit) => match &expr_lit.lit {
                            syn::Lit::Str(lit) => lit,
                            _ => return Err(syn::Error::new_spanned(&nv.value, "expected a string literal")),
                        },
                        _ => return Err(syn::Error::new_spanned(&nv.value, "expected a string literal")),
                    };
                    if nv.path.is_ident("rename") {
                        attr.rename = Some(lit.value());
                    } else if nv.path.is_ident("ts_type") {
                        attr.ts_type = Some(lit.value());
                    } else {
                        return Err(syn::Error::new_spanned(
                            &nv.path,
                            "unknown #[ts_export] argument (expected `rename` or `ts_type`)",
                        ));
                    }
                }
                other => {
                    return Err(syn::Error::new_spanned(other, "expected `name = \"value\"`"));
                }
            }
        }
        Ok(attr)
    }
}

/// Expand a `#[ts_export]` item into the item itself plus its `inventory` registration.
///
/// Supports `const NAME: T = ...` and zero-argument `fn name() -> T` items. The TypeScript export name
/// derives from the Rust identifier (`SCREAMING_SNAKE_CASE`/`snake_case` -> `camelCase`) unless `rename`
/// is given; the TypeScript type expression derives from the Rust type unless `ts_type` is given.
/// The serialized payload sorts object keys recursively so codegen output is deterministic.
pub fn expand_ts_export(attr: TsExportAttr, item: syn::Item) -> syn::Result<TokenStream2> {
    let (ident, ty, value_expr) = match &item {
        syn::Item::Const(c) => {
            let ident = &c.ident;
            (ident.clone(), (*c.ty).clone(), quote! { &#ident })
        }
        syn::Item::Fn(f) => {
            if !f.sig.inputs.is_empty() {
                return Err(syn::Error::new_spanned(
                    &f.sig.inputs,
                    "#[ts_export] functions must not take arguments",
                ));
            }
            if f.sig.asyncness.is_some() {
                return Err(syn::Error::new_spanned(
                    &f.sig,
                    "#[ts_export] does not support async functions",
                ));
            }
            let syn::ReturnType::Type(_, ty) = &f.sig.output else {
                return Err(syn::Error::new_spanned(
                    &f.sig.output,
                    "#[ts_export] functions must declare a return type",
                ));
            };
            let ident = &f.sig.ident;
            (ident.clone(), (**ty).clone(), quote! { &#ident() })
        }
        other => {
            return Err(syn::Error::new_spanned(
                other,
                "#[ts_export] supports only const and fn items",
            ));
        }
    };

    let rust_name = ident.to_string();
    let ts_name = attr.rename.unwrap_or_else(|| to_camel_case(&rust_name));
    let ts_type = match attr.ts_type {
        Some(ts_type) => ts_type,
        None => ts_type_expr(&ty)?,
    };
    let custom_types = collect_custom_types(&ty);

    // Lowercase suffix keeps the generated helper names snake_case (clippy::non_snake_case).
    let suffix = rust_name.to_lowercase();
    let json_fn = format_ident!("__ts_export_json__{suffix}");
    let register_fn = format_ident!("__ts_export_register__{suffix}");
    let register_param = if custom_types.is_empty() {
        format_ident!("_types")
    } else {
        format_ident!("types")
    };
    let registrations = custom_types
        .iter()
        .map(|path| quote! { #register_param.register_mut::<#path>(); });

    Ok(quote! {
        #item

        #[doc(hidden)]
        fn #json_fn() -> ::std::string::String {
            // Recursively sort object keys so the serialized payload is deterministic
            // regardless of the source map's iteration order (e.g. HashMap).
            fn __sort_keys(value: &mut ::serde_json::Value) {
                match value {
                    ::serde_json::Value::Object(map) => {
                        let mut entries: ::std::vec::Vec<(::std::string::String, ::serde_json::Value)> =
                            ::std::mem::take(map).into_iter().collect();
                        entries.sort_by(|a, b| a.0.cmp(&b.0));
                        map.extend(entries);
                        for (_, v) in map.iter_mut() {
                            __sort_keys(v);
                        }
                    }
                    ::serde_json::Value::Array(items) => {
                        for item in items.iter_mut() {
                            __sort_keys(item);
                        }
                    }
                    _ => {}
                }
            }
            let mut value =
                ::serde_json::to_value(#value_expr).expect("#[ts_export] value must serialize to JSON");
            __sort_keys(&mut value);
            ::serde_json::to_string(&value).expect("#[ts_export] value must serialize to JSON")
        }

        #[doc(hidden)]
        fn #register_fn(#register_param: &mut ::specta::Types) {
            #(#registrations)*
        }

        ::inventory::submit! {
            crate::ts_export::TsExport::new(
                module_path!(),
                #ts_name,
                #ts_type,
                #json_fn,
                #register_fn,
            )
        }
    })
}

/// Convert a Rust identifier to the TypeScript export name: `SCREAMING_SNAKE_CASE` and `snake_case`
/// both become `camelCase`.
fn to_camel_case(name: &str) -> String {
    let mut out = String::new();
    for (i, word) in name.split('_').filter(|w| !w.is_empty()).enumerate() {
        let lower = word.to_lowercase();
        if i == 0 {
            out.push_str(&lower);
        } else {
            let mut chars = lower.chars();
            if let Some(first) = chars.next() {
                out.extend(first.to_uppercase());
                out.push_str(chars.as_str());
            }
        }
    }
    out
}

/// The TypeScript type expression for a Rust type, e.g. `&[Currency]` -> `Currency[]`.
/// Custom types map to their Rust identifier (specta exports them under the same name).
fn ts_type_expr(ty: &Type) -> syn::Result<String> {
    match ty {
        Type::Reference(r) => ts_type_expr(&r.elem),
        Type::Slice(s) => Ok(format!("{}[]", ts_type_expr(&s.elem)?)),
        Type::Array(a) => Ok(format!("{}[]", ts_type_expr(&a.elem)?)),
        Type::Tuple(t) if t.elems.is_empty() => Ok("null".to_string()),
        Type::Path(p) => {
            let seg = p
                .path
                .segments
                .last()
                .ok_or_else(|| syn::Error::new_spanned(ty, "empty type path"))?;
            let name = seg.ident.to_string();
            let args = type_args(seg);
            match name.as_str() {
                "Vec" => Ok(format!("{}[]", ts_type_expr(type_arg(seg, &args, 0, "Vec")?)?)),
                "Box" => ts_type_expr(type_arg(seg, &args, 0, "Box")?),
                "Option" => Ok(format!("{} | null", ts_type_expr(type_arg(seg, &args, 0, "Option")?)?)),
                "HashMap" | "BTreeMap" => Ok(format!(
                    "Record<{}, {}>",
                    ts_type_expr(type_arg(seg, &args, 0, "HashMap")?)?,
                    ts_type_expr(type_arg(seg, &args, 1, "HashMap")?)?
                )),
                "HashSet" | "BTreeSet" => Ok(format!(
                    "{}[]",
                    ts_type_expr(type_arg(seg, &args, 0, "HashSet")?)?
                )),
                "String" | "str" | "char" => Ok("string".to_string()),
                "bool" => Ok("boolean".to_string()),
                "u8" | "u16" | "u32" | "u64" | "u128" | "usize" | "i8" | "i16" | "i32" | "i64" | "i128"
                | "isize" | "f32" | "f64" => Ok("number".to_string()),
                _ => Ok(name),
            }
        }
        _ => Err(syn::Error::new_spanned(
            ty,
            "unsupported type in #[ts_export]; pass `ts_type = \"...\"` explicitly",
        )),
    }
}

/// The type arguments of a path segment's generic argument list.
fn type_args(seg: &syn::PathSegment) -> Vec<&Type> {
    match &seg.arguments {
        syn::PathArguments::AngleBracketed(ab) => ab
            .args
            .iter()
            .filter_map(|arg| match arg {
                syn::GenericArgument::Type(ty) => Some(ty),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn type_arg<'a>(
    seg: &'a syn::PathSegment,
    args: &[&'a Type],
    index: usize,
    what: &str,
) -> syn::Result<&'a Type> {
    args.get(index).copied().ok_or_else(|| {
        syn::Error::new_spanned(seg, format!("{what} requires {} type argument(s)", index + 1))
    })
}

/// The custom (non-primitive, non-container) type paths appearing in `ty`, to register with specta
/// so their declarations are rendered. Container and primitive types are walked through.
fn collect_custom_types(ty: &Type) -> Vec<syn::Path> {
    fn walk(ty: &Type, out: &mut Vec<syn::Path>) {
        match ty {
            Type::Reference(r) => walk(&r.elem, out),
            Type::Slice(s) => walk(&s.elem, out),
            Type::Array(a) => walk(&a.elem, out),
            Type::Path(p) => {
                let Some(seg) = p.path.segments.last() else { return };
                if is_container_or_primitive(&seg.ident.to_string()) {
                    for arg in type_args(seg) {
                        walk(arg, out);
                    }
                } else {
                    let key = p.path.to_token_stream().to_string();
                    if !out
                        .iter()
                        .any(|existing| existing.to_token_stream().to_string() == key)
                    {
                        out.push(p.path.clone());
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(ty, &mut out);
    out
}

fn is_container_or_primitive(name: &str) -> bool {
    matches!(
        name,
        "Vec" | "Box" | "Option" | "HashMap" | "BTreeMap" | "HashSet" | "BTreeSet" | "String" | "str"
            | "char" | "bool" | "u8" | "u16" | "u32" | "u64" | "u128" | "usize" | "i8" | "i16" | "i32"
            | "i64" | "i128" | "isize" | "f32" | "f64"
    )
}

/// Test-only convenience: expand a `#[ts_export]` item's source and return the generated code with
/// whitespace stripped, so tests can assert on the output without depending on `syn` directly.
pub fn expand_ts_export_str(item_src: &str, attr_src: &str) -> String {
    try_expand_ts_export_str(item_src, attr_src).unwrap()
}

/// Fallible variant of [`expand_ts_export_str`], for tests that assert on rejection.
pub fn try_expand_ts_export_str(item_src: &str, attr_src: &str) -> Result<String, syn::Error> {
    let item: syn::Item = syn::parse_str(item_src)?;
    let attr: TsExportAttr = syn::parse_str(attr_src)?;
    expand_ts_export(attr, item).map(|tokens| tokens.to_string().replace(' ', ""))
}
