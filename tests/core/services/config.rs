use std::path::PathBuf;

use norma_lib::services::config::{ConfigInput, ConfigStore, ConfigUpdate, Language, Theme};

fn store_in(dir: &std::path::Path) -> ConfigStore {
    ConfigStore::new(dir.join("config.json"))
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("norma-config-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn create_writes_valid_config_and_returns_it() {
    let dir = temp_dir("create");
    let store = store_in(&dir);
    let db_path = dir.join("data.db");
    let config = store
        .create(
            ConfigInput {
                db_path: Some(db_path.clone()),
                language: Some(Language::En),
                theme: Some(Theme::Dark),
                user_name: Some("Ada".to_string()),
            },
            dir.join("default.db"),
        )
        .unwrap();

    assert_eq!(config.db_path, db_path);
    assert_eq!(config.language, Language::En);
    assert_eq!(config.theme, Theme::Dark);
    assert!(!config.password_enabled);
    assert_eq!(config.user_name.as_deref(), Some("Ada"));

    let loaded = store.load().unwrap().unwrap();
    assert_eq!(loaded, config);
}

#[test]
fn create_defaults_db_path_when_omitted() {
    let dir = temp_dir("default");
    let store = store_in(&dir);
    let default_db = dir.join("app-data").join("norma.db");
    let config = store
        .create(
            ConfigInput {
                db_path: None,
                language: None,
                theme: None,
                user_name: None,
            },
            default_db.clone(),
        )
        .unwrap();

    assert_eq!(config.db_path, default_db);
    assert_eq!(config.language, Language::En);
    assert_eq!(config.theme, Theme::System);
    assert_eq!(config.user_name, None);
}

#[test]
fn load_returns_none_when_no_file() {
    let dir = temp_dir("none");
    let store = store_in(&dir);
    assert!(store.load().unwrap().is_none());
}

#[test]
fn load_returns_config_after_create() {
    let dir = temp_dir("after");
    let store = store_in(&dir);
    store
        .create(
            ConfigInput {
                db_path: Some(dir.join("d.db")),
                language: None,
                theme: None,
                user_name: None,
            },
            dir.join("default.db"),
        )
        .unwrap();
    assert!(store.load().unwrap().is_some());
}

#[test]
fn update_changes_only_given_fields_and_persists() {
    let dir = temp_dir("update");
    let store = store_in(&dir);
    store
        .create(
            ConfigInput {
                db_path: Some(dir.join("d.db")),
                language: Some(Language::Fr),
                theme: Some(Theme::System),
                user_name: Some("Ada".to_string()),
            },
            dir.join("default.db"),
        )
        .unwrap();

    let updated = store
        .update(ConfigUpdate {
            db_path: None,
            language: Some(Language::En),
            theme: None,
            user_name: Some("Grace".to_string()),
        })
        .unwrap();

    assert_eq!(updated.language, Language::En);
    assert_eq!(updated.theme, Theme::System);
    assert_eq!(updated.db_path, dir.join("d.db"));
    assert_eq!(updated.user_name.as_deref(), Some("Grace"));

    let loaded = store.load().unwrap().unwrap();
    assert_eq!(loaded, updated);
}

#[test]
fn load_returns_error_on_corrupt_file() {
    let dir = temp_dir("corrupt");
    let store = store_in(&dir);
    std::fs::write(store.path(), "{ not valid json").unwrap();
    assert!(store.load().is_err());
}

#[test]
fn load_defaults_user_name_when_absent() {
    let dir = temp_dir("legacy");
    let store = store_in(&dir);
    std::fs::write(
        store.path(),
        r#"{"db_path":"/tmp/norma.db","language":"fr","theme":"system","password_enabled":false}"#,
    )
    .unwrap();
    let config = store.load().unwrap().unwrap();
    assert_eq!(config.user_name, None);
}

#[test]
fn load_defaults_biometric_enabled_when_absent() {
    let dir = temp_dir("legacy-biometric");
    let store = store_in(&dir);
    // A config written before the biometric_enabled field existed.
    let legacy = r#"{"db_path":"norma.db","language":"en","theme":"system","password_enabled":true}"#;
    std::fs::write(store.path(), legacy).unwrap();

    let config = store.load().unwrap().unwrap();

    assert!(config.password_enabled);
    assert!(!config.biometric_enabled);
}

#[test]
fn set_biometric_enabled_round_trip() {
    let dir = temp_dir("biometric-set");
    let store = store_in(&dir);
    store
        .create(
            ConfigInput {
                db_path: Some(dir.join("d.db")),
                language: None,
                theme: None,
                user_name: None,
            },
            dir.join("default.db"),
        )
        .unwrap();

    store.set_biometric_enabled(true).unwrap();

    let config = store.load().unwrap().unwrap();
    assert!(config.biometric_enabled);
    assert!(!config.password_enabled);
}
