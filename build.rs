fn main() {
    tauri_build::build();

    // `package.json` is the single source of truth for the app version.
    // Cargo's `package.version` must match it, otherwise the built app would
    // report a different version than the frontend. Fail loudly on drift.
    let pkg = std::fs::read_to_string("package.json").expect("failed to read package.json");
    let pkg: serde_json::Value = serde_json::from_str(&pkg).expect("failed to parse package.json");
    let pkg_version = pkg["version"]
        .as_str()
        .expect("package.json is missing a version field");
    let cargo_version = env!("CARGO_PKG_VERSION");

    if pkg_version != cargo_version {
        panic!(
            "version mismatch: package.json is {pkg_version} but \
             Cargo.toml is {cargo_version}. Run `bin/release <version>` to bump both."
        );
    }
}
