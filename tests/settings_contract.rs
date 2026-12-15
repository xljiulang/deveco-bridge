use deveco_bridge::settings::{HttpLogFilter, Settings, SettingsStore};

#[test]
fn default_settings_use_loopback_gateway_port() {
    let settings = Settings::default();
    assert_eq!(settings.local_port, 11234);
    assert_eq!(settings.http_log_filter, HttpLogFilter::Abnormal);
    assert!(!settings.launch_at_login);
}

#[test]
fn settings_reject_port_zero() {
    let settings = Settings {
        local_port: 0,
        ..Settings::default()
    };
    assert!(settings.validate().is_err());
}

#[test]
fn settings_store_round_trips_values() {
    let temp = tempfile::tempdir().unwrap();
    let store = SettingsStore::new(temp.path().join("settings.json"));
    let expected = Settings {
        local_port: 12000,
        http_log_filter: HttpLogFilter::All,
        launch_at_login: true,
    };

    store.save(&expected).unwrap();

    assert_eq!(store.load().unwrap(), expected);
}
