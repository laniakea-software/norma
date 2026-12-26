//! Regenerate the frontend constants payloads on demand.
//!
//! `bin/gen-api` sets `GEN_API_CONSTANTS_MODULE` and runs this test. With no env var set, the test
//! is a no-op so it never fails a normal `bin/test backend` run. The payloads (one JSON file per
//! source module, in `.scratch/constants-export/`) are rendered into `app/lib/constants/<module>.ts`
//! by `bin/gen-api` via `core/templates/constants.ts.tpl`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use norma_lib::ts_export::TsExport;
use serde::Serialize;

#[derive(Serialize)]
struct ValuePayload {
    name: String,
    ts_type: String,
    json: String,
}

#[derive(Serialize)]
struct ModulePayload {
    module: String,
    source: String,
    types_ts: String,
    values: Vec<ValuePayload>,
}

/// The generated file's module name for a Rust module path: the last segment, with `constants`
/// (core/constants.rs) mapped to `app`.
fn file_module(module_path: &str) -> String {
    let last = module_path.rsplit("::").next().unwrap_or(module_path);
    match last {
        "constants" => "app".to_string(),
        other => other.to_string(),
    }
}

/// The Rust source file for a module path, for the generated file's header comment.
fn source_path(module_path: &str) -> String {
    let rel = module_path
        .strip_prefix("norma_lib::")
        .unwrap_or(module_path)
        .replace("::", "/");
    format!("core/{rel}.rs")
}

#[test]
fn export_constants() {
    let Some(spec) = std::env::var("GEN_API_CONSTANTS_MODULE").ok() else {
        return;
    };

    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".scratch/constants-export");
    std::fs::create_dir_all(&out_dir).expect("create payload dir");

    let requested: Vec<&str> = spec.split(',').collect();
    let mut by_module: BTreeMap<String, Vec<&TsExport>> = BTreeMap::new();
    for entry in inventory::iter::<TsExport> {
        let module = file_module(entry.module);
        if spec != "all" && !requested.contains(&module.as_str()) {
            continue;
        }
        by_module.entry(module).or_default().push(entry);
    }

    for (module, mut entries) in by_module {
        entries.sort_by(|a, b| a.name.cmp(b.name));

        let mut types = specta::Types::default();
        for entry in &entries {
            (entry.register_types)(&mut types);
        }
        // Clear specta's default file prelude: the Jinja template owns the generated file's header.
        let types_ts = specta_typescript::Exporter::from(specta_typescript::Typescript::default())
            .framework_prelude("")
            .export(&types, specta_serde::Format)
            .expect("render type declarations");

        let values = entries
            .iter()
            .map(|entry| ValuePayload {
                name: entry.name.to_string(),
                ts_type: entry.ts_type.to_string(),
                json: (entry.value_json)(),
            })
            .collect();

        let payload = ModulePayload {
            source: source_path(entries[0].module),
            module,
            types_ts,
            values,
        };
        let path = out_dir.join(format!("{}.json", payload.module));
        std::fs::write(
            &path,
            serde_json::to_string_pretty(&payload).expect("serialize payload"),
        )
        .expect("write payload");
        println!("wrote {}", path.display());
    }
}
