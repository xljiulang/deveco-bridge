use deveco_bridge::lifecycle::{
    is_autostart, is_shutdown_for_update, APP_MUTEX_NAME, AUTOSTART_ARG,
};

#[test]
fn recognizes_only_the_autostart_argument() {
    assert!(is_autostart(["deveco-bridge.exe", AUTOSTART_ARG]));
    assert!(!is_autostart(["deveco-bridge.exe", "--autostart-extra"]));
    assert!(!is_autostart(["deveco-bridge.exe"]));
}

#[test]
fn recognizes_only_the_installer_shutdown_argument() {
    assert!(is_shutdown_for_update([
        "deveco-bridge.exe",
        "--shutdown-for-update"
    ]));
    assert!(!is_shutdown_for_update([
        "deveco-bridge.exe",
        "--shutdown-for-update-extra"
    ]));
    assert!(!is_shutdown_for_update(["deveco-bridge.exe"]));
}

#[test]
fn uses_the_stable_installer_mutex_name() {
    assert_eq!(APP_MUTEX_NAME, r"Local\local.devecobridge.desktop");
}
