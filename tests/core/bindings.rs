//! Regenerate the TypeScript API bindings on demand.
//!
//! `bin/gen-api` sets `GEN_API_MODULE` and runs this test. With no env var set, the test
//! is a no-op so it never fails a normal `bin/test backend` run. The module dispatch
//! lives in the generated `core/bindings.rs` (`export_by_name`) so it cannot drift
//! from the command modules.

#[test]
fn regenerate_bindings() {
    let Some(module) = std::env::var("GEN_API_MODULE").ok() else {
        return;
    };

    norma_lib::bindings::export_by_name(&module).expect("failed to export typescript bindings");
}
