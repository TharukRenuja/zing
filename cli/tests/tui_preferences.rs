//! Exercise the public config interface without touching the user's settings.
use std::process::{Command, Output};

fn config(root: &std::path::Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_zing"))
        .env("ZING_CONFIG_DIR", root)
        .args(["config"])
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn layout_preferences_round_trip_and_invalid_updates_preserve_saved_settings() {
    let root = tempfile::tempdir().unwrap();
    for layout in ["classic", "compact", "inspector"] {
        let output = config(root.path(), &["set", "tui.layout", layout]);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let output = config(root.path(), &["get", "tui.layout"]);
        assert!(String::from_utf8_lossy(&output.stdout).contains(layout));
    }
    for (key, invalid) in [
        ("tui.layout", "unknown"),
        ("tui.auto_close", "always"),
        ("tui.close_delay_seconds", "86401"),
    ] {
        assert!(!config(root.path(), &["set", key, invalid]).status.success());
        let output = config(root.path(), &["get", "tui.layout"]);
        assert!(String::from_utf8_lossy(&output.stdout).contains("inspector"));
    }
    assert!(config(root.path(), &["set", "tui.auto_close", "never"])
        .status
        .success());
    assert!(
        config(root.path(), &["set", "tui.close_delay_seconds", "2"])
            .status
            .success()
    );
}
