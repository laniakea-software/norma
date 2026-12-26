use norma_lib::env::Env;

#[test]
fn current_matches_cfg_dev_flag() {
    // `cargo test` runs without the `custom-protocol` feature, so Tauri's
    // build script sets `cfg(dev)` and the environment resolves to Dev.
    assert_eq!(Env::current().is_dev(), cfg!(dev));
}

#[test]
fn is_dev_matches_variant() {
    assert!(Env::Dev.is_dev());
    assert!(!Env::Prod.is_dev());
}
