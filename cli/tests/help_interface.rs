use std::process::{Command, Output};
fn zing(args: &[&str]) -> Output {
    let config = tempfile::tempdir().unwrap();
    // Help must work even when download defaults would be invalid.
    std::fs::write(
        config.path().join("config.json"),
        r#"{"default_rate_limit":"invalid"}"#,
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_zing"))
        .env("ZING_CONFIG_DIR", config.path())
        .env("ZING_SOCKET", config.path().join("absent.sock"))
        .args(args)
        .output()
        .unwrap()
}
fn success(args: &[&str]) -> String {
    let output = zing(args);
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}
#[test]
fn overview_is_concise_and_identical_for_both_help_flags() {
    let text = success(&["--help"]);
    assert_eq!(text, success(&["-h"]));
    assert!(text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .contains(
            "segmented concurrent downloads, adaptive connections, and intelligent server probing"
        ));
    assert!(text.contains("<URL>..."));
    assert_eq!(text.matches("COMMANDS").count(), 1);
    assert!(!text.contains("Commands:"));
    assert!(!text.contains("--cert-key"));
    assert!(!text.contains("pause      "));
    assert!(text.lines().count() < 65);
}
#[test]
fn topics_and_full_help_do_not_require_valid_download_configuration() {
    for topic in [
        "download",
        "http",
        "auth",
        "connection",
        "tls",
        "output",
        "advanced",
        "topics",
        "all",
    ] {
        let text = success(&["--help", topic]);
        assert!(!text.contains("Commands:"));
    }
    assert!(success(&["--help", "tls"]).contains("--cert-key"));
    assert!(success(&["--help", "http", "-T", "missing-upload-file"]).contains("--upload-file"));
    assert!(!zing(&["--help", "unknown-topic"]).status.success());
}
#[test]
fn command_help_works_at_every_level_including_legacy_names() {
    for path in [
        vec!["task"],
        vec!["task", "list"],
        vec!["task", "pause"],
        vec!["task", "resume"],
        vec!["task", "remove"],
        vec!["tui"],
        vec!["schedule"],
        vec!["daemon"],
        vec!["config"],
        vec!["extension"],
        vec!["list"],
        vec!["pause"],
        vec!["resume"],
        vec!["remove"],
        vec!["ls"],
        vec!["p"],
        vec!["unpause"],
        vec!["rm"],
    ] {
        let mut args = path;
        args.push("--help");
        success(&args);
    }
    let text = success(&["task", "remove", "--help"]);
    assert!(text.contains("delete its download and resume files"));
}
#[test]
fn shell_completions_include_task_group_and_help() {
    // Unlike help, completions execute the normal command path with valid config.
    let config = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_zing"))
        .env("ZING_CONFIG_DIR", config.path())
        .args(["completions", "bash"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("task"));
    assert!(text.contains("--help"));
}
