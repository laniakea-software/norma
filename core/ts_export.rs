//! Registry of constants exported to the frontend TypeScript code at codegen time.
//!
//! Items annotated with `#[ts_export]` (see `norma-macros`) submit a [`TsExport`] entry here via the
//! `inventory` crate, so the export list is assembled by the compiler from distributed annotations
//! rather than maintained in a central file. `bin/gen-api` reads the registry through the
//! `export_constants` test in `tests/core/constants.rs` and renders `app/lib/constants/<module>.ts`.

use specta::Types;

/// One constant exposed to the frontend, registered by the `#[ts_export]` attribute macro.
pub struct TsExport {
    /// Rust module path of the annotated item (from `module_path!()`), e.g. `norma_lib::constants`.
    pub module: &'static str,
    /// TypeScript export name, e.g. `currencySymbols`.
    pub name: &'static str,
    /// TypeScript type expression annotating the exported value, e.g. `Record<Currency, string>`.
    pub ts_type: &'static str,
    /// Serializes the constant's value to JSON for the code generator.
    pub value_json: fn() -> String,
    /// Registers the custom types appearing in the value's type, so their declarations can be rendered.
    pub register_types: fn(&mut Types),
}

impl TsExport {
    pub const fn new(
        module: &'static str,
        name: &'static str,
        ts_type: &'static str,
        value_json: fn() -> String,
        register_types: fn(&mut Types),
    ) -> Self {
        Self {
            module,
            name,
            ts_type,
            value_json,
            register_types,
        }
    }
}

inventory::collect!(TsExport);
