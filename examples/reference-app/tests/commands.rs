#![cfg(not(feature = "surrealdb"))]

use std::process::Command;

#[test]
fn commands_are_rejected_before_server_configuration() {
    for (command, message) in [
        ("migrate", "--features surrealdb"),
        ("migrte", "unknown command"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_mira-reference-app"))
            .arg(command)
            .env("MIRA_HTTP_MODE", "invalid")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success());
        assert!(stderr.contains(message), "{command}: {stderr}");
    }
}
