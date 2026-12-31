use norma_lib::commands::SecretString;

#[test]
fn debug_redacts_the_value() {
    let secret = SecretString::from("hunter2".to_string());
    assert_eq!(format!("{secret:?}"), "<redacted>");
}

#[test]
fn debug_redacts_inside_the_logged_args_tuple() {
    // The #[app_command] macro logs the data-argument tuple with `{:?}`; a secret inside it
    // must not leak, while the other arguments remain visible for debugging.
    let secret = SecretString::from("hunter2".to_string());
    let logged = format!("{:?}", (&secret, &42));
    assert!(logged.contains("<redacted>"));
    assert!(logged.contains("42"));
    assert!(!logged.contains("hunter2"));
}

#[test]
fn dereferences_to_str_for_command_bodies() {
    let secret = SecretString::from("hunter2".to_string());
    let as_str: &str = &secret;
    assert_eq!(as_str, "hunter2");
    let optional = Some(secret);
    assert_eq!(optional.as_deref(), Some("hunter2"));
}

#[test]
fn deserializes_from_a_plain_string() {
    let secret: SecretString = serde_json::from_str("\"hunter2\"").unwrap();
    assert_eq!(&*secret, "hunter2");
}
