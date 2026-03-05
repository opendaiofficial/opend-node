use std::process::Command;

fn opend_binary() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_opend"));
    cmd.env("RUST_LOG", "off");
    cmd
}

#[test]
fn info_command_succeeds() {
    let output = opend_binary()
        .arg("info")
        .output()
        .expect("failed to run opend info");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("opend execution node"));
    assert!(stdout.contains("Verifiable AI execution"));
}

#[test]
fn doctor_command_succeeds() {
    let output = opend_binary()
        .arg("doctor")
        .output()
        .expect("failed to run opend doctor");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("opend doctor"));
    assert!(stdout.contains("[key]"));
    assert!(stdout.contains("checks complete"));
}

#[test]
fn unknown_command_fails() {
    let output = opend_binary()
        .arg("nonexistent")
        .output()
        .expect("failed to run opend");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Usage:"));
}

#[test]
fn doctor_with_custom_config() {
    let dir = std::env::temp_dir().join("opend-test-config");
    let _ = std::fs::create_dir_all(&dir);
    let config_path = dir.join("test-node.json");
    std::fs::write(
        &config_path,
        r#"{
            "node": { "key_file": "/tmp/opend-test-key.key", "max_workers": 2 },
            "rpc": { "host": "127.0.0.1", "port": 9999 }
        }"#,
    )
    .unwrap();

    let output = opend_binary()
        .arg("doctor")
        .env("OPEND_CONFIG", config_path.to_str().unwrap())
        .output()
        .expect("failed to run opend doctor");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("127.0.0.1:9999"));
    assert!(stdout.contains("Workers       : 2"));

    let _ = std::fs::remove_dir_all(&dir);
}
