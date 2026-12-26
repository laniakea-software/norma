//! Shared expansion logic for the `#[app_command]` proc macro.
//!
//! Kept in a regular (non-proc-macro) crate so the expansion can be tested from `tests/` — a proc-macro crate cannot
//! export non-proc-macro items.

use proc_macro2::TokenStream as TokenStream2;
use quote::{format_ident, quote, ToTokens};
use syn::{FnArg, ItemFn, ReturnType, Type};

/// Expand a `#[tauri::command]` function into the same function wrapped with dev-only logging. Re-emits
/// `#[tauri::command]` and preserves other attributes (e.g. `#[specta::specta]`).
pub fn expand(input: ItemFn) -> syn::Result<TokenStream2> {
    let name = &input.sig.ident;
    let name_str = name.to_string();
    let vis = &input.vis;
    let sig = &input.sig;
    let attrs = &input.attrs;
    let is_async = input.sig.asyncness.is_some();
    let body = &input.block;

    // Data arguments to log: everything except Tauri's State and AppHandle.
    let mut loggable: Vec<syn::Ident> = Vec::new();
    for arg in &input.sig.inputs {
        let FnArg::Typed(pat_type) = arg else { continue };
        if let Type::Path(tp) = &*pat_type.ty {
            let last = tp.path.segments.last().map(|s| s.ident.to_string()).unwrap_or_default();
            if last == "State" || last == "AppHandle" {
                continue;
            }
        }
        if let syn::Pat::Ident(pat_ident) = &*pat_type.pat {
            loggable.push(pat_ident.ident.clone());
        }
    }
    let args_tuple = if loggable.is_empty() {
        quote! { () }
    } else {
        quote! { (#(&#loggable),*) }
    };

    let is_result = matches!(&sig.output, ReturnType::Type(_, ty) if is_result_type(ty));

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
    let expanded = quote! {
        #[tauri::command(async)]
        #(#attrs)*
        #vis #sig {
            let __norma_start = std::time::Instant::now();
            crate::commands::log_command_start(#name_str, &(#args_tuple));
            let __norma_result = #result_expr;
            #log_end
            __norma_result
        }
    };
    Ok(expanded)
}

fn is_result_type(ty: &Type) -> bool {
    matches!(ty, Type::Path(tp) if tp.path.segments.last().map(|s| s.ident == "Result").unwrap_or(false))
}

/// Test-only convenience: expand a command function's source and return the generated code with whitespace stripped,
/// so tests can assert on the output without depending on `syn` directly.
pub fn expand_str(fn_src: &str) -> String {
    let item: syn::ItemFn = syn::parse_str(fn_src).unwrap();
    expand(item).unwrap().to_string().replace(' ', "")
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
