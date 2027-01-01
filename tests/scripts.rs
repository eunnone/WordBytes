//! Runs the standard-library Python script tests when Python is available.

use std::path::Path;
use std::process::Command;

#[test]
fn helper_script_unit_tests_pass() {
    let python_ok = Command::new("python")
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false);
    if !python_ok {
        return;
    }
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/test_scripts.py");
    let output = Command::new("python")
        .arg(&script)
        .output()
        .expect("python script tests starten");
    assert!(
        output.status.success(),
        "script tests failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
