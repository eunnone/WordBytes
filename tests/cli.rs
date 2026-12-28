//! Tests for the CLI behavior when the binary is started.

use std::process::Command;

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_wordbytes"))
        .args(args)
        .output()
        .expect("wordbytes startet")
}

#[test]
fn help_prints_clap_output_and_exits_zero() {
    let output = run(&["--help"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");
    assert!(stdout.contains("WordBytes"), "stdout: {stdout}");
    assert!(stdout.contains("--port"), "stdout: {stdout}");
    assert!(!stdout.contains("Error:"), "stdout: {stdout}");
    assert!(!stderr.contains("Error:"), "stderr: {stderr}");
}

#[test]
fn version_prints_version_and_exits_zero() {
    let output = run(&["--version"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");
    assert!(
        stdout.contains(&format!("wordbytes {}", env!("CARGO_PKG_VERSION"))),
        "stdout: {stdout}"
    );
    assert!(!stdout.contains("Error:"), "stdout: {stdout}");
    assert!(!stderr.contains("Error:"), "stderr: {stderr}");
}
